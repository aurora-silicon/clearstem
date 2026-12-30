# Qt 6.12.1 Gamma-Corrected Text Compositing & Clearstem Compatibility

Empirical and source-level investigation of Qt 6.12.1's existing gamma-corrected text compositing pipeline (`qtbase` + `qtdeclarative`) and how it interacts with Clearstem's native TrueType stem darkening (`truetype:no-stem-darkening=0`).

See [`qt6-pipeline-trace.md`](qt6-pipeline-trace.md) for the complete line-by-line upstream source trace across `qtbase` and `qtdeclarative`.

![Qt 6.12.1 Gamma-Corrected Text Compositing Comparison](results/qt6_gamma_comparison.png)

---

## Key Findings

### 1. Qt 6.12.1 ALREADY has symmetric gamma-corrected text blending (`γ = 1.7`) — but denies it to TrueType

- On Linux, **`QWaylandIntegration`, `QXcbIntegration`, and `QOffscreenIntegration` all return `FontSmoothingGamma = 1.7`** (no Wayland vs. X11 discrepancy; see `results/qt6_platform_gamma.csv`).
- In `QRasterPaintEngine` (Qt Widgets / `QPainter`), when `fontEngine->expectsGammaCorrectedBlending()` returns `true`, Qt composites both **A8 grayscale** (`qt_alphamapblit_argb32` → `grayBlendPixel`) and **A32 RGB LCD** (`qt_alphargbblit_argb32` → `rgbBlendPixel`) glyph masks through `QColorTrcLut::fromGamma(1.7f)` (`colorProfileForA8Text()` / `colorProfileForA32Text()`).
- **The gap**: `QFontEngineFT::init()` (`src/gui/text/freetype/qfontengine_ft.cpp:1080-1091`) **only** inspects `"CFF"` fonts (`FT_Property_Get(..., "cff", "no-stem-darkening", ...)`), leaving `stemDarkeningDriver = false` for every `"TrueType"` font and every `"autofitter"` light-hinted font.
- Meanwhile, `qt_getFreetypeData()` (`qfontengine_ft.cpp:156`) unconditionally forces `cff:no-stem-darkening = 0` after `FT_Init_FreeType()`, overriding even `FREETYPE_PROPERTIES="cff:no-stem-darkening=1"`.
- **Empirical consequence under Clearstem (`truetype:no-stem-darkening=0`)**:
  - **CFF/OTF fonts** (`SourceSerif4-Regular.otf`, `GeistMonoNerdFont-Regular.otf`) receive **stem darkening + γ = 1.7 linear-light blending**, yielding well-balanced BoW/WoB physical luminance weight ratios of **`1.19×–1.22×`** at 15 px (`1.13×–1.25×` across 13–24 px).
  - **TrueType fonts** (`InterVariable.ttf`, `IBMPlexSans-Regular-1.3.6.ttf`) receive **Clearstem stem darkening + naive sRGB blending (`γ = 1.0`)**, bloating Black-on-White physical ink by **`+17%` (`+20%–23%` in sRGB)** while leaving White-on-Black under-lit (**`1.63×–1.71×`** BoW/WoB physical asymmetry at 15 px; **`1.69×–1.79×`** in A32 RGB LCD mode).
  - Enabling Qt6's **existing** `γ = 1.7` LUT for Clearstem TrueType brings BoW/WoB physical ratio down to **`1.19×–1.21×`** at 15 px (matching CFF identically!), brings BoW back to `+1.4%–2.3%` of stock physical weight, and boosts WoB physical luminance by **`+50%–64%`** (`+41%` on Catppuccin dark UI `#CDD6F4` on `#1E1E2E`).

### 2. TrueType Hinting Style × FreeType Driver Routing Matters

Measured on `InterVariable.ttf` (no TrueType bytecode tables) vs. `IBMPlexSans-Regular-1.3.6.ttf` (has `fpgm`/`prep`/`cvt `/`gasp` bytecode tables) at 15 px A8:

| Font | Hinting Mode | FreeType Load Flag | Active FT Driver | Stock Raw Cov | Clearstem (`tt:nsd=0, af:nsd=1`) | Clearstem+AF (`tt:nsd=0, af:nsd=0`) |
|---|---|---|---|---:|---:|---:|
| `InterVariable.ttf` | `HintNone` | `FT_LOAD_NO_HINTING` | `truetype` | 1131.7 | **1361.0 (+20.3%)** | **1361.0 (+20.3%)** |
| `InterVariable.ttf` | `HintLight` | `FT_LOAD_TARGET_LIGHT` | `autofitter` (light) | 1099.1 | 1099.1 (+0.0%) | **1201.0 (+9.3%)** |
| `InterVariable.ttf` | `HintFull` | `FT_LOAD_TARGET_NORMAL` | `autofitter` (normal, no bytecode) | 1086.1 | 1086.1 (+0.0%) | 1086.1 (+0.0%) |
| `IBMPlexSans.ttf` | `HintNone` | `FT_LOAD_NO_HINTING` | `truetype` | 966.3 | **1185.5 (+22.7%)** | **1185.5 (+22.7%)** |
| `IBMPlexSans.ttf` | `HintLight` | `FT_LOAD_TARGET_LIGHT` | `autofitter` (light) | 978.4 | 978.4 (+0.0%) | **1192.1 (+21.8%)** |
| `IBMPlexSans.ttf` | `HintFull` | `FT_LOAD_TARGET_NORMAL` | `truetype` (has bytecode) | 944.3 | **1162.5 (+23.1%)** | **1162.5 (+23.1%)** |

A correct Qt6 `expectsGammaCorrectedBlending()` implementation **must** match this FreeType dispatch (`HintNone` → `truetype`; `HintLight` → `autofitter`; `HintMedium`/`HintFull` → `truetype` only when `!forceAutoHint && (face->face_flags & FT_FACE_FLAG_HINTER)`) to avoid washing out un-darkened text.

### 3. Qt Quick (`QQuickText`) Has Two Separate Architectural Gaps

Measured via offscreen OpenGL `QRhi` + `QQuickRenderControl` at 15 px (`results/qt6_quick_gamma.csv`, with `QML_DISABLE_DISTANCEFIELD` unset):

| Font | Format | Render Type | Stock sRGB Ink | Clearstem sRGB Ink | Δ vs Stock | Clearstem BoW/WoB Phys Ratio | Max Pixel Diff |
|---|---|---|---:|---:|---:|---:|---:|
| `InterVariable.ttf` | TrueType | `Text.QtRendering` (SDF) | 1169.5 | 1169.5 | **0.0%** | `2.02×` | 1 *(GL rounding)* |
| `InterVariable.ttf` | TrueType | `Text.NativeRendering` | 1131.8 | 1361.7 | **+20.3%** | `1.63×` | 120 |
| `IBMPlexSans.ttf` | TrueType | `Text.QtRendering` (SDF) | 1001.7 | 1001.7 | **0.0%** | `2.18×` | 1 |
| `IBMPlexSans.ttf` | TrueType | `Text.NativeRendering` | 966.3 | 1185.5 | **+22.7%** | `1.71×` | 101 |
| `SourceSerif4.otf` | CFF | `Text.QtRendering` (SDF) | 970.3 | 970.2 | **0.0%** | `2.26×` | 1 |
| `SourceSerif4.otf` | CFF | `Text.NativeRendering` | 1172.5 | 1172.5 | **0.0%*** | `1.74×` | 0 |
| `GeistMono.otf` | CFF | `Text.QtRendering` (SDF) | 1171.6 | 1171.6 | **0.0%** | `1.91×` | 1 |
| `GeistMono.otf` | CFF | `Text.NativeRendering` | 1385.7 | 1385.7 | **0.0%*** | `1.64×` | 0 |

*\*CFF stock == clearstem in Qt6 because `qt_getFreetypeData()` forces `cff:no-stem-darkening=0` at init.*

1. **`Text.QtRendering` (SDF, Qt Quick default)** extracts unscaled outlines at `ppem = units_per_EM` (`1000–2048 px`, where both CFF and Clearstem TrueType darkening evaluate to 0) and rasterizes on CPU via `QDistanceField`, **completely bypassing Clearstem** (and also emitting RGB subpixel SDF fringes by default even when fontconfig sets `rgba=none`). Setting `QML_DISABLE_DISTANCEFIELD=1` (as Omarchy does) redirects all `Text.QtRendering` nodes to `NativeRendering` so Clearstem takes effect.
2. **`Text.NativeRendering` (`QSGTextMaskMaterial` / `8bittextmask.frag`)** receives Clearstem's darkened glyph masks, but **never queries `expectsGammaCorrectedBlending()` or `FontSmoothingGamma`** — even for CFF fonts (`SourceSerif4` BoW/WoB ratio is `1.74×` in Qt Quick vs. `1.22×` in Qt Widgets!). Because Qt Quick composites onto a non-sRGB `UNORM` target with fixed-function hardware alpha blending (destination pixels are inaccessible in the fragment shader), proper linear-light blending in Qt Quick requires an upstream `QRhi` sRGB render-target pipeline or polarity-dependent coverage adjustment, not a one-line flag wire-up.

---

## Detailed Measurements — Qt Widgets (`QPainter` A8 & A32, 15 px, `HintNone`)

| Font | Format | Mask | FreeType Mode | `expectsGamma` | Raw Cov | BoW sRGB | WoB sRGB | BoW Phys | WoB Phys | BoW/WoB Phys | Patched γ=1.7 Ratio |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `InterVariable` | TrueType | A8 | Stock | `0` | 1131.7 | 1131.8 | 1131.8 | 1444.0 | 825.1 | `1.75×` | `1.22×` |
| `InterVariable` | TrueType | A8 | Clearstem | **`0`** | 1361.0 | 1361.7 | 1361.7 | 1691.1 | 1038.2 | **`1.63×`** | **`1.19×`** |
| `IBMPlexSans` | TrueType | A8 | Stock | `0` | 966.3 | 966.3 | 966.3 | 1279.6 | 653.8 | `1.96×` | `1.26×` |
| `IBMPlexSans` | TrueType | A8 | Clearstem | **`0`** | 1185.5 | 1185.5 | 1185.5 | 1497.7 | 874.1 | **`1.71×`** | **`1.21×`** |
| `SourceSerif4` | CFF | A8 | Clearstem | **`1`** | 1172.6 | 949.3 | 1402.2 | 1286.6 | 1057.9 | **`1.22×`** | *(native)* |
| `GeistMono` | CFF | A8 | Clearstem | **`1`** | 1385.7 | 1144.3 | 1626.9 | 1507.7 | 1263.5 | **`1.19×`** | *(native)* |
| `InterVariable` | TrueType | A32 | Clearstem | **`0`** | 1355.6 | 1355.4 | 1355.5 | 1707.4 | 1007.9 | **`1.69×`** | — |
| `IBMPlexSans` | TrueType | A32 | Clearstem | **`0`** | 1186.5 | 1186.7 | 1186.5 | 1522.3 | 851.7 | **`1.79×`** | — |
| `SourceSerif4` | CFF | A32 | Clearstem | **`1`** | 1174.4 | 925.9 | 1401.9 | 1296.5 | 1051.4 | **`1.23×`** | *(native)* |
| `GeistMono` | CFF | A32 | Clearstem | **`1`** | 1392.2 | 1129.4 | 1626.3 | 1521.2 | 1262.4 | **`1.21×`** | *(native)* |

Multi-size (`13, 15, 18, 24 px`) and color-pair (`BoW`, `WoB`, `DarkUI`, `BlueOnWhite`) data are in `results/qt6_widgets_gamma.csv` and `results/qt6_quick_gamma.csv`.

---

## Minimal Upstream-Style Patch (`qtbase` v6.12.1)

Because `qtbase` already implements the complete `QColorTrcLut` gamma-1.7 blending path for both A8 and A32 raster text and only lacks driver detection for TrueType and autofitter stem darkening, a **43-line unified diff** cleanly resolves the Qt Widgets / `QPainter` gap without adding any redundant gamma tables or touching `FontSmoothingGamma`:

- **Patch**: [`patches/0001-QFontEngineFT-detect-TrueType-and-autofitter-stem-darkening.patch`](patches/0001-QFontEngineFT-detect-TrueType-and-autofitter-stem-darkening.patch)
- **Files touched**: `src/gui/text/freetype/qfontengine_ft_p.h`, `src/gui/text/freetype/qfontengine_ft.cpp`
- **Behavior**:
  - Zero behavior change on stock upstream FreeType (`FT_Property_Get("truetype", "no-stem-darkening")` returns `FT_Err_Missing_Property` → `false`).
  - Under Clearstem (`truetype:no-stem-darkening=0`), `expectsGammaCorrectedBlending()` returns `true` whenever FreeType actually dispatches through `"truetype"` (`HintNone`, or `HintMedium`/`HintFull` with native bytecode and `!forceAutoHint`), and checks `"autofitter"` under `HintLight`.
  - **Per-face exclusion caveat:** FreeType currently exposes no public API to query whether a face has per-face `FT_PARAM_TAG_STEM_DARKENING=0` set. Before upstreaming, Qt should also ensure `expectsGammaCorrectedBlending()` honors per-face/per-font exclusions (e.g., via the proposed Fontconfig `opticalcompensation=preserve`/`none` policy in [`research/pixel-aligned-fonts/`](../pixel-aligned-fonts/README.md)) so excluded faces do not receive gamma coverage adjustment without stem darkening.
  - Preserves `forceAutoHint` across `QFontEngineFT::initFromFontEngine()`.
  - Verified with `git apply --check` and `patch --dry-run -p1` against clean `qtbase` `v6.12.1`.

---

## Reproducing

```bash
cd research/qt6-gamma
./run_probes.sh
python3 src/analyze_and_plot.py
```

Outputs:
- `results/qt6_platform_gamma.csv` — `FontSmoothingGamma` & FreeType property query across `offscreen`, `wayland`, and `xcb` (`Xvfb`).
- `results/qt6_widgets_gamma.csv` — 960 Qt Widgets / `QPainter` measurements (A8 + A32, 4 fonts, 4 sizes, 3 hint styles, 4 color pairs, stock vs. Clearstem vs. Clearstem+AF, plus exact `γ=1.7` simulation and PNG pixel diffs).
- `results/qt6_quick_gamma.csv` — 192 Qt Quick offscreen `QRhi` measurements (`QtRendering` SDF vs. `NativeRendering`, 4 fonts, 4 sizes, 3 color pairs, stock vs. Clearstem, plus PNG pixel diffs).
- `results/qt6_gamma_comparison.png` — 4-panel visual summary chart.
