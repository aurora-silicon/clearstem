# Low/Medium-DPI Clearstem Preset Investigation (142 PPI @ 125% IPS)

> **Status:** Experimental research branch (`research/low-dpi-preset`, branched directly off `main` and strictly separate from frozen `research/positioning-and-validation`). **Existing Clearstem defaults have NOT been changed** pending real-hardware feedback from Ahmed.

## 1. Target Hardware & Physical PPEM Profile

Based on real-world user feedback (**Ahmed**):

| Parameter | Value |
|---|---|
| OS / Compositor / Shell | CachyOS + **Niri** (Wayland) + **Noctalia** (Qt6 / Quickshell) |
| Display | 15.6-inch 1920×1080 IPS (`141.21` exact / `~142 PPI`, RGB stripe) |
| Wayland Scale | `125%` (`1.25×` fractional scale, `120` effective DPI) |
| Target Font Stack (all TrueType `.ttf`) | `Adwaita Sans`, `Noto Serif`, `JetBrainsMono Nerd Font`, `Noto Sans Arabic` |
| Typical UI / Code / Body Sizes | `8–12 pt` → **`13.33, 15.00, 16.67, 18.33, 20.00` physical ppem** |

At `142 PPI` (`125%`), a standard `10 pt` UI glyph is only **`16.67` physical pixels** tall (`15 px` at `9 pt`, `13.33 px` at `8 pt`). At these physical pixel densities, unhinted horizontal bars (`e`, `E`, `H`, `a`, `ـ` kashida, `_`) frequently straddle two scanlines at 50%/50% coverage, creating noticeable vertical softness on a 1080p IPS panel compared to 220+ PPI Retina displays.

---

## 2. Active Darkening & Gamma Path Audit (Zero Double-Compensation)

Measured directly against freshly built `freetype2-clearstem 2.15.0` (all four patches from `arch/freetype2-clearstem/`) and Qt `6.12.1` Quick (`QQuickRenderControl` offscreen `QRhi::OpenGLES2` backend). Raw data: [`results/active_path_audit.csv`](results/active_path_audit.csv).

### 2.1 FreeType Driver Mutual Exclusion (`autofitter` vs `truetype`)

| Font (all `.ttf`) | `hintnone` (`FT_LOAD_NO_HINTING`) | `hintslight` (`FT_LOAD_TARGET_LIGHT`) | `hintfull` (`FT_LOAD_DEFAULT`) | Double-Darkening? |
|---|---|---|---|---|
| `Adwaita Sans` (VF) | `truetype` only (`+13.46%`) | `autofitter` only (`+6.37%`) | neither (`+0.00%`) | **None** |
| `Noto Serif` | `truetype` only (`+15.03%`) | `autofitter` only (`+11.05%`) | `truetype` only (`+15.23%`) | **None** |
| `JetBrainsMono Nerd Font` | `truetype` only (`+14.33%`) | `autofitter` only (`+13.91%`) | `truetype` only (`+12.56%`) | **None** |
| `Noto Sans Arabic` | `truetype` only (`+15.21%`) | `autofitter` only (`+17.64%`) | `truetype` only (`+15.50%`) | **None** |

**Why zero double-darkening is guaranteed in `freetype2-clearstem`:**
1. Under `hintslight` (`FT_LOAD_TARGET_LIGHT`), FreeType routes outline loading through the autofitter, which internally calls `TT_Load_Glyph()` with `FT_LOAD_NO_SCALE`. In `0004-clearstem-stem-darkening-and-gamma.patch`, `tt_apply_stem_darkening()` returns immediately when `FT_LOAD_NO_SCALE` is set — so `truetype` darkening **never** stacks on top of `autofitter` darkening (including for `Noto Sans Arabic`).
2. Under `hintnone` (`FT_LOAD_NO_HINTING`), the autofitter does not run, so only `truetype` stem darkening runs.
3. `FREETYPE_PROPERTIES` (`truetype:no-stem-darkening=0`) takes precedence over legacy `CLEARSTEM_DARKEN` (`driver->no_stem_darkening_set == TRUE`), so `CLEARSTEM_DARKEN` never double-scales `FREETYPE_PROPERTIES`.

### 2.2 Gamma & Compositing Double-Compensation Map

| Layer / Knob | Active Scope | Interaction / Guardrail |
|---|---|---|
| `CLEARSTEM_FT_GAMMA` (`ftsmooth.c`) | `FT_PIXEL_MODE_GRAY` only (no-op on LCD) | **Must remain `1.0` (disabled).** Setting `1.12` on Qt6 `NativeRendering` stacks `+2.8%` BoW (`1363.3 → 1401.6`) and `+3.7%` WoB (`874.9 → 907.6`) on top of autofitter darkening — pure double compensation. |
| `CLEARSTEM_CAIRO_GAMMA` / `CLEARSTEM_GTK_GAMMA` | Cairo & GTK4 GSK compositors (not Qt6) | Foreground-aware `linear:1.8,0.25` (or `linear:1.8,0.15`) is complementary to stem darkening (fixes sRGB blending asymmetry without thickening WoB). Avoid pairing `perceptual:1.45,0.90` with heavy darkening on 142 PPI IPS. **Note:** unpatched upstream Cairo `1.18.x` clips 1 px off vertically hinted outlines under `CAIRO_HINT_METRICS_OFF` + `hintslight` (Cairo `#987`, fixed in `cairo-clearstem` / PR #7). |
| Qt 6 `NativeRendering` | `QFontEngineFT` → sRGB alpha blend | No linear-light gamma on TrueType by default (`WoB/BoW ≈ 0.59–0.64` at 17 px); responds 100% (`24/24`) to FreeType hinting and stem darkening. |
| Qt 6 `DistanceField` (`Text.QtRendering`) | 64-ppem SDF atlas → GPU shader | **Ignores FreeType hinting/darkening/LCD/gamma** (`max_d_phys ≤ 0.14`, `<0.011%`), AND forces its own RGB subpixel shader even when Fontconfig says `rgba=none`. |
| Qt 6 `CurveRendering` (`Text.CurveRendering`) | GPU quadratic Bézier rasterizer | **100% independent** (`0/24` changed, identical pixel hashes) of FreeType/Fontconfig; zero risk of double compensation. |

---

## 3. FreeType Comparison: `hintslight + autofitter` vs `hintnone + native TrueType`

Measured across all 4 fonts at 5 identical physical sizes (`13.33, 15.00, 16.67, 18.33, 20.00` ppem; 20 font×size pairs per config) with HarfBuzz shaping and unrounded advances. Raw data: [`results/preset_comparison.csv`](results/preset_comparison.csv), [`results/counter_audit.csv`](results/counter_audit.csv).

### 3.1 Corpus Averages Across 4 Fonts × 5 Physical PPEMs (`13.33–20.00 ppem`)

| Config | Mean Ink | Horiz. Sharpness | Vert. Sharpness | X-Phase Ink CV | Max X Advance Error vs Unhinted | Mean / Max RGB Fringe |
|---|---:|---:|---:|---:|---:|---:|
| `stock_hintnone_gray` | `31.79` | `0.5851` | `0.5937` | `0.10%` | **`0.000000 px`** | `0.0000 / 0.0000` |
| `stock_hintslight_gray` | `31.57` | `0.6217` | `0.6036` | `0.06%` | **`0.000000 px`** | `0.0000 / 0.0000` |
| `hintnone_tt_default_gray` | `36.32` (`+14.2%`) | `0.5905` | `0.5879` | `0.10%` | **`0.000000 px`** | `0.0000 / 0.0000` |
| `hintnone_tt_light_gray` | `34.83` (`+9.6%`) | `0.5893` | `0.5899` | `0.11%` | **`0.000000 px`** | `0.0000 / 0.0000` |
| `hintslight_af_default_gray` | `35.55` (`+11.8%`) | **`0.6319`** | `0.5989` | `0.07%` | **`0.000000 px`** | `0.0000 / 0.0000` |
| `hintslight_af_light_gray` | `34.11` (`+7.3%`) | **`0.6297`** | **`0.6011`** | **`0.06%`** | **`0.000000 px`** | `0.0000 / 0.0000` |
| `hintslight_af_def_lcd_def` | `35.49` | `0.5468`* | `0.2363`* | `0.03%` | **`0.000000 px`** | `0.2588 / 0.6353` |
| `hintslight_af_light_lcd_lgt` | `34.09` | `0.5538`* | `0.2548`* | `0.03%` | **`0.000000 px`** | `0.2995 / 0.6667` |

*\*Note: For LCD bitmaps, sharpness is computed on luminance-collapsed RGB pixels, where horizontal FIR filtering spreads energy across R/G/B channels; physical horizontal resolution on a native 1:1 RGB stripe panel is higher than the grayscale-collapsed metric indicates, at the cost of chromatic fringing (`0.26–0.30` mean, `0.635–0.667` max).*

### 3.2 Per-Font Breakdown at `16.67 ppem` (`10 pt @ 125%`)

| Font | `stock_hintnone` (ink / h_shrp) | `hintnone_tt_default` (ink / h_shrp) | `hintslight_af_default` (ink / h_shrp) | `hintslight_af_light` (ink / h_shrp) |
|---|---|---|---|---|
| `Adwaita Sans` | `33.48` / `0.6099` | `38.35` (`+14.5%`) / `0.5899` | `34.61` (`+3.4%`) / **`0.6365`** | `33.86` (`+1.1%`) / **`0.6352`** |
| `Noto Serif` | `35.15` / `0.6379` | `40.54` (`+15.3%`) / `0.6519` | `40.22` (`+14.4%`) / **`0.6813`** | `38.77` (`+10.3%`) / **`0.6789`** |
| `JetBrainsMono Nerd Font` | `34.71` / `0.5953` | `39.88` (`+14.9%`) / `0.5797` | `38.25` (`+10.2%`) / `0.6108` | `36.48` (`+5.1%`) / **`0.6180`** |
| `Noto Sans Arabic` | `19.74` / `0.5801` | `22.82` (`+15.6%`) / `0.5741` | `23.00` (`+16.5%`) / **`0.5977`** | `21.52` (`+9.0%`) / `0.5818` |

### 3.3 Interior Counter Integrity (`13.33–16.67 ppem`, Small UI Sizes)

Across 66 closed-counter glyph checks (`e`, `a`, `o`, `g`, `s`, `8`, `0`, `B`, `R`, Arabic `ه`/`م`/`و` at `13.33, 15.00, 16.67 ppem`):
- `stock_hintnone`: `60/66` (`90.9%`) open, `15.59` avg open px
- `hintnone_tt_default`: `62/66` (`93.9%`) open, `14.48` avg open px
- `hintslight_af_default`: **`63/66` (`95.5%`)** open, `14.59` avg open px (lowest `min_interior_cov = 0.046`)
- `hintslight_af_light`: `62/66` (`93.9%`) open, **`15.21` avg open px** (closest to stock counter openness!)

**Attribution & Takeaway:**
- **Most of the horizontal stroke-sharpness improvement comes from slight hinting itself:** `stock_hintnone` (`0.5851`) → `stock_hintslight` (`0.6217`, **`+6.3%`**). Autofitter stem darkening provides a smaller additional sharpness increase (`0.6217 → 0.6297` light / `0.6319` default) while primarily adjusting optical weight and dark-mode luminance balance. *(Note: `horiz_sharpness` is an objective edge-gradient sharpness proxy, not a direct measure of subjective readability.)*
- Because FreeType's `hintslight` is **strictly Y-only hinting**, horizontal layout advances and kerning remain bit-exact (`0.000000 px` error vs unhinted) on every font including Arabic shaping, counters stay cleaner (`15.21` vs `14.48` avg open px), and `hintslight_af_light` (`500,250,1000,175,1667,125,2333,0`) avoids the `+14.5%` weight bloat `hintnone_tt_default` adds to `Adwaita Sans` and `JetBrainsMono`.

---

## 4. Qt 6.12.1 Quick Three-Renderer Investigation (Noctalia / Quickshell)

Tested all three Qt Quick `Text.renderType` modes independently with `QML_DISABLE_DISTANCEFIELD` **unset** (so `Text.QtRendering` exercises genuine GPU SDF rendering, rather than falling back to `NativeRendering`), using `QQuickRenderControl` into an offscreen `QRhi::OpenGLES2` texture. Raw data: [`results/qt6_quick_modes.csv`](results/qt6_quick_modes.csv).

> **Methodological scope:** `probe_qt6_low_dpi.cpp` renders physical-pixel-sized text (`15, 17, 20 px`, matching `9–12 pt` at `125%`) directly into a `1×` offscreen `QRhi::OpenGLES2` texture. This isolates Qt Quick's three text rasterizers (`NativeRendering`, `DistanceField`, `CurveRendering`) at the target physical ppem, and does **not** exercise Niri's live Wayland `wp_fractional_scale_v1` negotiation or compositor resampling pipeline end-to-end. Live Niri compositor behavior still requires on-hardware visual validation.

### 4.1 Averages Across All 4 Fonts at `17 px` (`10 pt @ 125%`)

| Qt Quick `renderType` | Config | BoW Phys Ink | WoB Phys Ink | `WoB/BoW` | BoW Horiz. Sharp | WoB Horiz. Sharp | RGB Chroma Px | Config Sensitivity |
|---|---|---:|---:|---:|---:|---:|---:|---|
| `NativeRendering` | `stock_hintnone_gray` | `1233.6` | `726.5` | `0.589` | `0.6516` | `0.6683` | `0` | Baseline |
| `NativeRendering` | `hintnone_tt_default_gray` | `1385.3` | `861.8` | `0.622` | `0.6598` | `0.6642` | `0` | `24/24` changed |
| `NativeRendering` | `hintnone_tt_light_gray` | `1336.8` | `817.7` | `0.612` | `0.6538` | `0.6679` | `0` | `24/24` changed |
| `NativeRendering` | `hintslight_af_default_gray` | `1363.3` | `874.9` | **`0.642`** | **`0.7253`** | `0.6636` | `0` | `24/24` changed |
| `NativeRendering` | `hintslight_af_light_gray` | `1320.6` | `830.1` | `0.629` | **`0.7162`** | `0.6643` | `0` | `24/24` changed |
| `NativeRendering` | `hintslight_af_light_rgb` | `1335.8` | `809.9` | `0.606` | `0.6891` | `0.6296` | `16,516` | `24/24` changed |
| `NativeRendering` | `hintslight_af_default_ftgamma112` | `1401.6` | `907.6` | `0.648` | `0.7311` | `0.6566` | `0` | `24/24` (**double comp!**) |
| **`DistanceField`** (`QtRendering`) | *(all 7 configs identical)* | `1256.3` | `679.4` | **`0.541`** | **`0.6285`** | **`0.6107`** | **`16,898`** | **Insensitive (`<0.011%`)** |
| **`CurveRendering`** | *(all 7 configs identical)* | `1242.4` | `801.5` | **`0.645`** | `0.7034` | **`0.7617`** | **`0`** | **`0/24` (100% independent)** |

Layout widths (`implicitWidth`) had **`max_width_delta = 0.000 px`** across every config and every font (`AdwaitaSans = 356.28`, `JetBrainsMono = 397.31`, `NotoSansArabic = 132.84`, `NotoSerif = 369.00`).

### 4.2 Critical Qt6 / Noctalia / Niri Takeaways

1. **Why `DistanceField` looks bad at 142 PPI @ 125%:** Default Qt Quick `DistanceField` has the **worst sharpness** (`BoW_hs = 0.6285`, dropping to `0.5985` at 20 px), the **worst dark-mode thinning** (`WoB/BoW = 0.505` at 15 px, `0.541` at 17 px), ignores FreeType stem darkening and `hintslight`, **AND still emits `16,898` RGB subpixel-fringed pixels even when Fontconfig sets `rgba=none`**! Keeping `QML_DISABLE_DISTANCEFIELD=1` is therefore essential for Noctalia/Quickshell.
2. **Niri environment propagation trap:** Clearstem writes `~/.config/environment.d/10-clearstem.conf` and calls `systemctl --user set-environment`. On **Niri**, if Noctalia is spawned directly via `spawn-at-startup` before or outside a `systemd --user` session environment, `QML_DISABLE_DISTANCEFIELD=1` and `FREETYPE_PROPERTIES` may never reach Noctalia — leaving it silently stuck on `DistanceField`! Verifying `/proc/$(pidof qs)/environ` (or mirroring the vars in `~/.config/niri/config.kdl`'s `environment { ... }` block) is critical.
3. **`NativeRendering` + `hintslight_af_light_gray` vs `hintnone_tt_default_gray`:** In Qt6 `NativeRendering`, `hintslight_af_light_gray` increases 17 px horizontal sharpness by **`+8.5%`** (`0.6598 → 0.7162`), improves dark-mode `WoB/BoW` balance (`0.629` vs `0.622`), and avoids heavy BoW bloat (`1320.6` vs `1385.3`, `-4.7%` lighter on black-on-white). `hintslight_af_default_gray` pushes `BoW_hs` to `0.7253` and `WoB/BoW` to `0.642` if a slightly punchier weight is preferred.
4. **`CurveRendering` deserves direct investigation with Noctalia's maintainers:** Unmodified Qt Quick `CurveRendering` achieves competitive black-on-white sharpness (`0.7034`), the highest white-on-black sharpness (`0.7617`), zero chromatic fringing (`0` px), and `WoB/BoW = 0.645` **without any Clearstem FreeType modifications**. Because Qt 6 has no global env var to force `CurveRendering` system-wide, recommending `QQuickWindow::setTextRenderType(QQuickWindow::CurveTextRendering)` (or per-`Text` opt-in) directly to Noctalia/Quickshell maintainers is worth exploring, subject to real-world GPU/memory performance and visual testing on 1080p panels.

---

## 5. Grayscale vs. RGB LCD AA Under Niri `125%` Fractional Scaling

| Property | Grayscale (`rgba=none`) | RGB LCD (`rgba=rgb`, `lcddefault`) |
|---|---|---|
| Chromatic fringing | **`0.000`** | `0.26–0.30` mean / `0.635` max (`16,516` px at 17 px Qt6) |
| Qt6 `NativeRendering` BoW / WoB sharpness | **`0.7162` / `0.6643`** (`WoB/BoW = 0.629`) | `0.6891` / `0.6296` (`WoB/BoW = 0.606`, sRGB-blended LCD) |
| Native `wp_fractional_scale_v1` clients (Qt6, GTK4, modern Chromium) | Clean | Higher 3× horizontal subpixel addressability on RGB-stripe IPS; subtle color fringe on dark UI |
| Integer `2×`-downscaled Wayland & XWayland clients under Niri `125%` | **Clean** (isotropic resampling) | **Degrades severely** (compositor downscaling misaligns R/G/B subpixels → rainbow edges) |

**Recommendation:** Keep **grayscale (`rgba=none`)** as the safe default for any low/medium-DPI preset, and offer **RGB LCD (`rgba=rgb`, `lcddefault`)** strictly as an explicit opt-in variant for users whose primary apps all support native `wp_fractional_scale_v1` on a standard RGB-stripe IPS panel.

---

## 6. `--keep-fonts` Audit & Verified Fix

Auditing `main` exposed **three concrete bugs** when users pass `--keep-fonts`:

1. **`scripts/setup-desktop.sh` (`configure_fontconfig`)** ignored `$KEEP_FONTS` and unconditionally copied full `fontconfig/60-clearstem.conf`, hijacking `sans-serif` → `Inter`, `serif` → `Source Serif 4` (`binding="strong"`), `ui-monospace` → `GeistMono Nerd Font`, and injecting `<alias>` blocks that altered multilingual fallback ordering.
2. **`scripts/install-arch.sh`** unconditionally `pacman -S`-installed `inter-font`, `adobe-source-serif-fonts`, and `otf-geist-mono-nerd` even with `--keep-fonts`.
3. **`scripts/setup-desktop.sh`** unconditionally rewrote `~/.config/fontconfig/fonts.conf` `hintslight`/`rgb` entries to `hintnone`/`none` (safe for `hintnone` defaults, but incompatible with any future `hintslight` preset if blindly re-run).

**Fix implemented on `research/low-dpi-preset` (defaults unchanged when `--keep-fonts` is omitted; recommended to ship as a standalone installer fix PR independent of the experimental low-DPI preset):**
- Added [`fontconfig/60-clearstem-rendering-only.conf`](../../fontconfig/60-clearstem-rendering-only.conf) (strictly `<match target="font">`, zero `<alias>`, `family`, or `embeddedbitmap` overrides — preserving bitmap/pixel-font preferences too).
- Updated [`scripts/setup-desktop.sh`](../../scripts/setup-desktop.sh) to copy `60-clearstem-rendering-only.conf` when `--keep-fonts` is set.
- Updated [`scripts/install-arch.sh`](../../scripts/install-arch.sh) to skip installing `inter-font`, `adobe-source-serif-fonts`, and `otf-geist-mono-nerd` when `--keep-fonts` is set.
- Verified with an isolated Fontconfig sandbox ([`src/audit_keep_fonts.py`](src/audit_keep_fonts.py) → [`results/keep_fonts_audit.txt`](results/keep_fonts_audit.txt)):
  - Old `60-clearstem.conf`: **`2/8`** fallback chains preserved (`6/8` mutated, displacing `Adwaita Sans`, `Noto Serif`, and reordering `Noto Sans Arabic`).
  - Fixed `--keep-fonts` (`60-clearstem-rendering-only.conf`), `exp_lowdpi_gray`, and `exp_lowdpi_rgb`: **`8/8` (`100%`)** fallback chains preserved identically.

---

## 7. Candidate Experimental Presets (For Hardware Validation Only)

None of these alter existing defaults (`coretext` remains untouched on `main`). Rendering-only Fontconfig drop-ins are provided under [`fontconfig/`](fontconfig/).

| Candidate | Fontconfig (rendering-only) | `FREETYPE_PROPERTIES` | `CLEARSTEM_FT_GAMMA` | `CLEARSTEM_CAIRO_GAMMA` / `GTK` | Qt6 Env |
|---|---|---|---|---|---|
| **A (Primary recommendation): `lowdpi-light-gray`** | [`60-clearstem-lowdpi-gray.conf`](fontconfig/60-clearstem-lowdpi-gray.conf) (`hintslight`, `rgba=none`) | `autofitter:no-stem-darkening=0 autofitter:darkening-parameters=500,250,1000,175,1667,125,2333,0` *(+ CFF/Type1/TT same light curve)* | `1.0` | `linear:1.8,0.20` | `QML_DISABLE_DISTANCEFIELD=1`, `QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough` |
| **B (Punchier dark-mode): `lowdpi-default-gray`** | [`60-clearstem-lowdpi-gray.conf`](fontconfig/60-clearstem-lowdpi-gray.conf) (`hintslight`, `rgba=none`) | `autofitter:no-stem-darkening=0 autofitter:darkening-parameters=500,325,1000,250,1667,200,2333,0` | `1.0` | `linear:1.8,0.25` | Same |
| **C (Opt-in LCD): `lowdpi-light-rgb`** | [`60-clearstem-lowdpi-rgb.conf`](fontconfig/60-clearstem-lowdpi-rgb.conf) (`hintslight`, `rgba=rgb`, `lcddefault`) | Same light curve as A | `1.0` | `linear:1.8,0.20` | Same |
| **D (Hintless baseline): `hintnone-light-gray`** | `60-clearstem-rendering-only.conf` (`hintnone`, `rgba=none`) | `truetype:no-stem-darkening=0 truetype:darkening-parameters=500,250,1000,175,1667,125,2333,0` | `1.0` | `linear:1.8,0.20` | Same |

---

## 8. Draft Hardware Feedback Request for Ahmed

> Hey Ahmed — thanks again for the detailed feedback on your CachyOS + Niri + Noctalia setup (15.6" 1080p IPS @ 125% with Adwaita Sans, Noto Serif, JetBrainsMono Nerd Font, and Noto Sans Arabic).
>
> We benchmarked your exact font stack and physical pixel sizes (`13.3–20 ppem`) across FreeType and all three Qt6 Quick renderers, and caught two real bugs along the way:
> 1. `--keep-fonts` wasn't actually keeping your Fontconfig aliases/fallback order (`60-clearstem.conf` still replaced `sans-serif`/`serif`/`ui-monospace` and reordered fallbacks). We have a rendering-only fix ready on a separate test branch.
> 2. Qt6 Quick's default `DistanceField` renderer ignores FreeType stem darkening/hinting AND applies its own blurry RGB subpixel shader even when Fontconfig is grayscale. On Niri, if `QML_DISABLE_DISTANCEFIELD=1` and `FREETYPE_PROPERTIES` aren't in Noctalia's process environment (e.g., `environment { ... }` in `config.kdl`), Noctalia silently stays on `DistanceField`.
>
> Before we touch any Clearstem defaults, could you try two quick A/B tests on your 1080p IPS screen (keeping all your fonts untouched) and let us know what looks cleanest to your eyes?
>
> **Step 0 — Verify Noctalia sees the env vars & your fonts stay untouched:**
> ```bash
> tr '\0' '\n' < /proc/$(pgrep -n -f 'qs|quickshell|noctalia')/environ | grep -E 'FREETYPE|QML_DISABLE|CLEARSTEM|QT_SCALE'
> fc-match sans-serif && fc-match serif && fc-match monospace && fc-match sans-serif:lang=ar
> ```
>
> **Test A (Recommended candidate — `hintslight` + light autofitter darkening + grayscale):**
> - Copy `research/low-dpi-preset/fontconfig/60-clearstem-lowdpi-gray.conf` to `~/.config/fontconfig/conf.d/60-clearstem.conf` and run `fc-cache -f`.
> - Set in `~/.config/niri/config.kdl` `environment { ... }` (and restart Noctalia / test apps):
>   - `FREETYPE_PROPERTIES "cff:no-stem-darkening=0 type1:no-stem-darkening=0 t1cid:no-stem-darkening=0 autofitter:no-stem-darkening=0 truetype:no-stem-darkening=0 cff:darkening-parameters=500,250,1000,175,1667,125,2333,0 autofitter:darkening-parameters=500,250,1000,175,1667,125,2333,0 truetype:darkening-parameters=500,250,1000,175,1667,125,2333,0"`
>   - `CLEARSTEM_FT_GAMMA "1.0"`
>   - `CLEARSTEM_CAIRO_GAMMA "linear:1.8,0.20"`
>   - `QML_DISABLE_DISTANCEFIELD "1"`
>   - `QT_SCALE_FACTOR_ROUNDING_POLICY "PassThrough"`
>
> **Test B (Opt-in RGB LCD variant — same `hintslight` + light autofitter, `rgba=rgb` + `lcddefault`):**
> - Swap `60-clearstem.conf` to `research/low-dpi-preset/fontconfig/60-clearstem-lowdpi-rgb.conf` + `fc-cache -f`.
>
> **What we'd love to hear back:**
> 1. Does **Test A** (`hintslight` + light autofitter + grayscale) look noticeably crisper than `hintnone` on your 15.6" 1080p @ 125% panel across Noctalia UI (`Adwaita Sans`), editor (`JetBrainsMono`), serif body (`Noto Serif`), and Arabic text (`Noto Sans Arabic`), without feeling overly bold?
> 2. Between **Test A** (grayscale) and **Test B** (RGB LCD), do you prefer RGB LCD in native Qt6/Wayland apps, or do you see color fringing (especially in dark themes or any XWayland/non-fractional-scale apps under Niri 125%)?
> 3. If Test A feels slightly light in dark mode (`Noctalia`), does bumping `darkening-parameters` to `500,325,1000,250,1667,200,2333,0` hit the sweet spot?
