# Clearstem

**CoreText-inspired typography & linear-light text rendering for Linux** — compositor-agnostic, upstream-aligned patches for FreeType, Cairo, and GTK4 across GNOME, KDE Plasma, Hyprland, Sway, and Niri (`x86_64` & `aarch64` / Apple Silicon).

![Clearstem 4-Mode Same-Font Comparison](docs/modes-comparison.png)
*Controlled same-font comparison (`Inter`, `hintnone`, grayscale AA) across all four Clearstem modes on Light and Dark OLED backgrounds, with 4× nearest-neighbor zoom. Regenerate reproducibly with `./tests/render_modes.sh`.*

<details>
<summary><strong>More visual comparisons</strong> (System-wide before/after, GTK4 Vulkan/GL, 2× Retina, Qt6/Quickshell)</summary>

#### System-Wide Font Stack + Clearstem
*Stock Linux (`Liberation` / `DejaVu`, `hintslight`, sRGB) vs Clearstem (`Inter` / `Source Serif 4` / `GeistMono`, `hintnone`, stem darkening + coverage compositing) with 4× zoom.*
![Clearstem System-Wide Before and After](docs/before-after.png)

#### GTK4 GSK GPU Shader (Vulkan & OpenGL)
*Same font (`Inter`) rendered through `gskgpucolorize.glsl` in `oled` mode.*
![GTK4 GSK GPU Before and After](docs/gtk4-before-after.png)

#### 2× Integer Retina (220–254 PPI, Zero Fractional Scaling)
*Stem darkening auto-tapers toward `0` at Retina pixel sizes so outlines stay native while coverage compositing preserves edge contrast.*
![2x Integer Retina Before and After](docs/retina-2x-before-after.png)

#### Qt6 Quick / Quickshell Menubar
*Blurry QML signed distance fields vs native FreeType outlines (`QML_DISABLE_DISTANCEFIELD=1`, `QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough`).*
![Quickshell Menubar Before and After](docs/quickshell-before-after.png)

</details>

---

## Why Four Modes: Linear-Light Physics vs. Perceptual Tuning

Naive sRGB alpha blending (`out = src·α + dst·(1 − α)` in gamma-encoded sRGB) is physically wrong, but *how* you fix it matters:

- **Physically accurate linear-light compositing (`accurate`)** converts foreground and background through the exact IEC 61966-2-1 sRGB EOTF, blends in linear light, and re-encodes with the sRGB OETF (via Skia's exact `SkMaskGamma` closed-form equation). Notice panel 2 above: *without* stem darkening, true linear blending makes thin black-on-white strokes look visibly lighter while white-on-black strokes look fuller — the exact optical phenomenon documented by Adobe/FreeType and CoreText.
- **CoreText-like linear-light + stem darkening (`coretext`, default)** pairs linear-light compositing (`gamma 1.8`, Skia contrast `0.25`) with FreeType auto-tapering stem darkening. Stem darkening restores balanced dark-on-light stroke weight while linear-light compositing keeps antialiasing physically smooth on both light and dark surfaces.
- **OLED perceptual contrast + anti-bloom (`oled`, alias `balanced`)** is **perceptual contrast enhancement**, *not* physically linear blending. It shapes coverage directly with `α^(1/1.45)` on dark-on-light text (richer ink) and `α^(1/0.90)` on light-on-dark text (tightens bright halos/blooming on high-contrast OLED and QD-OLED panels), paired with stem darkening.

### Verified 50%-Coverage Pixel Output (Black-on-White vs. White-on-Black)

Every mode is verified numerically by [`tests/test_coverage_parity.c`](tests/test_coverage_parity.c) and matched between Cairo and GTK4's GSK GPU shader by [`tests/test_gtk4_gsk.c`](tests/test_gtk4_gsk.c):

| Mode | Math Model | Stem Darkening | 50% α Black on White | 50% α White on Black | Intended Use |
| :--- | :--- | :--- | :---: | :---: | :--- |
| **`stock`** | Naive sRGB (`α`) | Off | `128` | `128` | Exact upstream Linux baseline |
| **`accurate`** | Exact IEC 61966-2-1 sRGB linear-light (`contrast 0.0`) | Off | `188` | `188` | Physically exact linear blending reference |
| **`coretext`** | Linear-light `SkMaskGamma` (`gamma 1.8`, `contrast 0.25`) | On (auto-tapering) | `161` | `174` | Universal default (LCD, HiDPI, OLED) |
| **`oled`** | Perceptual contrast (`1.45` dark / `0.90` light anti-bloom) | On (auto-tapering) | `97` | `118` | High-contrast OLED / QD-OLED anti-bloom |

---

## Architecture (Upstream-Clean & Opt-In by Default)

All three library patches are **strictly opt-in**: when no Clearstem environment variables or FreeType properties are set, FreeType, Cairo, and GTK4 behave **100% identically to upstream**.

### 1. FreeType (`patches/freetype2/0004-clearstem-stem-darkening-and-gamma.patch`)
- **Native `truetype` driver properties API**: Implements `no-stem-darkening` (default `TRUE`, matching upstream `cff`/`autofitter`) and `darkening-parameters` in `tt_property_set` / `tt_property_get`. Honors `FT_Face_Properties` (`FT_PARAM_TAG_STEM_DARKENING`), `FT_Property_Set`, `FREETYPE_PROPERTIES`, and legacy `CLEARSTEM_DARKEN` in clean precedence order.
- **Correct post-embolden glyph ink metrics**: Applies outline emboldening *before* `compute_glyph_metrics()` so `metrics.width`, `metrics.height`, `horiBearingX`, `horiBearingY`, and vertical bearings match the emboldened outline CBox (zero glyph clipping) while preserving `horiAdvance` and `linearHoriAdvance` (zero layout/reflow drift).
- **Font-weight & outline-complexity aware**: Estimates stem width from variable-font `wght` axes and `OS/2 usWeightClass` (darker on Light/Thin/Regular, tapering to `0` on Heavy/Bold weights and large `ppem`), and attenuates darkening on dense multi-contour outlines (complex CJK/Indic glyphs) to prevent counter fill-in.
- **No global gamma by default**: `CLEARSTEM_FT_GAMMA` defaults to `1.0` (disabled) so Skia/Chromium/terminals never suffer double-gamma.

### 2. Cairo (`patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch`)
- **Unified math & Rec. 709 linear luminance**: Converts foreground sRGB channels through the exact IEC 61966-2-1 EOTF to compute Rec. 709 linear luminance (`0.2126·R + 0.7152·G + 0.0722·B`) instead of gamma-encoded luma.
- **16 luminance buckets (4 KiB static LUT)**: Maps foreground luminance into 16 quantized buckets with exact black (`0.0`) and white (`1.0`) endpoints, caching coverage-adjusted Pixman masks per `(glyph, bucket)` with zero extra eviction work when Clearstem is off.

### 3. GTK4 GSK (`patches/gtk4/0001-clearstem-gsk-polarity-text-gamma.patch`)
- **Unified parser & exact GPU math**: Shares the exact same `CLEARSTEM_MODE` / `CLEARSTEM_GTK_GAMMA` config syntax and Rec. 709 linear luminance calculation as Cairo.
- **Closed-form GPU shader (`gskgpucolorize.glsl`)**: Precomputes per-glyph-quad constants in the vertex shader and evaluates exact closed-form `SkMaskGamma` (Mode 1, zero bucket quantization) or perceptual `pow` (Mode 2) in the fragment shader only when `OUTPUT_COLOR_SPACE == GDK_COLOR_STATE_ID_SRGB`.
- **Zero double-correction**: Keeps monochrome glyph atlas uploads on `CAIRO_OPERATOR_SOURCE`, bypassing Cairo's coverage LUT so GTK4 text is adjusted once on the GPU.

---

## Quick Setup

### Arch Linux (GNOME, KDE Plasma, Hyprland, Sway, Niri, Omarchy)

```bash
git clone https://github.com/aurora-silicon/clearstem.git
cd clearstem
./scripts/install-arch.sh
```

Log out and back in (or restart apps) to pick up the new libraries.

Useful flags:
- `--preset coretext|oled|accurate|retina|stock` — pick initial mode (default: `coretext`; use `oled` for QD-OLED anti-bloom)
- `--desktop gnome|kde|hyprland|all` — override auto-detection
- `--keep-fonts` — keep your current UI/mono font families (apply rendering & AA only)
- `--no-gtk4` — skip building `gtk4-clearstem` (FreeType + Cairo only)

### GNOME & KDE Plasma on Other Distros (Fedora, Debian/Ubuntu, NixOS)

1. Apply the standalone `-p1` patches in `patches/freetype2/`, `patches/cairo/`, and `patches/gtk4/` to FreeType 2.15.x, Cairo 1.18.x, and GTK 4.24.x.
2. Install fonts (`Inter`, `Source Serif 4`, `GeistMono Nerd Font` — or pass `--keep-fonts`).
3. Run the desktop configurator:
   ```bash
   ./scripts/setup-desktop.sh            # Auto-detects GNOME, KDE Plasma, Hyprland, etc.
   ./scripts/setup-desktop.sh --desktop gnome --preset coretext
   ./scripts/setup-desktop.sh --desktop kde --preset oled
   ```

What `setup-desktop.sh` configures automatically (without clobbering existing themes):
- **GNOME**: Sets `org.gnome.desktop.interface` GSettings (`font-antialiasing=grayscale`, `font-hinting=none`, `font-rendering=manual`), merges font keys into GTK3/GTK4 `settings.ini`, installs `60-clearstem.conf`, and writes `~/.config/environment.d/10-clearstem.conf` + `systemd --user`.
- **KDE Plasma**: Updates `kdeglobals` & `kcmfonts` via `kwriteconfig6`/`kwriteconfig5`, aligns conflicting hinting/RGB rules in `~/.config/fontconfig/fonts.conf` (with `.pre-clearstem.bak` backup), writes both `~/.config/plasma-workspace/env/10-clearstem.sh` and `environment.d`, and configures GTK3/GTK4.
- **Hyprland / Omarchy / Sway / Niri**: Writes `environment.d`, `systemd --user`, `hyprland.lua` / `clearstem.conf` (if present), GTK3/GTK4, and switches Qt6/Quickshell off distance fields.

---

## Tuning Live & Reverting

Switch modes anytime without rebuilding (restart apps to see changes):

```bash
clearstem status
clearstem preset coretext   # Default: linear-light (gamma 1.8, contrast 0.25) + TT stem darkening
clearstem preset oled       # Perceptual OLED tuning (1.45 dark / 0.90 light anti-bloom) + darkening
clearstem preset accurate   # Strictly physical IEC 61966-2-1 sRGB linear-light, no darkening
clearstem preset retina     # 2x integer Retina: lighter darkening (0.6) + 1.35 / 0.92 perceptual
clearstem preset stock      # Disable all Clearstem runtime adjustments (100% upstream behavior)

# Custom parameters: clearstem set <ft_gamma> <ft_darken> <mode_or_gamma>
clearstem set 1.0 1.0 linear:2.0,0.20
clearstem set 1.0 1.0 perceptual:1.45,0.90
```

*(Legacy aliases `balanced` → `oled`, `crisp`, and `heavy` remain supported for backwards compatibility.)*

Revert completely on Arch:

```bash
clearstem preset stock
sudo pacman -S freetype2 cairo gtk4
rm -f ~/.config/fontconfig/conf.d/60-clearstem.conf \
      ~/.config/environment.d/10-clearstem.conf \
      ~/.config/plasma-workspace/env/10-clearstem.sh
fc-cache -f
```

---

## Measured Performance & Cache Trade-offs

Measured via `./tests/run_all.sh --bench` ([`tests/bench_clearstem.c`](tests/bench_clearstem.c)) on Linux `x86_64` (Inter 14 ppem / 11 pt):

| Benchmark | Stock | Clearstem (`accurate` / `coretext` / `oled`) | Notes |
| :--- | :---: | :---: | :--- |
| **FreeType uncached load+render** (38,000 glyphs @ 14 ppem) | `0.910 µs/glyph` | `1.816 µs/glyph` (`+0.91 µs/glyph`) | Paid only on glyph cache misses; `0 µs` on cache hits. |
| **Cairo steady-state, 1 text color** (4,000 runs) | `21.28 ms` | `21.82 ms` (`+2.5%` `accurate`) / `21.28 ms` (`0.0%` `oled`) | Static 4 KiB LUT (16 buckets); cache hits stay hot. |
| **Cairo steady-state, 8 colors cycling** (4,000 runs) | `21.51 ms` | `32.43 ms` (`+50.7%`) | Expected glyph-cache pressure when many distinct text luminances interleave in the same surface. |
| **GTK4 GSK GPU text page** (150 frames, 800×400, 15 lines) | `0.183 ms/frame` | `0.224 ms` (`accurate`) / `0.176 ms` (`coretext`) / `0.201 ms` (`oled`) | Fragment shader work is negligible (~20 µs/frame) with zero extra atlas entries. |

---

## Automated Regression Test Suite

Run all automated tests (and optional benchmarks) against either installed libraries or a local build via `CLEARSTEM_LD_LIBRARY_PATH`:

```bash
./tests/run_all.sh            # Run all functional & visual-parity tests
./tests/run_all.sh --bench    # Also run CPU/GPU/cache benchmarks
./tests/render_modes.sh       # Regenerate docs/modes-comparison.png
```

What the suite verifies:
- [`tests/test_freetype.c`](tests/test_freetype.c): Opt-in upstream default (`no-stem-darkening=1`), `FT_Property_Set`/`FT_Property_Get` validation & monotonicity checks, per-face `FT_Face_Properties` (`FT_PARAM_TAG_STEM_DARKENING`), exact post-embolden CBox ink metrics & preserved `horiAdvance`, zero bitmap clipping across 8–48 ppem, zero darkening at large sizes (`48 ppem`), variable-font `wght` axis attenuation (`InterVariable`), Arabic/Indic(Gujarati)/CJK outline safety, skip guards (`FT_LOAD_NO_SCALE`, `FT_LOAD_COLOR`), and env-parser overflow fuzzing.
- [`tests/test_coverage_parity.c`](tests/test_coverage_parity.c): Exact 50%-coverage Cairo pixel outputs for `stock`, `accurate`, `coretext`, `oled`, custom `linear:`/`perceptual:` specs, opt-in default check, and Rec. 709 linear luminance check (`#007AFF`).
- [`tests/test_gtk4_gsk.c`](tests/test_gtk4_gsk.c): Real GTK4 GPU shader (`gskgpucolorize.glsl`) vs Cairo rendered mean-ink parity across `unset`, `stock`, `accurate`, `coretext`, `oled` on white, black, and `#007AFF` blue text, plus a **zero double-correction** check confirming `CLEARSTEM_GTK_GAMMA` is unaffected by `CLEARSTEM_CAIRO_GAMMA`.

---

## App & Toolkit Coverage

| Apps / Toolkit | What Clearstem Applies |
| :--- | :--- |
| **GTK4 / libadwaita** (GNOME apps, Nautilus, Ptyxis) | FreeType stem darkening + `gtk4-clearstem` GPU linear-light or perceptual shader (zero double-correction). |
| **GTK3 / Pango / Cairo / GNOME Shell** | FreeType stem darkening + `cairo-clearstem` 16-bucket cached Pixman masks. |
| **Chrome, Chromium, Electron, WebKitGTK** | FreeType stem darkening (`CLEARSTEM_FT_GAMMA=1.0`) + Skia's own `SkMaskGamma` (**zero double-gamma**). |
| **KDE Plasma / Qt6 Quick / Quickshell** | FreeType stem darkening + `QML_DISABLE_DISTANCEFIELD=1` + `PassThrough` fractional scaling. |
| **GPU Terminals** (Kitty, Foot, Ghostty, Alacritty) | FreeType stem darkening + Fontconfig (`hintnone`, `rgba=none`); each terminal keeps its own GPU blending with **zero double-gamma** (statically bundled FreeType builds excluded). |

---

<details>
<summary><strong>Environment variables, FreeType properties & manual configuration reference</strong></summary>

### Environment Variables & FreeType Properties

| Variable | Default (Unset) | Description |
| :--- | :--- | :--- |
| `FREETYPE_PROPERTIES` | *(upstream)* | Native FreeType driver properties: `truetype:no-stem-darkening=0` and `truetype:darkening-parameters=500,325,1000,250,1667,200,2333,0` (alongside `cff`, `type1`, `t1cid`, `autofitter`). |
| `CLEARSTEM_MODE` | `off` (opt-in) | Unified Cairo + GTK4 coverage mode: `stock` \| `accurate` \| `coretext` \| `oled` \| `retina` \| `linear:<gamma>,<contrast>` \| `perceptual:<dark>,<light>`. |
| `CLEARSTEM_CAIRO_GAMMA` | *(falls back to `CLEARSTEM_MODE`)* | Cairo-specific override (accepts any `CLEARSTEM_MODE` value or legacy `<dark>,<light>`). |
| `CLEARSTEM_GTK_GAMMA` | *(falls back to `CLEARSTEM_MODE`)* | GTK4 GSK shader override (accepts any `CLEARSTEM_MODE` value or legacy `<dark>,<light>`). |
| `CLEARSTEM_DARKEN` | `0` (opt-in) | Legacy TrueType stem-darkening scale (`0..2.5`) used when `truetype:no-stem-darkening` is not set via FreeType properties. |
| `CLEARSTEM_FT_GAMMA` | `1.0` | Optional FreeType grayscale gamma LUT (`1.0` = identity so Skia/terminals never double-gamma). |
| `QML_DISABLE_DISTANCEFIELD` | `1` | Switches Qt6 Quick / Quickshell off blurry distance fields to native FreeType outlines. |
| `QT_SCALE_FACTOR_ROUNDING_POLICY` | `PassThrough` | Preserves exact fractional/HiDPI scaling in Qt6 apps. |

### Native FreeType C API Example

```c
FT_Bool no_darken = 0;
FT_Int  params[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };
FT_Property_Set( library, "truetype", "no-stem-darkening", &no_darken );
FT_Property_Set( library, "truetype", "darkening-parameters", params );
```

Per-face override via `FT_Face_Properties` with `FT_PARAM_TAG_STEM_DARKENING` is also supported.

</details>

## License

- Clearstem scripts, Fontconfig profile, CLI, tests, and packaging: **MIT License** (see [LICENSE](LICENSE)).
- Upstream library patches follow upstream licenses (FreeType: `FTL OR GPL-2.0-or-later`; Cairo: `LGPL-2.1-only OR MPL-1.1`; GTK4: `LGPL-2.1-later`).
