# RFC: Optional Adaptive Stem Darkening for the FreeType `truetype` Driver

> **Target venue:** `freetype-devel` mailing list / `gitlab.freedesktop.org/freetype/freetype`  
> **Reference patch:** [`../../patches/upstream/freetype-truetype-stem-darkening-rfc.patch`](../../patches/upstream/freetype-truetype-stem-darkening-rfc.patch)  
> **Status:** Draft RFC ready for human review before posting; **not yet submitted upstream.**

---

## 1. Motivation

FreeType already supports optional, size-dependent stem darkening in its `cff`, `type1`, `t1cid`, and `autofitter` drivers via the standard driver-property interface (`no-stem-darkening` and `darkening-parameters`) and per-face `FT_Face_Properties` (`FT_PARAM_TAG_STEM_DARKENING`). However, the **`truetype` driver (`src/truetype/`) currently has no stem-darkening support**.

When applications render TrueType outlines without grid-fitting (`FT_LOAD_NO_HINTING`) — the increasingly common configuration on HiDPI/fractional-scaled displays and linear-light text pipelines — three asymmetric behaviors arise:

1. **Format inconsistency (CFF vs. TrueType):** An OpenType/CFF font (`OTF`) gets optional stem darkening through `cff:no-stem-darkening=0` (and is automatically recognized by toolkits such as Qt 6's `QFontEngineFT::expectsGammaCorrectedBlending()`), while the exact same typeface distributed as TrueType (`TTF`) or variable TTF receives none unless forced through the `autofitter`.
2. **Hinting discontinuities vs. unhinted contrast instability:** Across a 69-face, 13-script corpus (`FreeType 2.15.0` + `HarfBuzz 15.2.0`), native TrueType bytecode hinting exhibits `≥10%` normalized ink-density cliffs on `37/69` faces (`59/69` on individual glyphs; e.g. `+36.6%` on IBM Plex Sans `'e'` at `22 → 23 ppem`) and `0.273–0.320 px` median pairwise kerning distortion. Switching to `FT_LOAD_NO_HINTING` eliminates cliffs (`0/69`) and kerning distortion (`0.005 px`), but thin stems straddling fractional pixel boundaries experience `7.04%–8.71%` phase-dependent contrast variation (and `-23.9%` to `-28.8%` perceptual washout on Black-on-White linear-light compositing).
3. **Forcing the autofitter is not a substitute:** Routing TrueType fonts through `FT_LOAD_FORCE_AUTOHINT` enables `autofitter:no-stem-darkening=0`, but reintroduces vertical grid-fitting cliffs (`51/69` faces) and defeats pure unhinted fractional positioning.

Adding optional, **off-by-default** stem darkening directly to the `truetype` driver using FreeType's existing properties API closes the CFF/TrueType parity gap cleanly without introducing any new public ABI.

---

## 2. Proposed API (Zero New Public Symbols)

Reuse FreeType's exact existing `cff` / `autofitter` property and parameter conventions:

### 2.1 Driver Properties (`FT_Property_Set` / `FT_Property_Get` / `FREETYPE_PROPERTIES`)
- Module name: `"truetype"`
- `no-stem-darkening` (`FT_Bool`, **default `TRUE` = OFF**):
  - `FT_Property_Set(library, "truetype", "no-stem-darkening", &no_darkening)`
  - `FREETYPE_PROPERTIES="truetype:no-stem-darkening=0"` (when `FT_CONFIG_OPTION_ENVIRONMENT_PROPERTIES` is enabled)
- `darkening-parameters` (`FT_Int[8]`, default `CFF_CONFIG_OPTION_DARKENING_PARAMETER_{X1..Y4}`):
  - Same validation rules as `cff`/`autofitter` (`0 <= x1 <= x2 <= x3 <= x4`, `0 <= y_i <= 500`).

### 2.2 Per-Face Override (`FT_Face_Properties` / `FT_Open_Face`)
- Existing `FT_PARAM_TAG_STEM_DARKENING` takes a public `FT_Bool` where **`TRUE` enables darkening and `FALSE` disables darkening**. FreeType's `FT_Face_Properties()` (`src/base/ftobjs.c`) stores the inverse semantics internally in `face->internal->no_stem_darkening` (`0` = enable, `1` = disable, `-1` = unset).
- **Precedence:** per-face `FT_Face_Properties` > driver `FT_Property_Set` / `FREETYPE_PROPERTIES` > default OFF (`driver->no_stem_darkening = TRUE`).
- **Why per-face opt-out is mandatory:** Pixel-aligned fonts (e.g., *Unbroken* designed on a 6×10 pixel grid) suffer objective regressions under unguarded stem darkening (`1.00 → 1.28 px` stem width, `856` adjacent-pixel bleed sites across 75 ASCII glyphs at 10 ppem). Passing `FT_PARAM_TAG_STEM_DARKENING` with `FALSE` (storing `face->internal->no_stem_darkening = 1`) restores **`49/49` bit-exact glyphs (`0` diff pixels)** without disabling darkening globally.

---

## 3. Algorithm & Implementation Details

Reference prototype: [`patches/upstream/freetype-truetype-stem-darkening-rfc.patch`](../../patches/upstream/freetype-truetype-stem-darkening-rfc.patch) (`+360` lines across `src/truetype/ttobjs.h`, `ttobjs.c`, `ttdriver.c`, `ttgload.c`).

1. **Placement in `TT_Load_Glyph()` (`src/truetype/ttgload.c`):**
   - Invoked immediately **before** `compute_glyph_metrics(&loader, glyph_index)`.
   - Consequence: `glyph->metrics` (`width`, `height`, `horiBearingX`, `horiBearingY`) automatically reflect the darkened outline (preventing downstream bbox clipping in Cairo/Skia/Qt), while `horiAdvance` and `linearHoriAdvance` remain untouched (`0.000 px` advance delta vs. hintless).
2. **Safety Guards (initial RFC restricted to unhinted, non-tricky outlines; skip darkening when any hold):**
   - `!(load_flags & FT_LOAD_NO_HINTING)` *(initial scope restricted to unhinted outlines; hinted-outline support left for separate discussion)*
   - `FT_IS_TRICKY(&face->root)` *(tricky fonts rely on TrueType bytecode for glyph assembly)*
   - `no_darken == TRUE` (default)
   - `glyph->format != FT_GLYPH_FORMAT_OUTLINE` or `outline.n_points <= 0`
   - `load_flags & (FT_LOAD_NO_SCALE | FT_LOAD_MONOCHROME | FT_LOAD_COLOR)`
   - `FT_LOAD_TARGET_MODE(load_flags) == FT_RENDER_MODE_MONO`
   - `FT_HAS_COLOR(&face->root)`
   - `FT_Outline_Check(&glyph->outline) != FT_Err_Ok`
   - `FT_Outline_Get_Orientation(&glyph->outline) == FT_ORIENTATION_NONE`
3. **Adaptive Darkening Computation:**
   - Estimates nominal stem width (`stem_per_1000` in 1/1000 em) from the variable `wght` axis (if present via `face->blend`) or `OS/2.usWeightClass` (`Thin 100 → 48`, `Regular 400 → 75`, `Bold 700 → 101`, `Black 900 → 118`), falling back to `75/1000` em (matching `cff`/`autofit`).
   - Evaluates the standard 4-knot piecewise-linear `driver->darken_params[8]` curve against `scaled_stem = stem_per_1000 * ppem` (zero below `4 ppem`, clamped to `64` in 26.6 = `1.0 px`).
   - Attenuates dense multi-contour outlines (`n_contours > 6`: `y_mpx = (y_mpx * 6) / n_contours`) to keep complex CJK and Indic interior counters open at small UI sizes.
   - Applies anisotropic dilation via FreeType's existing `FT_Outline_EmboldenXY(&glyph->outline, sx, sy)` with `sy = (sy * 2 + 1) / 3` (less vertical thickening than horizontal, avoiding baseline/x-height bloat).

---

## 4. Empirical Evidence

### 4.1 69-Face, 13-Script Corpus (`FreeType 2.15.0` + `HarfBuzz 15.2.0`)
Full datasets in [`research/font-corpus/README.md`](../font-corpus/README.md) and [`research/glyph-positioning/README.md`](../glyph-positioning/README.md):

| FreeType Mode (`n = 69`) | Avg `≥10%` Cliffs (`8–32 ppem`) | Multi-Hole Counters @ `12 ppem` | Pairwise Kerning Median (`n = 5,062`) | Exact Bearing/CBox Clips | Subpixel Contrast Swing (`14 ppem`) | Median Uncached Speed (`14 ppem`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `native` (`FT_LOAD_DEFAULT`) | `37 / 69` | `95.4%` | `0.273–0.320 px` | `0` | `7.63%` | `5.91 µs/gl` |
| `autohint` (`TARGET_LIGHT`, darkening OFF) | `51 / 69` | `95.3%` | `0.005 px` *(unrounded)* | `0` | `6.97%` | `2.06 µs/gl` |
| `hintless` (`FT_LOAD_NO_HINTING`) | `0 / 69` | `100.0%` | `0.005 px` *(unrounded)* | `0` | `7.04%` | `1.08 µs/gl` |
| **`truetype` stem darkening (`hintless`)** | **`0 / 69`** | **`97.8%`** | **`0.005 px`** *(unrounded)* | **`0`** | **`3.42%`** | **`1.84 µs/gl`** |

- **Zero exact bearing/CBox clips** across `17,000+` rasterized glyphs when `tt_apply_stem_darkening()` runs before `compute_glyph_metrics()`.
- **4.5× faster** than native TrueType bytecode hinting on hinted TrueType faces (`8.06 → 1.80 µs/gl` median).
- **25-face held-out validation** (via the parallel safe-Rust implementation of the same algorithm + counter safeguard): `-29.2%` subpixel contrast variation (`6.39% → 4.53%`), `100.0% / 98.9% / 99.5%` multi-hole counter preservation at `10/12/14 ppem`, `0` cliffs, `0` CBox clips.
- **Toolkit compatibility (`Qt 6.12.1`):** Exposing `truetype:no-stem-darkening` lets `QFontEngineFT::init()` query the existing driver property (just as it already queries `"cff"`) to enable Qt's existing `γ = 1.7` `QColorTrcLut` for darkened TrueType faces, reducing Black-on-White / White-on-Black luminance asymmetry from `1.63×–1.71×` to `1.19×–1.21×` (matching CFF `1.19×–1.22×`; see [`research/qt6-gamma/README.md`](../qt6-gamma/README.md)).

### 4.2 Attribution & Limitations
- Kerning accuracy (`0.005 px`), zero scaling reflows, and speed primarily come from unhinted linear metrics (`FT_LOAD_NO_HINTING`), not from darkening itself. Stem darkening's distinct role is optical weight restoration under linear-light compositing and reducing fractional-phase contrast variation (`7.04% → 3.42%`).
- On heavy weights (`≥ 700`) and dense HarfBuzz-shaped scripts (Arabic Bold, Noto Sans Black), simple contour-count attenuation (`n_contours > 6`) matches native hinting (`93.1%` vs `93.3%` at `12 ppem`), whereas an optional local counter-proximity clamp tested in the Rust prototype lifted 10–14 ppem counter preservation to `99.8–100.0%`.
- Real macOS CoreGraphics hardware comparison (`research/macos-parity/`) is pending execution on macOS hardware to validate whether Apple's optical dilation curve differs meaningfully from FreeType's `CFF_CONFIG_OPTION_DARKENING_PARAMETER_*` defaults.

---

## 5. Open Design Questions for FreeType Maintainers

1. **Future hinted-outline scope:** This initial RFC restricts `truetype` stem darkening to unhinted, non-tricky outlines (`FT_LOAD_NO_HINTING` and `!FT_IS_TRICKY`). Should hinted TrueType outlines ever be supported in a follow-up (matching `cff`, which darkens even when CFF hinting is active), or should `truetype` stem darkening remain strictly unhinted?
2. **Default `darkening-parameters`:** Is reusing `CFF_CONFIG_OPTION_DARKENING_PARAMETER_{X1..Y4}` as the `truetype` default acceptable, or should `truetype` define its own `TT_CONFIG_OPTION_DARKENING_PARAMETER_*` macros?
3. **Counter preservation at small sizes / heavy weights:** Is lightweight `n_contours > 6` attenuation the right complexity budget for `src/truetype/ttgload.c`, or would maintainers prefer a local contour-distance safeguard (at ~`0.2–0.4 µs/glyph` extra cost)?
4. **Anisotropy (`sy = 2/3 * sx`):** FreeType's `cff` engine darkens `x` and `y` differently via `darken_x` / `darken_y` heuristics, while `autofitter` uses `FT_Outline_EmboldenXY`. Is a fixed `2/3` vertical ratio appropriate for TrueType, or should `sy` be independently configurable?
