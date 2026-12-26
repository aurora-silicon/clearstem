# Linux Text-Rendering Pipeline Audit: Metric Rounding, Kerning & Subpixel Quantization

This document traces exact coordinate-rounding, kerning, and glyph-cache phase-quantization sites across **HarfBuzz → Pango → Cairo / GTK4**, **Qt 6**, **Skia / Fontations / Chromium**, and **CoreText / CoreGraphics**, grounded in local source inspection and live application probes (April/December 2026 local toolchain: FreeType `2.15.0` / `26.7.20`, HarfBuzz `15.2.0`, Pango `1.58.2`, Cairo `1.18.6`, GTK4 `4.24.1`, Qt `6.12.1`, Chromium `159.0.8154.112`).

---

## 1. Conceptual Separation: Three Orthogonal Mechanisms

Desktop discussions frequently conflate three independent stages of text rendering:

| Mechanism | Pipeline Stage | What It Controls | Requires RGB LCD Subpixel Stripes? |
| :--- | :--- | :--- | :--- |
| **OpenType Kerning (`GPOS` / `kern`)** | Shaping (HarfBuzz / CoreText) | Pairwise & contextual advance/offset adjustments (`AV`, `To`, `Wa`, Arabic/Indic mark positioning) in font design units (`UPEM`). | **No.** Purely geometric. |
| **Fractional Glyph Positioning & Linear Metrics** | Layout & Glyph Cache (Pango / Qt / Blink / CoreText + Cairo / GSK / Skia / CoreGraphics) | Preserving unrounded advances (`x_advance` in 26.6 / `PANGO_SCALE` / float) and rasterizing glyphs shifted to subpixel phases (`0.00, 0.25, 0.50, 0.75 px` or finer). | **No.** Works identically on grayscale AA, OLED, HiDPI, rotated panels, and fractional Wayland scaling. |
| **RGB Subpixel Antialiasing (LCD FIR filter)** | Rasterization & Component-Alpha Blending (`FT_RENDER_MODE_LCD` / ClearType) | Exploits physical R-G-B stripe geometry for 3× horizontal sampling density at the cost of color fringing (`0.134–0.146` mean edge chroma delta). | **Yes.** Only valid on 1× upright RGB/BGR stripe LCDs; breaks on OLED/PenTile, rotated screens, screenshots, and fractional compositor scaling. |

**Key empirical conclusion:** RGB subpixel antialiasing is an optional low-DPI LCD optimization, **not** a prerequisite for accurate kerning, zero paragraph drift, or fractional glyph positioning. Grayscale 4-phase positioning with Clearstem adaptive stem darkening achieves identical `0.005 px` kerning fidelity and `0.01%` paragraph drift while cutting 4-phase contrast shimmer nearly in half (`9.76% → 5.00%`) with `0.000` color fringe.

---

## 2. Stack-by-Stack Rounding & Quantization Trace

### 2.1 FreeType 2.15.0 + HarfBuzz 15.2.0
- **Unrounded design-space truth (`hb_ot_font_set_funcs`):** Computes `x_advance` and `GPOS` kerning in integer `units_per_EM`, scaled analytically by `ppem / upem`.
- **Native TrueType hinting (`FT_LOAD_TARGET_NORMAL`):** Even **without** subsequent integer rounding (`ft_native_unrounded`), TrueType bytecode `SHPIX`/`DELTAP`/phantom-point rounding mutates horizontal glyph advances directly. Across 5,062 kerning pairs, `ft_native_unrounded` exhibits **`0.273 px` median (`0.758 px` p95) step error** — nearly as bad as explicit integer rounding (`0.320 px`)!
- **Light autohinting (`FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT`):** FreeType's light mode hints vertically only and leaves horizontal advances unhinted (`linearHoriAdvance` preserved), yielding **`0.005 px` median kerning error** and **`0.01%` paragraph drift** *provided* the caller does not round advances afterward.
- **Hintless & Clearstem (`FT_LOAD_NO_HINTING` ± native TT stem darkening):** Exact **`0.005 px` median kerning error** (limited only by 1/64 px 26.6 fixed-point representation), **`0.01%` paragraph drift**, and **`0/240` line-count mismatches** across `100%–200%` scaling. Clearstem's outline stem darkening leaves horizontal advances untouched (`0.000 px` delta vs hintless).

### 2.2 Pango 1.58.2 → Cairo 1.18.6 → GTK4 4.24.1

#### Where rounding happens (exact source sites)
1. **Cairo FT Metrics (`cairo-ft-font.c:2077, 2880-2883, 3030-3033`):**
   - When `hint_metrics != CAIRO_HINT_METRICS_OFF`, Cairo rounds glyph advances to integer device pixels via `_cairo_lround(extents->x_advance / snap_x_scale) * snap_x_scale`.
   - When `hint_metrics == CAIRO_HINT_METRICS_OFF`, advances remain unrounded floating-point values.
2. **Pango Glyph Rounding (`pango-context.h:109`):**
   - `pango_context_set_round_glyph_positions(ctx, TRUE)` (legacy GTK3 default, and GTK4 `MANUAL` mode default when `gtk-hint-font-metrics=TRUE`) rounds shaped glyph positions and advances to `PANGO_SCALE` (integer pixel) boundaries.
   - Setting `pango_context_set_round_glyph_positions(ctx, FALSE)` preserves 1/1024 px fractional positions from HarfBuzz.
3. **GTK4 Policy (`gtkwidget.c:6790-6831`, `gtksettings.c:514-515`):**
   - Default `gtk-font-rendering = GTK_FONT_RENDERING_AUTOMATIC` **already configures** `CAIRO_ANTIALIAS_GRAY`, `CAIRO_HINT_METRICS_OFF`, `CAIRO_HINT_STYLE_SLIGHT`, and `pango_context_set_round_glyph_positions(ctx, FALSE)`.
   - However, switching to `GTK_FONT_RENDERING_MANUAL` (often triggered by user configs or legacy themes) defaults `gtk-hint-font-metrics = TRUE`, silently reverting to `CAIRO_HINT_METRICS_ON` + `round_glyph_positions = TRUE`, which reintroduces **`0.3075 px` mean (`0.8232 px` max) pairwise kerning error** and a **`67.5 logical px` width swing** between 100% and 200% scaling!
4. **Cairo 1.18.6 Subpixel Cache (`cairoint.h:400-404`, `cairo-image-compositor.c:1136-1137, 1198-1249`, `cairo-ft-font.c:2462-2469`):**
   - Contrary to pre-1.17 folklore, Cairo 1.18.6 **does** implement 4-phase (`0.25 px`) X/Y subpixel glyph caching when built with modern Pixman (`HAS_PIXMAN_GLYPHS`):
     ```c
     #define PHASE(x)    ((int)(floor (4 * (x + 0.125)) - 4 * floor (x + 0.125)))
     #define POSITION(x) ((int) floor (x + 0.125))
     ```
     and shifts the FreeType outline via `FT_Outline_Translate(&face->glyph->outline, xphase << 4, -(yphase << 4))`.
5. **GTK4 GPU Glyph Atlas (`gskgpunodeprocessor.c:2844-2893`, `gskgpucachedglyph.c:120-260`, `gskgpuuploadop.c:503-505`):**
   - GSK quantizes glyph origins into 4 horizontal phases (`flags_mask = 3` for slight/full hinting, `15` for 4×4 X/Y under `CAIRO_HINT_STYLE_NONE`) and passes `subpixel_x` via `cairo_surface_set_device_offset()` into `pango_cairo_show_glyph_string()`.
6. **DISCOVERED DEFICIENCY #1 — Upstream Cairo 1.18.6 Masked Subpixel Extent-Clipping Bug:**
   - `cairo-image-surface.c:1045` unconditionally sets `CAIRO_ROUND_GLYPH_POS_ON` on every image surface (no public API exists to turn it off!).
   - `_cairo_scaled_font_single_glyph_device_extents()` (`cairo-scaled-font.c:2216-2234`) and `_cairo_scaled_font_glyph_device_extents()` (`cairo-scaled-font.c:2292-2305`) therefore compute the clip/mask bounding rectangle using `_cairo_lround(glyph->x)` — which rounds `x = 8.500` **UP** to `9`, shifting `extents.x` right by `+1 px`.
   - Meanwhile, `cairo-image-compositor.c:1136-1137` composites the glyph at `POSITION(8.500) = floor(8.500 + 0.125) = 8` with `PHASE(8.500) = 2` (`+0.50 px` outline shift), leaving ~50% vertical-stem coverage in column `9`.
   - Whenever `info->use_mask == TRUE` (which triggers on **`CAIRO_OPERATOR_SOURCE`** — used by Clearstem's GTK4 atlas uploader `gskgpucachedglyph.c:121` — AND on any overlapping glyph run under `CAIRO_OPERATOR_OVER`, such as kerned `AV`, italics, or Arabic), `pixman_composite_glyphs()` clips the rendered glyph to `info->extents`, **slicing off pixel column `9`**:
     - Measured on Inter 14px `'H'` at `phase = 0.500–0.5625`: **`-7.383%` ink coverage loss** (`37.235 → 34.486`) and a **non-monotonic `+0.34 px` centroid jump** (`x_com` at `0.500` is `14.1237`, further right than `0.625` at `14.0801`!).
   - **Also note (`opsz` scaling trap):** In Pango, simulating HiDPI scaling by scaling `pango_font_description_set_absolute_size(size * scale)` shifts variable fonts' `opsz` axis (causing Inter Variable 14px to shrink `-3.64%` at 2×!). Proper GTK4 scaling via `pango_cairo_context_set_resolution(72 * scale)` preserves `opsz = 14` and holds paragraph logical width within `0.0027%` across `100%–200%`.

### 2.3 Qt 6.12.1 (`QTextLayout` / `QFontEngineFT`)
- **Subpixel cache (`qfontengine_ft_p.h:128-180`):** `QFontEngineFT::QGlyphSet` caches bitmaps keyed by `(glyph_t, QFixedPoint subPixelPosition)`. `supportsHorizontalSubPixelPositions()` returns `true` only for `HintLight` and `HintNone`.
- **Live Qt 6.12.1 measurements (`InterVariable.ttf`, 14px, `QT_QPA_PLATFORM=offscreen`):**
  - `PreferDefaultHinting`, `PreferVerticalHinting`, `PreferNoHinting`: Pairwise kerning error is **`0.0081 px` mean (`0.0146 px` max)**; paragraph width is **`3991.500 px` (`0.0786%` vs design)** and **100% invariant across all 6 DPR scales (`100%–200%`)** via `QImage::setDevicePixelRatio(scale)`.
  - `PreferFullHinting`: Pairwise kerning error jumps **`88×`** to **`0.7161 px` mean (`1.8945 px` max)** and collapses to `1` phase (`0.9375 px` max centroid error!).
- **DISCOVERED DEFICIENCY #2 — Qt 6 `QFontEngineFT` Floor Quantization Bias:**
  - Even with `PreferNoHinting` (`4` distinct subpixel phases), live rendered pixel centroids exhibit **`0.2171 px` max (`0.1295 px` RMS)** error — nearly **2×** the theoretical `0.125 px` max (`0.076 px` RMS) of nearest-bucket 4-phase quantization!
  - Cause: `QFontEngine::subPixelPositionFor()` truncates/floors coordinates into `[0, 0.25, 0.50, 0.75]` rather than rounding to the nearest `0.25` bucket (and under `PreferFullHinting` floors to integer, giving `0.9375 px` max error instead of `0.500 px`).

### 2.4 Chromium 159.0.8154.112 / Skia / Fontations
- **Source trace (pinned to `research/fontations/pipeline-architecture.md`):**
  - Blink's HarfBuzz shaper computes unrounded fractional advances and `GPOS` kerning.
  - Skia's `SkPackedGlyphID` reserves 2 bits each for X/Y subpixel position (`4`-phase, `0.25 px` nearest-bucket quantization).
  - On Linux, `FontRenderParams::ShouldUseSubpixelPositioning()` returns `true` only when `device_scale_factor > 1.0f`, gating `SkFont::setLinearMetrics(true)` on `> 1×`, while `ApplyToSkFont()` still enables `setSubpixel(true)` unless Fontconfig mandates `hintfull` at `1×`.
- **Live Chromium 159 measurements (`InterVariable.ttf` via `@font-face`, `--headless=new`):**
  - Pairwise kerning mean error: **`0.0034–0.0062 px`** across all scales (`100%–200%`).
  - Paragraph logical width: **`3994.64–3994.66 px` (`0.00%` drift; `0.06%` at `133.33%` from `4/3` float representation)** and identical **`10` wrapped lines** at every single scale (`100%, 125%, 133%, 150%, 175%, 200%`).
  - Live screenshot rasterized centroid error: **`0.125–0.167 devpx` max (`0.068–0.092 devpx` RMS)** across all 6 scales — confirming nearest-bucket 4-phase Skia subpixel positioning is active even at `100%`.
- **DISCOVERED DEFICIENCY #3 — Chromium Linux 1× UI Linear-Metrics Gate:**
  - While webfont (`@font-face`) text stays linear at `1×`, system UI fonts under `hintfull` at `1.0×` still disable `setSubpixel(true)` and `setLinearMetrics(true)` until `device_scale_factor > 1.0f`, creating a layout/rendering discontinuity between `100%` and `125%` monitors on Linux if Fontconfig does not enforce `hintslight`/`hintnone`.

### 2.5 macOS CoreText / CoreGraphics
- CoreText (`CTTypesetter` / `CTLine`) always computes unrounded floating-point advances and OpenType `GPOS`/`kern` in design space, independent of backing scale (`1×` vs `2×` Retina).
- CoreGraphics separates positioning (`CGContextSetShouldSubpixelPositionFonts`) from glyph-cache quantization (`CGContextSetShouldSubpixelQuantizeFonts`) and optical dilation (`CGContextSetShouldSmoothFonts` + `AppleFontSmoothing`).
- Run [`src/macos_positioning_bench.m`](src/macos_positioning_bench.m) on macOS with the exact SHA-256 `InterVariable.ttf` binary (`4989b125...`) to measure CoreText advances and Apple's exact subpixel bucket count alongside Linux results.

---

## 3. Existing Configuration APIs vs. Genuine Remaining Deficiencies

Following Clearstem's discipline of **only proposing patches where a measurable deficiency remains after existing configuration APIs**:

| Stack | Issue | Preventable via Existing Config/API? | Recommended Existing Setting | Genuine Remaining Deficiency (Patch Candidate?) |
| :--- | :--- | :--- | :--- | :--- |
| **Fontconfig / FreeType** | Native bytecode kerning distortion (`0.273 px` med) & wrap reflows (`13.8%` Δlines) | **Yes** | `<edit name="hintstyle"><const>hintnone</const></edit>` (or `hintslight`) | None for positioning; stem darkening requires Clearstem (`truetype:no-stem-darkening=0`). |
| **Pango / GTK4** | `MANUAL` mode integer rounding (`0.308 px` kerning err, `67.5 px` scale drift) | **Yes** | Keep `gtk-font-rendering=automatic` (or explicitly set `gtk-hint-font-metrics=false` + `CAIRO_HINT_METRICS_OFF` + `pango_context_set_round_glyph_positions(ctx, FALSE)`) | None for layout advances. |
| **Cairo 1.18.6** | **Masked subpixel extent clipping at `phase 0.50–0.75` (`-7.38%` ink loss, `+0.34 px` centroid jump)** | **NO** (`CAIRO_ROUND_GLYPH_POS_ON` is hardcoded in `cairo-image-surface.c:1045`, no public API) | Workaround in GTK4 Clearstem: keep `CAIRO_OPERATOR_OVER` on freshly cleared atlas tile and bypass Clearstem LUT via surface tag rather than `CAIRO_OPERATOR_SOURCE` | **YES — Upstream Cairo patch candidate:** align `_cairo_scaled_font_glyph_device_extents()` with `POSITION(x)` / `PHASE(x)` (or expand `extents` by `[floor(x), ceil(x)+1]` when `HAS_PIXMAN_GLYPHS` subpixel phases are active). |
| **Qt 6.12.1** | `PreferFullHinting` snapping (`0.716 px` kerning err, `0.938 px` centroid err) | **Yes** | Use default `PreferDefaultHinting` with Fontconfig `hintnone`/`hintslight`, or `QFont::PreferNoHinting` | **Minor upstream Qt candidate:** change `QFontEngine::subPixelPositionFor()` from floor truncation (`0.217 px` max error) to nearest-bucket rounding (`~0.125 px` max error). |
| **Chromium 159** | 1× Linux UI font `hintfull` snapping | **Mostly Yes** | Fontconfig `hintnone` / `hintslight` enables `setSubpixel(true)` even at 1× | **Minor upstream Chromium candidate:** remove the `device_scale_factor > 1.0f` gate on `setLinearMetrics(true)` when hinting is `NONE`/`SLIGHT` so 100% and 125% UI layout match identically. |
