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

- **Linear-light coverage approximation (`accurate`)** uses Skia's foreground-aware `SkMaskGamma` equation with exact IEC 61966-2-1 sRGB EOTF/OETF, estimating the background luminance as `dst = 1.0 − src` so glyph coverage masks stay cacheable without reading the destination buffer. For black-on-white and white-on-black text this matches exact linear-light compositing; for colored text, arbitrary backgrounds, or translucent surfaces it is a practical linear-light approximation rather than per-channel linear compositing. Notice panel 2 above: *without* stem darkening, linear-light coverage makes thin black-on-white strokes look visibly lighter while white-on-black strokes look fuller — the optical phenomenon documented by Adobe/FreeType and CoreText.
- **CoreText-inspired linear-light + stem darkening (`coretext`, default)** pairs Skia-style linear-light coverage (`gamma 1.8`, contrast `0.25`) with FreeType auto-tapering stem darkening. Stem darkening restores balanced dark-on-light stroke weight while linear-light coverage keeps antialiasing smooth on both light and dark surfaces.
- **OLED perceptual contrast + anti-bloom (`oled`, alias `balanced`)** is **perceptual contrast enhancement**, *not* linear-light compositing. It shapes coverage directly with `α^(1/1.45)` on dark-on-light text (richer ink) and `α^(1/0.90)` on light-on-dark text (tightens bright halos/blooming on high-contrast OLED and QD-OLED panels), paired with stem darkening.

### Verified 50%-Coverage Pixel Output (Black-on-White vs. White-on-Black)

Every mode is verified numerically by [`tests/test_coverage_parity.c`](tests/test_coverage_parity.c) and matched between Cairo and GTK4's GSK GPU shader by [`tests/test_gtk4_gsk.c`](tests/test_gtk4_gsk.c):

| Mode | Math Model | Stem Darkening | 50% α Black on White | 50% α White on Black | Intended Use |
| :--- | :--- | :--- | :---: | :---: | :--- |
| **`stock`** | Naive sRGB (`α`) | Off | `128` | `128` | Exact upstream Linux baseline |
| **`accurate`** | Skia-style IEC 61966-2-1 linear-light approximation (`contrast 0.0`) | Off | `188` | `188` | Exact for BoW/WoB; cacheable linear-light approximation |
| **`coretext`** | Linear-light `SkMaskGamma` (`gamma 1.8`, `contrast 0.25`) | On (auto-tapering) | `161` | `174` | Universal default (LCD, HiDPI, OLED) |
| **`oled`** | Perceptual contrast (`1.45` dark / `0.90` light anti-bloom) | On (auto-tapering) | `97` | `118` | High-contrast OLED / QD-OLED anti-bloom |

---

## Architecture (Upstream-Clean & Opt-In by Default)

All three library patches are **strictly opt-in**: when no Clearstem environment variables or FreeType properties are set, FreeType, Cairo, and GTK4 behave **100% identically to upstream**.

The one exception is CFF text in apps that turn on FreeType's own CFF darkening and scale with `FT_Set_Transform`, as Qt does on scaled displays. It is darkened for its on-screen size, so it is lighter than upstream, also with the `stock` preset.

### 1. FreeType (`patches/freetype2/0004-clearstem-stem-darkening-and-gamma.patch`)
- **Native `truetype` driver properties API**: Implements `no-stem-darkening` (default `TRUE`, matching upstream `cff`/`autofitter`) and `darkening-parameters` in `tt_property_set` / `tt_property_get`. Honors `FT_Face_Properties` (`FT_PARAM_TAG_STEM_DARKENING`) > `FT_Property_Set` / `FREETYPE_PROPERTIES` > legacy `CLEARSTEM_DARKEN` > OFF in strict precedence order.
- **Standalone upstream RFC patch**: A branding-free, env-var-free patch targeting only `src/truetype/` is maintained at [`patches/upstream/freetype-truetype-stem-darkening-rfc.patch`](patches/upstream/freetype-truetype-stem-darkening-rfc.patch) (402 lines).
- **Correct post-embolden glyph ink metrics**: Applies outline emboldening *before* `compute_glyph_metrics()` so `metrics.width`, `metrics.height`, `horiBearingX`, `horiBearingY`, and vertical bearings match the emboldened outline CBox (zero glyph clipping) while preserving `horiAdvance` and `linearHoriAdvance` (zero layout/reflow drift).
- **Font-weight & outline-complexity heuristics**: Estimates relative weight from variable-font `wght` axes and `OS/2 usWeightClass` (darker on Light/Thin/Regular, tapering to `0` on Heavy/Bold weights and large `ppem`), and attenuates darkening on dense multi-contour outlines (complex CJK/Indic glyphs) to reduce counter fill-in.
- **Darkens for the on-screen size**: Includes the scale set with `FT_Set_Transform` in the size used for the darkening curve, for TrueType and CFF. Qt passes display scaling that way, so its text would otherwise get the stronger darkening of the unscaled size. FreeType's auto-hinter does its own darkening, which still ignores the transform, and CFF darkening only follows the vertical scale when both differ.
- **No global gamma by default**: `CLEARSTEM_FT_GAMMA` defaults to `1.0` (disabled) so Skia/Chromium/terminals never suffer double-gamma.

### 2. Cairo (`patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch`)
- **Unified math & zero-`pow()` Rec. 709 lookup**: Stores only 3 raw RGB bytes per solid pattern (zero FP work on non-text draws or when Clearstem is off) and computes Rec. 709 linear luminance via static 256-entry IEC 61966-2-1 EOTF + 4097-entry OETF bucket tables lazily in `composite_glyphs()`, with locale-independent `_cairo_strtod` parsing.
- **16 luminance buckets (4 KiB coverage LUT)**: Maps foreground luminance into 16 quantized buckets with exact black (`0.0`) and white (`1.0`) endpoints, caching coverage-adjusted Pixman masks per `(glyph, bucket)` with zero extra eviction work when Clearstem is off.

### 3. GTK4 GSK (`patches/gtk4/0001-clearstem-gsk-polarity-text-gamma.patch`)
- **Unified parser & exact GPU math**: Shares the exact same `CLEARSTEM_MODE` / `CLEARSTEM_GTK_GAMMA` config syntax and Rec. 709 linear luminance calculation as Cairo.
- **Closed-form GPU shader (`gskgpucolorize.glsl`)**: Precomputes per-glyph-quad constants in the vertex shader and evaluates exact closed-form `SkMaskGamma` (Mode 1, zero bucket quantization) or perceptual `pow` (Mode 2) in the fragment shader only when `OUTPUT_COLOR_SPACE == GDK_COLOR_STATE_ID_SRGB`.
- **Zero double-correction**: Draws monochrome glyphs into the cleared atlas tile with `CAIRO_OPERATOR_ADD` (unknown-glyph hex boxes through an alpha group), bypassing Cairo's coverage LUT so GTK4 text is adjusted once on the GPU.

---

## Quick Setup

### Arch Linux (GNOME, KDE Plasma, Hyprland, Sway, Niri, Omarchy)

```bash
git clone https://github.com/aurora-silicon/clearstem.git
cd clearstem
./scripts/install-arch.sh
```

To build without changing the system or desktop, use
`./scripts/install-arch.sh --build-only ./packages` (optionally `--no-gtk4`).
Run it as a regular user in an Arch build environment with `base-devel` and
the dependencies listed in the selected `PKGBUILD`s already installed.
It does not install dependencies or run desktop setup.

Log out and back in (or restart apps) to pick up the new libraries.

Useful flags:
- `--preset coretext|oled|accurate|retina|stock` — pick initial mode (default: `coretext`; use `oled` for QD-OLED anti-bloom)
- `--desktop gnome|kde|hyprland|all` — override auto-detection
- `--keep-fonts` — keep your current UI/mono font families (apply rendering & AA only)
- `--no-gtk4` — skip building `gtk4-clearstem` (FreeType + Cairo only)

### Fedora (GNOME, KDE Plasma, Hyprland, Sway, Niri, generic Wayland; `x86_64` & `aarch64`)

```bash
git clone https://github.com/aurora-silicon/clearstem.git
cd clearstem
./scripts/install-fedora.sh
```

Supports the same flags as `install-arch.sh` (`--preset`, `--desktop`, `--keep-fonts`, `--no-gtk4`), plus `--build-only` to build the patched RPMs into `./clearstem-rpms/` without installing. *(Note: the GTK4 patch targets GTK 4.24.x — Fedora 45+; on older Fedora releases pass `--no-gtk4` for FreeType + Cairo.)*

### GNOME & KDE Plasma on Other Distros (Debian/Ubuntu, NixOS)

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

`stock` also removes Clearstem's Qt Quick rendering and scale-rounding overrides.
Log out and back in if your compositor still holds the previous session environment.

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

Measured via `./tests/run_all.sh --strict --bench` ([`tests/bench_clearstem.c`](tests/bench_clearstem.c)) on Linux `x86_64` (Inter 14 ppem / 11 pt):

| Benchmark | Stock | Clearstem (`accurate` / `coretext` / `oled`) | Notes |
| :--- | :---: | :---: | :--- |
| **FreeType uncached load+render** (38,000 glyphs @ 14 ppem) | `0.49–0.67 µs/glyph` | `1.00–1.10 µs/glyph` (`+0.43–0.51 µs/glyph`) | Paid only on glyph cache misses; `0 µs` on cache hits. |
| **Cairo steady-state, 1 text color** (4,000 runs) | `19.35–23.14 ms` | `19.25–20.61 ms` (`~0%`, within noise) | Static sRGB EOTF/OETF + 16-bucket LUT; zero `pow()` on draw path. |
| **Cairo steady-state, 8 colors cycling** (4,000 runs) | `19.45–21.47 ms` | `19.35–20.11 ms` (`~0%`, within noise) | Fits inside Pixman's glyph cache once per-pattern `pow()` is eliminated. |
| **Cairo steady-state, 16 colors cycling** (4,000 runs) | `20.11 ms` | `20.42 ms` (`+1.5%`) | Stress-tests all 16 luminance buckets simultaneously. |
| **GTK4 GSK GPU wall-clock** (150 frames, 800×400, 15 lines) | `0.173–0.191 ms/frame` | `0.170–0.186 ms/frame` (`~0%`, within noise) | Wall-clock including render + texture readback; zero extra atlas entries. |

---

## Automated Regression Test Suite

Run all automated tests (and optional strict GPU / benchmark modes) against either installed libraries or a local build via `CLEARSTEM_LD_LIBRARY_PATH`:

```bash
./tests/run_all.sh                  # Run all functional & visual-parity tests
./tests/run_all.sh --strict         # Fail if either OpenGL or Vulkan GSK backend is unavailable
./tests/run_all.sh --strict --bench # Strict dual-GPU tests + CPU/GPU/cache benchmarks
./tests/render_modes.sh             # Regenerate docs/modes-comparison.png
```

What the current regression suite verifies:
- [`tests/test_freetype.c`](tests/test_freetype.c): Opt-in upstream default (`no-stem-darkening=1`), `FT_Property_Set`/`FT_Property_Get` validation & monotonicity checks, per-face `FT_Face_Properties` (`FT_PARAM_TAG_STEM_DARKENING`), strict precedence (`FT_Property_Set` & `FT_Face_Properties` override `CLEARSTEM_DARKEN=0`), exact post-embolden CBox ink metrics & preserved `horiAdvance`, zero bitmap clipping across 8–48 ppem, zero darkening at large sizes (`48 ppem`), variable-font `wght` axis attenuation (`InterVariable`), Arabic/Indic(Gujarati)/CJK outline safety, skip guards (`FT_LOAD_NO_SCALE`, `FT_LOAD_COLOR`), and env-parser overflow fuzzing.
- [`tests/test_coverage_parity.c`](tests/test_coverage_parity.c): Exact 50%-coverage Cairo pixel outputs for `stock`, `accurate`, `coretext`, `oled`, opt-in default check, and `#007AFF` Rec. 709 color check reporting both the Skia foreground-aware approximation and an independent true per-channel linear-light reference.
- [`tests/test_gtk4_gsk.c`](tests/test_gtk4_gsk.c): Independently tests **both OpenGL (GLSL) and Vulkan (SPIR-V)** GTK4 GPU renderers against Cairo across `unset`, `stock`, `accurate`, `coretext`, `oled` on white, black, and `#007AFF` blue text, verifies OpenGL-vs-Vulkan shader parity (`<0.05` ink), and verifies **zero double-correction** (`CLEARSTEM_GTK_GAMMA` unaffected by `CLEARSTEM_CAIRO_GAMMA`).
- [`research/ibm-plex/`](research/ibm-plex/README.md): Reproducible `6–32 ppem` IBM Plex Sans diagnostic separating OpenType `gasp` behavior (`9–16 ppem`) from Linux native TrueType bytecode stem-snapping cliffs (`+49.3%` raw / `+36.6%` `ppem²`-normalized ink jump at `22 → 23 ppem` on `'e'`, eliminated by hintless + Clearstem stem darkening).
- [`research/font-corpus/`](research/font-corpus/README.md): Hardened **69-face, 13-writing-system** rasterization benchmark (TrueType hinted/unhinted, CFF/OTF, variable `wght` sweeps) measuring normalized ink stability, `≥10%` cliffs (`35/69` native & `49/69` autohint vs `0/69` Clearstem), small-size counter preservation, advance drift, fractional subpixel contrast shimmer (`3.42%` vs `7.63%` native / `7.04%` hintless), and uncached rasterization speed (`3.21×` faster than native).
- [`research/fontations/`](research/fontations/README.md): End-to-end Chromium/Skia/Fontations (`skrifa 0.50.0`) pipeline trace, Fontlab `LD_PRELOAD` audit, 69-face Skrifa benchmark, safeguarded `no_std + alloc` safe-Rust prototype with reusable `DarkenScratch` buffers (`2.03 µs/glyph`, `1.38×` speedup, `0` steady-state reallocs), **25-face held-out unseen-font validation** (`6.39% → 4.53%` contrast swing, `98.9–100%` counter preservation, `0` cliffs), `9/9` cache/scratch correctness tests, and independent upstream RFC for `googlefonts/fontations` `#1407` & `#1493`.
- [`research/glyph-positioning/`](research/glyph-positioning/README.md): 69-face, 13-script kerning accuracy, cumulative paragraph advance drift, `100%–200%` scaling invariance, glyph-origin phase quantization, live GTK4/Qt6/Chromium probes, RGB LCD separation, and CoreText companion harness.
- **[`docs/TECHNICAL_REPORT.md`](docs/TECHNICAL_REPORT.md)**: Consolidated technical report — *Clearstem: Adaptive Optical Compensation and Resolution-Independent Typography Across Modern Text Rendering Engines* — separating established findings, experimental results, subjective trade-offs, and open review questions.
- [`research/cairo-subpixel-clip-upstream/`](research/cairo-subpixel-clip-upstream/README.md): Code-reviewed upstream submission package against Cairo `master` (`2b02ee86bd15`, post-`#990`) + unmodified FreeType (`7f8530a61d46`), resolving two unfixed `cairo-ft` bbox clipping defects (`3,863 → 0` failures, `FT_Outline_Get_BBox` + FIR LCD padding + native `CAIRO_TEST(ft_glyph_bbox_extents)` passing on `image`, `xlib`, and `ASan+LSan+UBSan`), with [`CODE_REVIEW.md`](research/cairo-subpixel-clip-upstream/CODE_REVIEW.md) and [`MR_DRAFT.md`](research/cairo-subpixel-clip-upstream/MR_DRAFT.md).
- [`research/freetype-rfc/`](research/freetype-rfc/RFC-optional-truetype-stem-darkening.md): Independent RFC for optional, off-by-default adaptive TrueType stem darkening using FreeType's existing properties API (`no-stem-darkening`, `darkening-parameters`, `FT_PARAM_TAG_STEM_DARKENING`).
- [`research/qt6-gamma/`](research/qt6-gamma/README.md): Qt 6.12.1 (`qtbase` + `qtdeclarative`) gamma-corrected text compositing trace and Wayland/XCB/Offscreen + Qt Widgets/Qt Quick benchmarks, plus a minimal 43-line `qtbase` patch reusing Qt6's existing `FontSmoothingGamma = 1.7` LUT (`1.63×–1.71×` → `1.19×–1.21×` BoW/WoB parity with CFF).
- [`research/pixel-aligned-fonts/`](research/pixel-aligned-fonts/README.md): Bit-exact preservation audit on Erik's `Unbroken` font (`+28.1%` unguarded stem bloat / `856` bleed pixels → `49/49` bit-exact checks under opt-out), end-to-end Fontconfig/Cairo/Pango/GTK4/Qt6/Skia propagation audit, curved-glyph coverage correction proof (`-17.24%` BoW / `+15.63%` WoB even with outline darkening off), optional conservative geometry detector (`0/1,775` false positives), and standardized `opticalcompensation` policy proposal (`default` / `optical` / `perceptual` / `preserve`).
- [`research/macos-parity/`](research/macos-parity/README.md): CoreGraphics/CoreText `AppleFontSmoothing` 0–3 dilation characterization harness (`6–64 ppem`, `wght 100–900`, H vs V stems, 6 contexts, 16 phases) with Clearstem Linux baseline CSVs and nested $F$-test comparison script (macOS hardware run pending).

---

## Independent Upstream Contribution Roadmap *(Scope Frozen Pending External Validation)*

Core algorithm and feature scope are now **frozen** pending real macOS CoreGraphics measurements and independent benchmark reproduction. Each upstream contribution is maintained independently in recommended submission order:

| Order | Project | Contribution | Readiness |
| :---: | :--- | :--- | :--- |
| **1** | **Cairo** | Hinted `HINT_METRICS_OFF` bbox clipping + FIR LCD padding fixes + native `cairo-test-suite` test | **Code-reviewed, ASan/LSan/UBSan & `image`/`xlib` verified** — [`MR_DRAFT.md`](research/cairo-subpixel-clip-upstream/MR_DRAFT.md) |
| **2** | **Fontations** | Safe `no_std + alloc` adaptive stem compensation + `DarkenScratch` + 94-face dataset (`#1407`, `#1493`) | **Issue response, prototype & 25-face held-out validation ready** — [`ISSUE_1407_1493_RESPONSE.md`](research/fontations/ISSUE_1407_1493_RESPONSE.md) |
| **3** | **FreeType** | Optional off-by-default adaptive TrueType stem darkening via existing properties API | **Independent RFC & patch ready** — [`RFC-optional-truetype-stem-darkening.md`](research/freetype-rfc/RFC-optional-truetype-stem-darkening.md) |
| **4** | **Skia** | Linux `SkTypeface_Fontations` A8 `SkMaskGamma` policy inconsistency | **Source trace & isolation measurements ready** — [`pipeline-architecture.md`](research/fontations/pipeline-architecture.md) |
| **5** | **Qt (`qtbase`)** | Extend `QFontEngineFT` gamma detection to TrueType/autofitter (+ discuss floor-quantization bias) | **Minimal 43-line patch ready** (needs per-face exclusion hook) — [`research/qt6-gamma/`](research/qt6-gamma/README.md) |
| **6** | **GTK4** | Optional configurable GPU glyph coverage compensation (`gskgpucolorize`) | **Experimental implementation & dual-GPU tests ready** — [`patches/gtk4/`](patches/gtk4/) |
| **7** | **Fontconfig** | Standardized `opticalcompensation` per-font policy (`auto`/`none`/`outline-only`/`coverage-only`) | **Design proposal & toolkit hook map ready** — [`research/pixel-aligned-fonts/`](research/pixel-aligned-fonts/README.md) |

---

## App & Toolkit Coverage

| Apps / Toolkit | What Clearstem Applies |
| :--- | :--- |
| **GTK4 / libadwaita** (GNOME apps, Nautilus, Ptyxis) | FreeType stem darkening + `gtk4-clearstem` GPU linear-light or perceptual shader (zero double-correction). |
| **GTK3 / Pango / Cairo / GNOME Shell** | FreeType stem darkening + `cairo-clearstem` 16-bucket cached Pixman masks. |
| **Chrome, Chromium, Electron, WebKitGTK** | FreeType stem darkening (`CLEARSTEM_FT_GAMMA=1.0`) + Skia's own `SkMaskGamma` (**zero double-gamma**). |
| **KDE Plasma / Qt6 Quick / Quickshell** | FreeType stem darkening + `QML_DISABLE_DISTANCEFIELD=1` + `PassThrough` fractional scaling. |
| **Rust / Linebender (`parley`, `skrifa`, `swash`, `vello`)** | Pure-Rust companion crate [`rust/clearstem/`](rust/clearstem/README.md) (`#![forbid(unsafe_code)]`) with Parley 0.14 helpers, `skrifa::OutlinePen` emboldening, `swash` integration, true per-channel linear blending, and WGSL snippets. |
| **GPU Terminals** (Kitty, Foot, Ghostty, Alacritty) | FreeType stem darkening + Fontconfig (`hintnone`, `rgba=none`); each terminal keeps its own GPU blending with **zero double-gamma** (statically bundled FreeType builds excluded). |

---

## Pure-Rust Crate for Parley / Linebender (`rust/clearstem/`)

For pure-Rust UI/text stacks using [`parley`](https://github.com/linebender/parley), `skrifa`, `swash`, or `vello`/`wgpu` (no FreeType/Cairo/GTK dependency), [`rust/clearstem/`](rust/clearstem/README.md) ports the exact Clearstem v2.1 stem-darkening curve and coverage compositing math in safe Rust:

- **Parley 0.14 integration (`parley` feature)**: `darkening_for_run` / `darkening_for_glyph_run` reads font size, variable-font `wght` coordinates, and `OS/2 usWeightClass` directly from a Parley run.
- **`skrifa` outline adapter (`skrifa` feature)**: `EmboldenPen<P: OutlinePen>` applies signed-area outward normal offset with clamped miters before passing contours to Vello/Kurbo/tiny-skia.
- **`swash` & CPU/GPU compositing (`swash` feature, `wgsl::WGSL_SNIPPET`)**: `swash_ext::apply_darkening`, `CoverageLut` (exact C parity), **`blend_srgb_true_linear`** (exact per-channel IEC 61966-2-1 linear blending when the real destination pixel is available), and copy-paste WGSL functions.

![Parley + Swash + Clearstem 4-Mode Comparison](docs/parley-modes.png)
*Rendered via `cd rust/clearstem && cargo run --example parley_modes --all-features -- /tmp/parley-modes.png`.*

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
