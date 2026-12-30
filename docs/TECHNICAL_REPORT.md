# Clearstem: Adaptive Optical Compensation and Resolution-Independent Typography Across Modern Text Rendering Engines

**Consolidated Technical Report**  
**Scope:** Eight empirical and source-level investigations across FreeType, HarfBuzz, Pango, Cairo, GTK4, Qt 6, Skia, Fontations (`skrifa`), Fontconfig, and a companion macOS CoreText/CoreGraphics characterization suite.  
**Status:** Research and feature scope frozen (`research/positioning-and-validation`). Ready for external technical review, macOS hardware validation, and independent upstream submissions.

---

## Abstract

Clearstem began as an attempt to replicate macOS-style optical stem weight and smooth typography on Linux desktops. Source audits and single-host Linux `x86_64` measurements across **94 font faces and variable instances** (`69` development faces across 13 writing systems + `25` strictly disjoint held-out faces) and live **GTK4 `4.24.1`, Qt `6.12.1`, and Chromium `159`** probes revealed a more specific picture across the tested stacks:

1. **Across the tested modern Linux layout stacks, fractional positioning and kerning are already accurate when configured for unrounded linear metrics.** On the 69-face corpus (`5,062` kerning pairs), premature integer metric rounding and native TrueType bytecode hinting — not missing RGB subpixel antialiasing — accounted for most observed kerning errors (`0.320 px` median vs. `0.005 px` unrounded, **64×**) and scaling-induced line reflows (`33/240` vs. `0/240` across `100%–200%`).
2. **Concrete, independently fixable defects remain in specific rendering components**, led by **two previously unfixed FreeType bounding-box clipping bugs on upstream Cairo `master`** (`3,863` failing test cases → `0`), **missing stem darkening in Fontations (`skrifa 0.50.0`) and FreeType's `truetype` driver**, an **A8 `SkMaskGamma` inconsistency in Skia's Linux Fontations backend**, **CFF-only gamma detection in Qt 6's `QFontEngineFT`**, and **zero end-to-end propagation of per-font opt-out policies** across the five audited desktop stacks for pixel-aligned fonts.
3. **Adaptive optical stem compensation plays a distinct, complementary role** when paired with hintless fractional positioning and linear-light compositing: restoring Black-on-White optical weight under gamma-aware blending (`±1.1%` across 7 isolated test fonts) while reducing quarter-pixel coverage contrast variation by **`-48.8%`** on the 69-face FreeType corpus (`9.76% → 5.00%`) and **`-29.2%`** on 25 strictly unseen fonts in safe Rust (`6.39% → 4.53%`), with **`0.000` chromatic fringing**.

To avoid conflating verified bugs, experimental prototypes, aesthetic preferences, and open questions, this report separates all findings explicitly into four categories: **Established Findings (§2)**, **Experimental Results (§3)**, **Subjective Preferences & Trade-Offs (§4)**, and **Unresolved Questions & Review Agenda (§5)**.

---

## 1. Conceptual Framework: Separating Five Orthogonal Stages

Typography discussions frequently conflate distinct pipeline stages into a single "hinting vs. smoothing" debate. Every measurement in this project treats the following five mechanisms independently:

| Stage | Pipeline Owner | Function | Requires RGB LCD Stripes? |
| :--- | :--- | :--- | :---: |
| **1. Shaping & OpenType Kerning (`GPOS`/`kern`)** | HarfBuzz / CoreText | Computes contextual glyph IDs, mark attachments, and design-space (`UPEM`) pairwise/contextual adjustments. | No |
| **2. Fractional Positioning & Linear Metrics** | Pango, Qt `QTextLayout`, Blink, CoreText + glyph caches | Preserves unrounded advances across DPI scales and quantizes glyph origins onto subpixel phases (e.g. `4`-phase `0.25 px` grid). | No |
| **3. Optical Outline Compensation (Stem Darkening)** | FreeType (`cff`/`autofitter`/`truetype`), Fontations (`skrifa`), CoreGraphics | Applies small, size- and weight-adaptive outward outline dilation to counteract linear-light thinning and subpixel phase contrast shimmer. | No |
| **4. Linear-Light / Perceptual Coverage Blending** | Cairo, GTK4 GSK, Qt `QColorTrcLut`, Skia `SkMaskGamma`, CoreGraphics | Accounts for display electro-optical transfer function (`sRGB ~2.2` / `γ = 1.7–1.8`) when blending coverage masks over foreground/background colors. | No |
| **5. RGB Subpixel Antialiasing (LCD FIR / Harmony)** | FreeType `FT_RENDER_MODE_LCD`, DirectWrite ClearType | Trades color fringing (`0.134–0.146` edge chroma delta) for 3× horizontal sampling on upright 1× RGB-stripe LCDs. | **Yes** |

**Framing of Apple CoreText / CoreGraphics:** Throughout this work, macOS is treated as a **reference implementation, not an automatic gold standard**. Where Apple's pipeline exhibits clear advantages (automatic physical-`ppem` optical compensation, resolution-independent CoreText layout), those mechanics are worth characterizing precisely; where Linux can do better (e.g., per-font opt-out preserving pixel-aligned fonts without disabling smoothing system-wide, or avoiding OLED/PenTile fringing), outperforming macOS on measurable criteria is equally valuable.

---

## 2. Established Findings (Reproducible Bugs & Verified Pipeline Mechanics)

The following findings are grounded directly in upstream source inspection and deterministic reproduction on unmodified upstream components:

### 2.1 Two Unfixed FreeType Bounding-Box Clipping Defects on Upstream Cairo `master`
*Package: [`research/cairo-subpixel-clip-upstream/`](../research/cairo-subpixel-clip-upstream/README.md) ([`CODE_REVIEW.md`](../research/cairo-subpixel-clip-upstream/CODE_REVIEW.md), [`MR_DRAFT.md`](../research/cairo-subpixel-clip-upstream/MR_DRAFT.md), [`ISSUE_DRAFT.md`](../research/cairo-subpixel-clip-upstream/ISSUE_DRAFT.md))*

- **Distinction from `cairo#990`:** On Cairo `1.18.6`, hardcoded `CAIRO_ROUND_GLYPH_POS_ON` in `cairo-image-surface.c` caused unhinted masked subpixel clipping (`-7.38%` coverage loss on Inter `'H'`, `+0.34 px` non-monotonic centroid jump). Verification against upstream Cairo `master` (`2b02ee86bd15`, `1.18.7`) confirmed Behdad Esfahbod's commit `2dc173f046b5` (MR `!687`, closing `#990`) already fixed that unhinted positioning defect.
- **Two separate defects survive on unmodified `master`:**
  1. **`CAIRO_HINT_METRICS_OFF` + outline hinting (`SLIGHT`/`MEDIUM`/`FULL` — Linux Pango/GTK4 default):** `_cairo_ft_scaled_glyph_init_metrics()` reloads at `units_per_EM` (unhinted) to compute both public metrics and internal `scaled_glyph->bbox`, while `_cairo_ft_scaled_glyph_init_surface()` renders the target-size hinted outline. Hinting pushes ink outside `scaled_glyph->bbox`, clipping glyphs in masked compositing paths (non-rectangular clip masks, `CAIRO_OPERATOR_SOURCE`, overlapping `CAIRO_OPERATOR_OVER`): **`3,861` failing cases** across synthetic TTF, Inter Variable, and Noto Sans Regular (up to **`-45.86%`** coverage loss on Noto `'-'`, **`-44.05%`** on synthetic `'-'`, **`-16.69%`** on Inter `'T'`).
  2. **`CAIRO_ANTIALIAS_SUBPIXEL` FIR LCD filter padding:** FreeType's `±1 px` `FT_LCD_FILTER_DEFAULT`/`LIGHT` padding is omitted from `scaled_glyph->bbox`, clipping outer LCD columns on overlapping `CAIRO_OPERATOR_OVER`.
- **Verified upstream fix:** Three reviewed patches (`+30` lines using tight `FT_Outline_Get_BBox()`, `+21` lines LCD padding, and native `CAIRO_TEST(ft_glyph_bbox_extents, ...)` using an embedded 1,064-byte TTF with `cairo_font_face_set_user_data()` lifetime binding) reduce `3,863` failures to **`0`**, pass on both `image` and `xlib` (`xvfb-run`), pass clean under **ASan + LSan + UBSan**, and preserve public `cairo_scaled_font_glyph_extents()` bit-identically (`0.00e+00` delta across 564 cases).

### 2.2 Modern Linux Layout Stacks Already Support Fractional Positioning When Configured Properly
*Study: [`research/glyph-positioning/`](../research/glyph-positioning/README.md) ([`pipeline-rounding-audit.md`](../research/glyph-positioning/pipeline-rounding-audit.md))*

- **GTK4 `4.24.1` (`GTK_FONT_RENDERING_AUTOMATIC` default):** Sets `CAIRO_HINT_METRICS_OFF` + `pango_context_set_round_glyph_positions(ctx, FALSE)`, achieving **`0.0000 px`** pairwise kerning error and **`≤ 0.0027%`** logical width drift across `100%–200%` scaling. Switching to `GTK_FONT_RENDERING_MANUAL` (default `gtk-hint-font-metrics=TRUE`) reintroduces `0.3075 px` mean (`0.8232 px` max) kerning error and a `67.5 logical px` width swing.
- **Qt `6.12.1` (`PreferDefaultHinting` / `PreferNoHinting`):** Achieves `0.0081 px` mean kerning error and `100%` DPR scaling invariance, whereas `PreferFullHinting` degrades kerning `88×` (`0.7161 px` mean) and collapses to 1-phase floor snapping (`0.9375 px` max centroid error). Remaining minor deficiency: `QFontEngine::subPixelPositionFor()` truncates rather than rounding to the nearest quarter-pixel (`0.2171 px` max centroid error vs. `~0.125 px` theoretical).
- **Chromium `159` (`@font-face`, Skia + Fontations):** Achieves `0.0034–0.0062 px` kerning error, `0.00%–0.06%` width drift, identical `10` wrapped lines across `100%–200%`, and nearest-bucket 4-phase Skia positioning (`0.125–0.167 devpx` max centroid error). Remaining policy question: Linux 1× system UI fonts under `hintfull` still gate `SkFont::setLinearMetrics(true)` behind `device_scale_factor > 1.0f`.
- **Variable-font `opsz` scaling pitfall:** Scaling Pango via `pango_font_description_set_absolute_size(size * scale)` shifts `opsz` (`-3.64%` width error on Inter Variable at 2×); scaling via `pango_cairo_context_set_resolution(72 * scale)` preserves `opsz` cleanly.

### 2.3 IBM Plex Sans `gasp` Table Independence on Linux vs. TrueType Bytecode Cliffs
*Study: [`research/ibm-plex/`](../research/ibm-plex/README.md)*

- Binary inspection of `IBMPlexSans-Regular.ttf` (`v2.0.0`, `v6.4.0`, `@1.3.6`) confirmed `gasp` clears `SYMMETRIC_SMOOTHING` across `9–16 ppem` (`0x0005` / `0x0007`), matching documented Windows/DirectWrite regressions (`Mozilla #1562857`, `IBM/plex #402, #458`).
- On Linux (`FreeType 2.15.0`), none of `libcairo`, `libpangoft2`, `libQt6Gui`, or `chromium` imports `FT_Get_Gasp`, and `prep`/`fpgm` contain `0` `GETINFO` opcodes. Surgically patching `9–16 ppem` `gasp` to `0x000f` (3 bytes) produced **`0` changed pixels** across `6–32 ppem` for both `FT_LOAD_DEFAULT` and `FT_LOAD_TARGET_LCD`.
- Independently of `gasp`, native TrueType bytecode hinting exhibits a sharp 1-px → 2-px stem-snapping cliff at **`22 → 23 ppem`**: **`+36.6%`** normalized ink jump on `'e'` (`+49.3%` raw ink) and **`+20.8%`** across 10 representative glyphs.

### 2.4 Chromium Linux Unconditional Fontations Architecture & Skia A8 Gamma Inconsistency
*Study: [`research/fontations/`](../research/fontations/README.md) ([`pipeline-architecture.md`](../research/fontations/pipeline-architecture.md), [`fontlab-audit.md`](../research/fontations/fontlab-audit.md))*

- Chromium HEAD (`0334f091`, matching Chromium `159`) unconditionally enables Fontations (`FC_FONTATIONS=1`) for both system and web fonts on Linux; historical `FontationsLinuxSystemFonts` toggles were removed, so `FREETYPE_PROPERTIES` no longer affects Chromium.
- `skrifa 0.50.0` has zero active stem darkening (only dead `darken_y: Fixed::ZERO` scaffolding in `cff/hint.rs`; open issues `googlefonts/fontations#1407` and `#1493`). Tricky fonts (`FT_IS_TRICKY`) are already handled via `OutlineGlyphCollection::require_interpreter()`.
- **Skia A8 `SkMaskGamma` inconsistency:** `SkTypeface_FreeType::onFilterRec()` strips pre-blend LUTs on Linux A8 masks (`!SK_GAMMA_APPLY_TO_A8`), whereas `SkTypeface_Fontations::onFilterRec()` omits that guard — applying `SkMaskGamma(1.2, 0.2)` to direct-mask A8 text while GPU SDF A8 text skips it.
- **`LD_PRELOAD` hooking (`fontlab`) is non-viable long-term:** Hardcodes `FT_LOAD_TARGET_LIGHT` (bypassing TrueType stem darkening), lacks `ARM64` support, overwrites `endbr64` (breaking Intel CET/IBT), fails static ELF discovery on VS Code `1.151.1`, and fails under `AT_SECURE=1` sandboxes.

### 2.5 Qt 6.12.1 Gamma-Corrected Text Pipeline & TrueType Gap
*Study: [`research/qt6-gamma/`](../research/qt6-gamma/README.md) ([`qt6-pipeline-trace.md`](../research/qt6-gamma/qt6-pipeline-trace.md))*

- `QWaylandIntegration`, `QXcbIntegration`, and `QOffscreenIntegration` all return identical `FontSmoothingGamma = 1.7` on Linux, and `QPainter` (`QRasterPaintEngine`) already implements full `QColorTrcLut::fromGamma(1.7f)` blending for both A8 grayscale and A32 RGB LCD masks.
- `QFontEngineFT::init()` queries `"cff"` only (`stemDarkeningDriver`), leaving TrueType and autofitter darkened faces blended at naive sRGB `γ = 1.0`.
- Qt Quick `Text.QtRendering` (SDF default) extracts outlines at `units_per_EM` (bypassing all stem darkening, `0.0%` delta), while `Text.NativeRendering` (`8bittextmask.frag`) ignores `expectsGammaCorrectedBlending()` even for CFF fonts.

### 2.6 Pixel-Aligned Hybrid Fonts & Toolkit Policy Propagation Gap
*Study: [`research/pixel-aligned-fonts/`](../research/pixel-aligned-fonts/README.md)*

- Pixel-aligned hybrid fonts such as Erik's *Unbroken* (`Unbroken-Regular.ttf`, OFL-1.1) combine 100%-integer-aligned vertical/horizontal stems (`565/565` edges at `10/20/30 ppem`) with intentionally antialiased quadratic-Bézier curved bowls (`687` off-curve points).
- Unguarded stem darkening expands `1.00 px` stems to `1.281 px` (`+28.1%`) with `856` adjacent-pixel bleed sites across 75 ASCII glyphs at `10 ppem`.
- **Outline-darkening opt-out alone is insufficient:** Even with FreeType darkening OFF, active compositor coverage correction alters **`100%` of curved AA pixels** (`235/235` at `10 ppem`: `-17.24%` BoW / `+15.63%` WoB under sRGB linear, `-11.44%` / `+10.68%` under Qt6 `γ = 1.7`; `930/930` at `30 ppem` with `max Δ = 73/255`), while `antialias=OFF` destroys curved bowls (`max Δ = 130`).
- **End-to-end propagation gap:** Although Fontconfig attaches custom `stemdarkening=false` / `opticalcompensation=none` to `FcPattern`, **`0 / 5` stock desktop stacks (`Cairo`, `Pango+Cairo`, `GTK4`, `Qt6`, `Chromium/Skia`) currently consume it**. Only direct `FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING = 0)` and `skrifa::DrawSettings::with_stem_darkening(None)` suppress darkening at the engine boundary today.

---

## 3. Experimental Results (94 Font Faces & Live Toolkit Measurements)

> **Attribution & Methodological Caveats:**
> - **Attribution:** The `64×` pairwise kerning improvement, `33 → 0` scaling reflow elimination, and `3–4.5×` rasterization speedup come primarily from **unrounded hintless metrics**, which FreeType, Pango/Cairo/GTK4, Qt 6, and Skia/Fontations already support. Clearstem's distinct algorithmic contribution is **adaptive optical stem compensation** (restoring linear-light weight and reducing fractional-phase grayscale contrast variation without RGB fringing).
> - **Proxy metric:** Subpixel contrast variation (`E = Σ(α²)/Σ(α)` swing across quarter-pixel phases) is an objective coverage-domain signal metric, not a direct human readability or preference measurement.
> - **Provenance:** All Linux figures below were measured on a single Linux `x86_64` host (`FreeType 2.15.0`, `HarfBuzz 15.2.0`, `Pango 1.58.2`, `Cairo 1.18.6`/`1.18.7`, `GTK4 4.24.1`, `Qt 6.12.1`, `Chromium 159`, `skrifa 0.50.0`) and have not yet been independently reproduced on other hosts or architectures.

### 3.1 Multi-Engine Development Corpus (`n = 69` Faces, `13` Writing Systems)
*Sources: [`research/font-corpus/`](../research/font-corpus/README.md), [`research/fontations/`](../research/fontations/README.md), [`research/glyph-positioning/`](../research/glyph-positioning/README.md)*

| Engine & Mode (`n = 69`) | Avg `≥10%` Cliffs (`8–32`) | Multi-Hole Counters @ `10 / 12 / 14 ppem` | Pairwise Kerning Med (`n = 5,062`) | Scale Reflows (`100–200%`) | Exact CBox Clips | Subpixel Contrast Swing (`14 ppem`) | Mean Uncached Speed (`µs/gl`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `ft_native` *(rounded / unrounded)* | `37 / 69` | `89.0% / 95.4% / 93.2%` | `0.320` / `0.273 px` | `33 / 240` | `0` | `8.50%` | `5.69` |
| `ft_autohint` *(darkening OFF)* | `51 / 69` | `93.4% / 95.3% / 93.0%` | `0.242` / `0.005 px` | — | `0` | `7.94%` | `2.93` |
| `ft_hintless` *(unrounded)* | `0 / 69` | `100.0% / 100.0% / 100.0%` | `0.005 px` | `0 / 240` | `0` | `8.01%` | `1.57` |
| **`ft_clearstem` *(unrounded)*** | **`0 / 69`** | `97.2% / 97.8% / 98.7%` | **`0.005 px`** | **`0 / 240`** | **`0`** | **`4.62%`** *(med `3.42%`)* | `2.32` *(med `1.84`)* |
| `skrifa_hinted_smooth` *(Skia def.)* | `35 / 69` | `88.5% / 94.1% / 92.6%` | — | — | `0` | `7.88%` | `5.81` |
| `skrifa_hintless` | `0 / 69` | `100.0% / 100.0% / 100.0%` | — | — | `0` | `8.01%` | `1.21` |
| `skrifa_safeguarded_alloc` | `0 / 69` | `99.9% / 99.8% / 100.0%` | — | — | `0` | `5.09%` | `2.81` |
| **`skrifa_safeguarded_scratch`** | **`0 / 69`** | **`99.9% / 99.8% / 100.0%`** | — | — | **`0`** | **`5.09%`** | **`2.03`** |

- **Scaler vs. rasterizer isolation (7 fonts, `14 ppem`):** `Skrifa` vs. `FreeType` hintless outlines match to **`0.00000 px`** Hausdorff error; `ftgrays` vs. `zeno` differ by `0.000%–0.026%` ink; `SkMaskGamma(1.8, 0.0)` without darkening washes out Black-on-White ink by `-23.9%` to `-28.8%`; pairing `skrifa` stem compensation with `SkMaskGamma(1.8, 0.25)` restores BoW optical weight within **`±1.1%`** across Latin/Serif/Arabic (`-3.8%` on dense CJK by design).
- **Reusable scratch (`DarkenScratch`):** Cuts uncached safeguarded `skrifa` latency from `2.81 → 2.03 µs/gl` (**`1.38×`** speedup, `48.4%` darkening overhead removed, `0` steady-state reallocs, `0` diff pixels across `18,900` renders).

### 3.2 Held-Out Unseen Font Validation (`n = 25` Strictly Disjoint Faces)
*Source: [`research/fontations/results/heldout_validation.csv`](../research/fontations/results/heldout_validation.csv)*

Evaluated on 25 unseen font binaries (`0` path and `0` SHA-256 overlap with the 69-face corpus, spanning Liberation/URW/JetBrainsMono/Source Serif Display/Noto Display & Mono/Variable Italics TTF+CFF2, 7 non-Latin scripts, and `Unbroken-Regular.ttf`):

- **Fractional-positioning contrast variation (`14 ppem`, 24 scalable faces):** `6.39%` (hintless) → **`4.53%`** (safeguarded Clearstem), **`-29.2%`** relative reduction.
- **Multi-hole counter preservation (`10 / 12 / 14 ppem`):** **`100.0% / 98.9% / 99.5%`**.
- **Ink-density cliffs (`8–32 ppem`) / exact CBox clips:** **`0`** / **`0`**.
- **Uncached speed (`DarkenScratch`, `14 ppem`):** **`2.06 µs/gl`** (`1.37×` faster than `2.82 µs/gl` alloc; `0` diff pixels).
- **Pixel-aligned opt-out (`Unbroken-Regular.ttf` @ `10 / 20 ppem`):** **`0 / 0`** diff pixels when opted out.
- **Glyph-cache & scratch tests (`harness/src/cache.rs`):** **`9 / 9`** unit tests passing (`#![forbid(unsafe_code)]`, `0` warnings).

### 3.3 Qt 6.12.1 Gamma Integration & Pixel-Aligned Preservation Prototypes
- **Qt Widgets (`QPainter` A8/A32, `15 ppem`, `960` measurements):** Extending `QFontEngineFT::init()` (43-line patch) to detect Clearstem TrueType stem darkening reuses Qt's existing `γ = 1.7` LUT and lowers BoW/WoB physical luminance asymmetry from **`1.63×–1.71×` → `1.19×–1.21×`**, matching CFF (`1.19×–1.22×`).
- **Pixel-aligned preservation (`Unbroken` + synthetic 6×10 / 12×20 Retina):** `49 / 49` bit-exact assertions pass at engine level (`FT_PARAM_TAG_STEM_DARKENING = 0` and detector-gated); optional conservative geometry detector achieved **`0 / 1,775`** false positives across the 69-face corpus + extra monospace faces (`8–32 ppem`), though explicit per-font policy remains the primary reliable control pending unseen-corpus detector validation.

---

## 4. Subjective Preferences & Engineering Trade-Offs

Not every typography choice has a single objectively "correct" answer. The following decisions involve legitimate user and platform trade-offs that should remain configurable rather than hardcoded:

1. **Pixel-snapped sharpness vs. resolution-independent geometry:** On low-DPI (`~96–110 PPI`) 1× monitors, some readers prefer the high-contrast crispness of slight vertical hinting (`FT_LOAD_TARGET_LIGHT`) or native bytecode hinting despite metric drift and size-ramp cliffs; others prefer hintless geometric consistency and stable line wrapping. Both modes should remain selectable.
2. **Optical weight & polarity targets:** Pure IEC sRGB linear blending (`γ ≈ 2.2`), Qt's `γ = 1.7`, CoreText's approximate `γ = 1.8 / contrast = 0.25`, and Clearstem's OLED perceptual curve (`1.45 / 0.90`) represent different balances between Black-on-White/White-on-Black physical luminance symmetry, OLED dark-mode halation, and perceived stroke boldness. None is universally optimal across every panel technology and ambient lighting condition.
3. **RGB subpixel AA as an optional low-DPI LCD optimization:** Moving from 1-phase integer snapping to 4-phase grayscale positioning reduces optical centroid error from `0.500 px → 0.131–0.139 px` with **`0.000` chroma fringe** and works on OLED/PenTile, rotated monitors, screenshots, and fractional Wayland scaling. RGB LCD filtering (`FT_RENDER_MODE_LCD`) further reduces contrast shimmer (`5.00% → 0.57%`) only by introducing `0.134–0.146` edge chroma fringing; it should remain an optional 1× upright RGB-stripe LCD choice, never a prerequisite for fractional positioning.
4. **Reference, not mandate (macOS vs. Linux):** Apple's CoreGraphics provides a cohesive single-vendor baseline, yet forces a global `AppleFontSmoothing=0` hammer to preserve pixel-aligned fonts like *Unbroken*. A standardized per-font `opticalcompensation=none` policy on Linux can surpass macOS here by protecting pixel-aligned fonts and typography tools per-family without degrading general UI text.

---

## 5. Unresolved Questions & Technical Review Agenda

The following open questions are explicitly flagged for external validation and maintainer feedback (including invited review from **Behdad Esfahbod** and FreeType / Fontations / Cairo / Qt / Fontconfig maintainers):

### 5.1 Optical Compensation Model (Priority Questions for Typography / Engine Experts)
1. **Local negative-space clamp vs. simple contour attenuation:** In the `skrifa` prototype, clamping dilation locally where opposing contour edges approach counter collapse lifted 10 ppem multi-hole counter preservation from `97.8% → 99.9%` (`100.0%` held-out) at `~0.8 µs/gl` overhead over hintless. Is a geometric counter-proximity clamp the right general model across scripts (Arabic, Indic, dense CJK, black weights), or is a stem-width-indexed curve (like CFF's `darken_x`/`darken_y` or an analytic SDF/coverage-space adjustment) cleaner?
2. **macOS empirical characterization (pending hardware run):** Executing [`research/macos-parity/run_macos_sweep.sh`](../research/macos-parity/run_macos_sweep.sh) and [`research/glyph-positioning/src/macos_positioning_bench.m`](../research/glyph-positioning/src/macos_positioning_bench.m) on macOS hardware will test our nested Models 1–4 (`size`, `H/V anisotropy`, `weight`, `local geometry`) against real CoreGraphics `AppleFontSmoothing` levels `0–3` and CoreText subpixel quantization. If Clearstem's safeguarded model outperforms Apple on counter preservation or heavy-weight stability, we should preserve those strengths rather than fitting blindly to macOS.
3. **Outline dilation vs. coverage-domain compensation:** Where is the optimal split between pre-raster geometric outline dilation (in FreeType/`skrifa`) and post-raster coverage/gamma compositing (in Cairo/GSK/Qt/Skia), especially for GPU SDF/path renderers (`Qt Quick`, `Vello`, `Skia` GPU text)?

### 5.2 Cross-Stack Layering & Maintainer Policy Questions
4. **Fontations (`#1407` / `#1493`):** Should `skrifa` implement CFF-native `darken_y` first and layer format-agnostic outline dilation separately, or expose a composable `OutlinePen` + `&mut DarkenScratch` adapter?
5. **FreeType `truetype` driver:** Should `truetype` stem darkening apply only under `FT_LOAD_NO_HINTING` or whenever `no-stem-darkening=0`, and should `FT_IS_TRICKY` faces be unconditionally skipped?
6. **Per-font opt-out propagation (`opticalcompensation`):** Can Fontconfig standardize `opticalcompensation` (`auto` / `none` / `outline-only` / `coverage-only`) so Cairo, Pango, GTK4, Qt6, and Chromium/Skia couple rasterizer and compositor opt-out cleanly? And for `@font-face` web fonts that bypass Fontconfig, is an OpenType `gasp` v2 flag or `meta` tag worth proposing long-term?
7. **Qt 6 & Chromium minor positioning items:** Is Qt 6's `QFontEngine::subPixelPositionFor()` floor-truncation bias (`0.217 px` vs `0.125 px` nearest-bucket) intentional or worth aligning to nearest-bucket rounding? What is the upstream rationale for Chromium's `device_scale_factor > 1.0f` gate on `setLinearMetrics(true)` for 1× Linux UI fonts?
8. **External validation:** Independent reproduction on non-`x86_64` (`aarch64`) hosts, clean distribution builds, and human perceptual evaluation beyond coverage-domain contrast proxies.

---

## 6. Independent Upstream Contribution Roadmap

Clearstem remains an experimental umbrella repository while individual components are reviewed and contributed upstream independently:

| Order | Project | Contribution | Readiness & Package |
| :---: | :--- | :--- | :--- |
| **1** | **Cairo** | Hinted `HINT_METRICS_OFF` bbox clipping + FIR LCD padding fixes + native `cairo-test-suite` test | **Code-reviewed, ASan/UBSan & `image`/`xlib` verified; MR draft ready** — [`research/cairo-subpixel-clip-upstream/`](../research/cairo-subpixel-clip-upstream/MR_DRAFT.md) |
| **2** | **Fontations** | Safe `no_std + alloc` adaptive stem compensation + `DarkenScratch` + 94-face dataset for `#1407`/`#1493` | **Issue response & RFC ready** — [`research/fontations/ISSUE_1407_1493_RESPONSE.md`](../research/fontations/ISSUE_1407_1493_RESPONSE.md) |
| **3** | **FreeType** | Optional off-by-default adaptive TrueType stem darkening via existing properties API | **Independent RFC & patch ready** — [`research/freetype-rfc/RFC-optional-truetype-stem-darkening.md`](../research/freetype-rfc/RFC-optional-truetype-stem-darkening.md) |
| **4** | **Skia** | Linux `SkTypeface_Fontations` A8 `SkMaskGamma` inconsistency report | **Source & empirical audit complete** — [`research/fontations/pipeline-architecture.md`](../research/fontations/pipeline-architecture.md) |
| **5** | **Qt 6** | Extend `QFontEngineFT` gamma detection to TrueType/autofitter (+ discuss floor-quantization bias) | **43-line experimental patch ready** — [`research/qt6-gamma/`](../research/qt6-gamma/README.md) |
| **6** | **GTK4** | Optional configurable GPU glyph coverage compensation with per-font opt-out | **Experimental prototype** — [`patches/gtk4/`](../patches/gtk4/) |
| **7** | **Fontconfig** | Standardized `opticalcompensation` per-font policy (`auto`/`none`/`outline-only`/`coverage-only`) | **Design proposal & XML profile** — [`research/pixel-aligned-fonts/`](../research/pixel-aligned-fonts/README.md) |
