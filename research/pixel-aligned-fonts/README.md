# Pixel-Aligned Outline Fonts & Bit-Exact Preservation for Clearstem

**Research case study inspired by Erik's [Unbroken Font](https://unbroken.se/font)**

Scalable outline stem darkening and linear-light / perceptual coverage correction solve gamma-induced thinning on standard vector typefaces (Inter, IBM Plex, Noto, GeistMono, Source Serif), where arbitrary stem coordinates land across fractional pixel boundaries. **Pixel-aligned outline fonts** are the opposite design contract: their authors place TrueType (`glyf`) stem edges on **exact integer pixel boundaries** at target `ppem` sizes (`1.00 px` or `2.00 px` stems) so that unhinted rasterization produces razor-sharp edges with zero subpixel spill, while hybrid designs like Erik's `Unbroken` pair those binary pixel stems with **intentionally antialiased quadratic-Bézier curved bowls** (`o, e, c, s, a, g, 0, 8, O, C, S, Q`).

When stem darkening runs unguarded on such a font, outward contour emboldening (`FT_Outline_EmboldenXY`) expands a `1.00 px` stem to `1.281 px` (`+18/64 px`), smearing gray coverage haze into adjacent empty pixel columns — the exact failure mode that forces macOS users of Unbroken Font to globally disable font smoothing (`defaults -currentHost write -g AppleFontSmoothing -int 0`). Furthermore, **even when FreeType outline stem darkening is suppressed**, leaving compositor coverage/gamma correction active alters **100% of the antialiased pixels on Unbroken's curved bowls** (`-17.24%` to `-28.14%` ink mass under IEC sRGB linear-light BoW, `+7.59%` to `+12.15%` under Clearstem OLED perceptual BoW, `-11.44%` to `-18.66%` under Qt6 `gamma=1.7`, and up to `max Δ = 73/255` even at `30 ppem`).

### Bit-Exact Preservation Requirement, Verified vs Unwired Layers & Control Hierarchy

The hard correctness bar for pixel-aligned fonts at their intended rasterization sizes is **bit-exact preservation (`0` differing pixels / `0` differing bytes / `0` adjacent-pixel bleed vs unmodified stock FreeType grayscale AA composited without optical compensation)**.

> **Critical Distinction — Verified Engine-Level Opt-Out vs End-to-End Toolkit Propagation Gap:**
> - **What WORKS today (engine layer, verified bit-exact):** Direct FreeType `FT_Face_Properties(face, 1, &FT_PARAM_TAG_STEM_DARKENING(0))`, Skrifa `DrawSettings::with_stem_darkening(None)`, embedded bitmap strikes (`EBDT`/`CBDT`/`sbix`), and monochrome rendering (`FT_LOAD_TARGET_MONO` / `FT_RENDER_MODE_MONO` — suitable only for pure binary stair-step fonts, **not** Unbroken's curved bowls).
> - **What does NOT propagate end-to-end today (toolkit & compositor layer, empirically verified in Section 4):** Fontconfig attaches custom properties (`stemdarkening=False` / `opticalcompensation="none"`) to `FcPattern`, **yet `0 / 5` stock desktop stacks (`Cairo`, `Pango+Cairo`, `GTK4`, `Qt6`, `Chromium/Skia`) read them today**, and Clearstem's own Cairo/GTK4 patches (plus stock Chromium/Skia `SkTypeface_Fontations`) apply coverage correction globally without checking per-font `FcPattern` policy.

Clearstem's preservation architecture therefore uses a two-layer control hierarchy:
1. **Primary, reliable mechanism (target architecture) — Standardized per-font rendering policy (`opticalcompensation=none`):** Per-font Fontconfig rules ([`fontconfig/65-optical-compensation-policy.conf`](fontconfig/65-optical-compensation-policy.conf), with backwards-compatible `stemdarkening=false` in [`fontconfig/65-clearstem-pixel-fonts.conf`](fontconfig/65-clearstem-pixel-fonts.conf)) consumed by toolkits to disable **both** outline stem darkening (`FT_PARAM_TAG_STEM_DARKENING = 0` / `skrifa::DrawSettings::with_stem_darkening(None)`) **and** compositor coverage/gamma compensation (Cairo LUT, GTK4 GSK shader, Qt6 `QColorTrcLut`, Skia `SkMaskGamma`), while keeping normal grayscale antialiasing orthogonal and preserved.
2. **Optional convenience only — Conservative geometric outline detector (`pixel_aligned_detector.c`):** A geometry-based pre-check that identifies strict pixel-grid and pixel-aligned-stem outlines at their exact integer grid `ppem`. **No geometric heuristic establishes designer intent**, and although this prototype achieved `0 / 69` false positives on the local 69-face corpus (`8–32 ppem`), **held-out validation on a broader set of unseen fonts is required** before treating automatic detection as anything more than an optional convenience alongside explicit per-font opt-out.

This directory contains a self-contained audit, deterministic offline fixtures, the optional two-tier geometry detector, a bit-exact C regression suite, a 69-face corpus false-positive sweep, a **live end-to-end toolkit propagation audit** (`Fontconfig`, `FreeType`, `Cairo`, `Pango`, `GTK4`, `Qt6`, `Skia/Chromium`, `Skrifa`), a **2×2 curved-glyph coverage correction audit** on `Unbroken-Regular.ttf`, and the **standardized `opticalcompensation` rendering-policy proposal** — without modifying Clearstem's frozen core implementation or any system configuration files.

![16× Zoomed Pixel-Grid Comparison](results/pixel_aligned_comparison.png)

---

## 1. Erik's Unbroken Font & Test Fixtures

### 1.1 Unbroken Font Inspection (`unbroken.se/font`)
- **Author / Source:** Erik / Unbroken AB ([unbroken.se/font](https://unbroken.se/font), [github.com/Unbroken](https://github.com/Unbroken)).
- **License:** **SIL Open Font License, Version 1.1 (OFL-1.1)** (`Copyright (c) 2020, Unbroken AB`, Reserved Font Names: `Unbroken`, `Unbroken Retina`, `Unbroken 12 Retina`, etc.).
- **Download & Verification:** Third-party binaries are kept out of git (`.fonts/` is gitignored) and fetched reproducibly via [`fetch_fonts.py`](fetch_fonts.py) from `https://unbroken.se/downloads/UnbrokenFont.zip` (SHA-256 `4be004a002aa7b2f6d56f7110141ff77699e4615ef918b7c85cb28fb8fcf1c12`), verifying all 13 archive members (12 TTFs + `LICENSE`).
- **Published target grid matrix & empirical SFNT inspection:**

| Font file | `upem` | `OS/2` weight | Target grid | Native pixel-perfect `ppem` | H/V stem edges aligned (`<= 1/64 px`) | Off-curve pts (62 alnum) |
|---|---:|---:|---|---|---:|---:|
| `Unbroken-Regular.ttf` | 1000 | 400 | 6×10 (`100 FU/px`) | 10, 20, 30 (1×/2×/3×) | **565 / 565 (100.00%)** | 687 |
| `Unbroken-Italic.ttf` | 1000 | 400 | 6×10 (`100 FU/px`) | 10, 20, 30 | **297 / 297 (100.00%)** | 811 |
| `Unbroken-Bold.ttf` | 1000 | 700 | 1.5px stems (`75..225 FU`) | *(off-grid at 10px — quarter-pixel edges)* | 121 / 582 (20.79% max in 8–32) | 672 |
| `Unbroken-Retina-Regular.ttf` | 1000 | 400 | 12×20 (`50 FU/px`) | 20 (10pt @ 2× Retina) | **567 / 567 (100.00%)** | 688 |
| `Unbroken-Retina-Bold.ttf` | 1000 | 700 | 12×20 (`50 FU/px`) | 20 (10pt @ 2× Retina) | **584 / 584 (100.00%)** | 672 |
| `Unbroken-Retina-Italic.ttf` | 1000 | 400 | 12×20 (`50 FU/px`) | 20 (10pt @ 2× Retina) | **297 / 297 (100.00%)** | 809 |
| `Unbroken12-Retina-Regular.ttf` | 1200 | 400 | 14×24 (`50 FU/px`) | 24 (12pt @ 2× Retina) | **615 / 617 (99.68%)** | 687 |
| `Unbroken12-Retina-Bold.ttf` | 1200 | 700 | 14×24 (`50 FU/px`) | 24 (12pt @ 2× Retina) | **631 / 632 (99.84%)** | 671 |
| `Unbroken12-Retina-Italic.ttf` | 1200 | 400 | 14×24 (`50 FU/px`) | 24 (12pt @ 2× Retina) | **304 / 306 (99.35%)** | 808 |

- **Crucial empirical finding:** Real `Unbroken` outlines are **not** purely stair-stepped polygons. While rectangular glyphs (`H`, `I`, `E`, `L`, `F`, `T`, `l`) have `0` off-curve points and `0` intermediate gray pixels at integer grid sizes, curved glyphs (`o`, `e`, `c`, `s`, `a`, `g`, `d`, `b`, `p`, `q`, `0`, `8`, `O`, `C`, `S`, `Q` — plus `n`'s arch and `i`'s circular tittle) intentionally contain **smooth quadratic-Bézier curves** (`687` off-curve points across A–Z a–z 0–9) **paired with 100%-exact integer-pixel vertical and horizontal stem edges**. Any detector checking only `off_curve == 0` misses Unbroken completely, and any opt-out that ignores compositor coverage correction still corrupts every antialiased curve (Section 5).
- **macOS font smoothing note:** `unbroken.se/font` explicitly warns: *"Font smoothing on macOS makes it impossible to render a pixel-perfect font. It blurs the sharp edges that the entire design depends on."* and instructs users to run `defaults -currentHost write -g AppleFontSmoothing -int 0`.

### 1.2 Local System Inventory & Deterministic Offline Fixtures
- Scanning `fc-list` on this Linux host shows **0 installed bitmap/pixel-outline fonts** (no Terminus/Cozette/Unscii/Gohu/BDF/PCF/OTB installed) and **1 embedded bitmap-strike font**: `/usr/share/fonts/noto/NotoColorEmoji.ttf` (`CBDT`/`CBLC` strike at 109 px).
- To guarantee deterministic offline regression testing with zero external dependencies, [`generate_pixel_grid_ttf.py`](generate_pixel_grid_ttf.py) (pure Python stdlib) builds two public-domain TrueType outline fixtures matching Unbroken's exact metrics (`upem=1000`, `asc=800`, `desc=-200`, `advance=600`, 82 glyphs):
  - `fixtures/SyntheticPixel6x10.ttf` — 100 FUnits/px, 100% on-curve, 100% H/V CW-outer/CCW-hole contours, exact 6×10 pixel grid at 10/20/30 ppem.
  - `fixtures/SyntheticPixel12x20Retina.ttf` — 50 FUnits/px, 100% on-curve, 100% H/V with genuine 1px Retina inner diagonal fillets so its true design grid is 20 cells/em (exact at 20 ppem only, off-grid at 10 ppem).

---

## 2. Source-Verified Audit of Existing FreeType-Layer Preservation Paths

Every engine-layer preservation path below was verified directly in source and confirmed empirically by [`pixel_aligned_regression_test.c`](pixel_aligned_regression_test.c):

| Rendering Path / Override | Source Location (Exact Lines) | Behavior with Clearstem Active | Measured Result (`pixel_aligned_audit.csv`) |
|---|---|---|---|
| **Embedded bitmap strikes (`EBDT`/`CBDT`/`sbix`)** | FreeType `src/truetype/ttgload.c:2725–2793` (`load_sbit_image` returns via `goto Exit` before `load_truetype_glyph` / `tt_apply_stem_darkening` at `:3029`), plus guard `glyph->format != FT_GLYPH_FORMAT_OUTLINE` at `:2652` and `FT_HAS_COLOR(&face->root)` / `FT_LOAD_COLOR` at `:2655–2657`. Skrifa: `skrifa-stem-darkening-prototype.patch:104–116` (`should_skip_darkening` checks `COLR`, `CBDT`, `sbix`). | **Bypassed completely** (`TT_Load_Glyph` exits early; `ftsmooth` never rasterizes an already-bitmap slot). | `NotoColorEmoji.ttf` (CBDT @ 109 px, 20 glyphs): **0 differing bytes (BIT-EXACT)** |
| **Monochrome rendering (`FT_LOAD_TARGET_MONO` / `FT_LOAD_MONOCHROME` / `FT_RENDER_MODE_MONO`)** | FreeType `src/truetype/ttgload.c:2654–2656` (`load_flags & FT_LOAD_MONOCHROME` or `FT_LOAD_TARGET_MODE(load_flags) == FT_RENDER_MODE_MONO` returns immediately). Gamma LUT in `src/smooth/ftsmooth.c:852` gates on `bitmap->pixel_mode == FT_PIXEL_MODE_GRAY`. Cairo patch `0001-clearstem-polarity-linear-glyph-gamma.patch:291` skips `format != CAIRO_FORMAT_A8`. | **Bypassed completely** even with `truetype:no-stem-darkening=0` set globally. *(Destroys Unbroken's curved bowls — Section 5.)* | All 12 tested fonts (75 ASCII glyphs each): **0 differing bytes vs mono (BIT-EXACT)** |
| **Per-face `FT_PARAM_TAG_STEM_DARKENING = 0`** *(Direct FreeType API)* | FreeType `src/base/ftobjs.c:4061–4074` (`FT_Face_Properties` writes `face->internal->no_stem_darkening = TRUE` when `*(FT_Bool*)data == FALSE`). Clearstem `src/truetype/ttgload.c:2666–2667` checks `if (face->root.internal->no_stem_darkening > 0) return;` with highest precedence (above driver properties and `CLEARSTEM_DARKEN`). | **Bypassed completely at the FreeType layer** for that `FT_Face`. *(Not yet invoked by stock Cairo/Pango/GTK4/Qt6/Skia from `FcPattern` — see Section 4.)* | All 12 tested fonts (75 ASCII glyphs each): **0 differing bytes, 0 bleed pixels (BIT-EXACT)** |
| **Compositor coverage LUT endpoints (`0` and `255`)** | Cairo `0001-clearstem-polarity-linear-glyph-gamma.patch:222–223` (`lut[b][0] = 0; lut[b][255] = 255`), GTK4 `0001-clearstem-gsk-polarity-text-gamma.patch` (`alpha > 0.0 && alpha < 1.0`), FreeType `ftsmooth.c:187–188`, Rust `rust/clearstem/src/mode.rs:124–129`. | Pure binary `0`/`255` rectilinear outlines pass untouched, **but intermediate AA pixels (`1..254`) on Unbroken's curved bowls ARE altered** unless coverage correction is also opted out (Section 5). | Verified empirically in Section 5 (`curved_glyph_coverage_audit.csv`). |
| **Unguarded TrueType grayscale (`truetype:no-stem-darkening=0`)** | Clearstem `src/truetype/ttgload.c:2638–2706` (`tt_apply_stem_darkening` -> `FT_Outline_EmboldenXY`), `rust/clearstem/src/darken.rs:197–340`, `skrifa-stem-darkening-prototype.patch:402–421`. | **Fails bit-exactness** on pixel-aligned outlines because they are standard `glyf` outlines with `FT_PIXEL_MODE_GRAY`. | See Section 2.1 below. |

### 2.1 Quantified Damage Today (Unguarded Clearstem `500,325,1000,250,1667,200,2333,0`, 75 ASCII glyphs)

| Font | `ppem` | Stock stem (`H`) | Unguarded stem (`H`) | Differing pixels | **Adjacent-pixel bleed** (`stock=0, test>0`) | Gray pixels (`1..254`): Stock → Test | Max Δ (`0..255`) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `SyntheticPixel6x10` | 10 | `1.000 px` | **`1.281 px`** (+28.1%) | 1,251 | **1,251** | 0 → **1,251** | 120 |
| `SyntheticPixel6x10` | 20 | `2.000 px` | **`2.219 px`** (+10.9%) | 2,444 | **2,444** | 0 → **2,444** | 88 |
| `SyntheticPixel12x20Retina` | 20 | `2.000 px` | **`2.219 px`** (+10.9%) | 2,413 | **2,413** | 0 → **2,413** | 81 |
| `Unbroken-Regular` | 10 | `1.000 px` | **`1.281 px`** (+28.1%) | 1,648 | **856** | 800 → **1,569** | 107 |
| `Unbroken-Regular` | 20 | `2.000 px` | **`2.219 px`** (+10.9%) | 3,493 | **1,568** | 1,932 → **3,390** | 81 |
| `Unbroken-Retina-Regular` | 20 | `2.000 px` | **`2.219 px`** (+10.9%) | 3,502 | **1,564** | 1,944 → **3,399** | 81 |
| `Unbroken-Retina-Bold` | 20 | `3.000 px` | **`3.094 px`** (+3.1%) | 3,534 | **1,554** | 2,061 → **3,438** | 39 |
| `Unbroken12-Retina-Regular` | 24 | `2.000 px` | **`2.156 px`** (+7.8%) | 3,882 | **1,857** | 2,022 → **3,780** | 63 |

*Note:* Notice that on `SyntheticPixel6x10 @ 10 ppem`, **100% of the 1,251 differing pixels are adjacent-pixel bleed** into previously empty pixel columns/rows, turning a zero-gray crisp bitmap aesthetic into a 1,251-pixel gray halo.

---

## 3. Optional Convenience: Conservative Geometry-Based Detector (`pixel_aligned_detector.c`)

> **Scope & Limitations:** Explicit per-font override (Fontconfig policy + toolkit wiring to both `FT_PARAM_TAG_STEM_DARKENING = 0` and coverage-LUT bypass) is the **primary, reliable mechanism** for guaranteeing bit-exact preservation (`0` differing pixels). The geometric detector below is evaluated strictly as an **optional convenience** for out-of-the-box ergonomics when no Fontconfig rule has been installed. A geometric check inspects outline coordinates rather than designer intent, and while it achieves `0 / 69` false positives on the local corpus below, **held-out validation on unseen fonts** (including geometric display faces, technical CAD/stencil fonts, and additional pixel/bitmap-derived families) is required before enabling any automatic heuristic by default.

Rather than inventing a proprietary SFNT table, [`pixel_aligned_detector.c`](pixel_aligned_detector.c) inspects raw unscaled outlines (`FT_LOAD_NO_SCALE | FT_LOAD_NO_BITMAP`, making it completely invariant to active `FT_Library` darkening state) across up to 62 representative glyphs (ASCII `A–Z a–z 0–9`, falling back to the first 62 mapped glyphs for non-Latin fonts) and classifies `(face, ppem)` into two strict tiers:

1. **`PIXEL_CLASS_STRICT_GRID`** (pure stair-step pixel-outline fonts: `SyntheticPixel6x10`, `SyntheticPixel12x20Retina`, Unscii, Cozette, Terminus TTF):
   - **100%** on-curve points (`off_curve_points == 0`), **100%** horizontal/vertical segments (`diag_segments == 0`)
   - **100%** of vertices and **100%** of glyph advances within `<= 1/64 px` (`0.015625 px`) of exact integer pixels at `ppem`
   - Coarse integer FUnit periodicity: `funit_grid_step = gcd(upem, aligned_fu_gcd)` gives `design_grid_per_em = upem / funit_grid_step <= 32`, and `ppem % design_grid_per_em == 0` (`ppem <= 36`).
2. **`PIXEL_CLASS_ALIGNED_STEMS`** (Unbroken-class pixel-aligned stem outlines with smooth rounded bowls/diagonals):
   - At least `>= 20` sampled glyphs and `>= 100` on-curve horizontal/vertical stem edges
   - **`>= 98.0%`** of all on-curve H/V stem edges land within `<= 1/64 px` of exact integer pixels at `ppem`
   - **100%** of sampled glyph advances land within `<= 1/64 px` of exact integer pixels
   - Same coarse integer FUnit periodicity (`4 <= design_grid_per_em <= 32`, `ppem % design_grid_per_em == 0`, `ppem <= 36`).
3. **`PIXEL_CLASS_NONE`**: Normal scalable outlines **and** pixel-aligned fonts rendered at non-intended off-grid sizes (e.g., `13 ppem`).

### 3.1 True-Positive & 69-Face Corpus False-Positive Sweep (`results/detector_corpus_sweep.csv`)

Swept across all **25 sizes (`8–32 ppem`)**:

- **True Positives (exact match to Unbroken's published pixel-perfect matrix):**
  - `SyntheticPixel6x10`: **`10, 20, 30 ppem`** (`STRICT_GRID`, `1.0000` H/V alignment); **rejected** at `13 ppem` (`NONE`)
  - `SyntheticPixel12x20Retina`: **`20 ppem` only** (`STRICT_GRID`, `1.0000`); **rejected** at `10` & `13 ppem`
  - `Unbroken-Regular` & `Unbroken-Italic`: **`10, 20, 30 ppem`** (`ALIGNED_STEMS`, `1.0000`); **rejected** at `13 ppem` (`NONE`)
  - `Unbroken-Bold`: **`[]` (0/25)** — correctly rejected because 1.5px stems sit at quarter-pixels (`0.75..2.25 px`) at 10 ppem
  - `Unbroken-Retina-Regular`, `Bold`, `Italic`: **`20 ppem` only** (`ALIGNED_STEMS`, `1.0000`)
  - `Unbroken12-Retina-Regular`, `Bold`, `Italic`: **`24 ppem` only** (`ALIGNED_STEMS`, `0.9935–0.9984`)
- **False-Positive Sweep across ALL 69 Normal Faces in `research/font-corpus/results/manifest.tsv` (`8–32 ppem`):**
  - **69 faces × 25 sizes = 1,725 tests → `0 / 69` false positives (`0 / 1,725` tests)!**
  - **Highest H/V alignment ratio across all 69 normal faces:** `0.3648` (`inter_var_800`) vs the `>= 0.9800` threshold — a **61.5 percentage-point separation deadband**!
  - **Extra monospace stress tests (`LiberationMono-Regular`, `NotoSansMono-Regular` across `8–32 ppem`):** **`0 / 50` false positives** (max H/V ratio `0.2145` and `0.2971`).

### 3.2 Bit-Exact Regression Suite (`pixel_aligned_regression_test.c`)

Running `./pixel_aligned_regression_test` against `clearstem-v2-work/ft-build` (`FREETYPE_PROPERTIES=""`) executes **49 assertions** (`0 failures`):
- All pixel-aligned fonts at intended `ppem` pass **100% bit-exact (`0` diff bytes, `0` bleed pixels)** under:
  1. Per-face `FT_PARAM_TAG_STEM_DARKENING = 0`
  2. Monochrome `FT_LOAD_TARGET_MONO | FT_LOAD_MONOCHROME`
  3. Detector-gated Clearstem (`clearstem_detect_pixel_aligned(face, ppem) != PIXEL_CLASS_NONE -> FT_PARAM_TAG_STEM_DARKENING = 0`)
- Off-grid non-intended sizes (`Unbroken-Regular @ 13 ppem`, `SyntheticPixel6x10 @ 13 ppem`) and normal fonts (`InterVariable @ 14 ppem`, `LiberationMono-Regular @ 14 ppem`) remain **unmodified (darkening applied normally)**.
- Embedded bitmap strikes (`NotoColorEmoji.ttf`, CBDT @ 109 px) pass **100% bit-exact (`0` diff bytes)**.

---

## 4. End-to-End Toolkit Propagation Audit (`results/toolkit_propagation_audit.csv`)

A critical distinction must be drawn between **FreeType supporting per-face `FT_Face_Properties`** and **desktop toolkits actually propagating Fontconfig rules into FreeType and their own compositors**.

To test real end-to-end behavior without modifying `/etc/fonts` or `~/.config/fontconfig`, [`run_toolkit_propagation_audit.py`](run_toolkit_propagation_audit.py) constructs an isolated temporary `FONTCONFIG_FILE` wrapping `/etc/fonts/fonts.conf` + `.fonts/UnbrokenFont` + [`fontconfig/65-clearstem-pixel-fonts.conf`](fontconfig/65-clearstem-pixel-fonts.conf) and launches fresh, clean-environment subprocesses of [`probe_ft_cairo_pango_gtk4.c`](probe_ft_cairo_pango_gtk4.c) and [`probe_qt6_fc.cpp`](probe_qt6_fc.cpp) against `Unbroken-Regular.ttf` at `10` and `20` ppem (`H` straight stem + `o` curved bowl, BoW & WoB).

### 4.1 Live-Measured & Source-Verified Propagation Matrix (`Unbroken-Regular.ttf @ 10 ppem`)

| Layer / Stack | Audit Method | `FcPattern` carries `stemdarkening=False`? | Consumes FC rule? | Outline Darkening Suppressed? | Compositor Coverage Correction | Live `H` BoW diff (bleed) | Live `o` BoW diff (mass Δ) | Live `o` WoB diff (mass Δ) | Exact Source Gap / Required Hook |
|---|---|---|---|---|---|---:|---:|---:|---|
| **Direct FreeType** (`FT_Face_Properties=0` control) | **Live** | n/a (explicit API) | **Yes (API)** | **YES (BIT-EXACT)** | Off | **`0` (`0`)** | **`0` (`+0.00%`)** | **`0` (`+0.00%`)** | Already works: `src/base/ftobjs.c:4061–4074` + `src/truetype/ttgload.c:2666–2667`. |
| **Fontconfig** (`fc-match -v` / `FcFontMatch`) | **Live** | **YES (`False`)** | n/a (provider) | n/a | n/a | — | — | — | Attaches custom `stemdarkening=False` & `opticalcompensation="none"` cleanly to `FcPattern`; consumers ignore them. |
| **Cairo** (`cairo_ft_font_face_create_for_pattern`) — Stock Cairo + Clearstem FT | **Live** | **YES (`False`)** | **NO** | **NO (IGNORED)** | Off (`CAIRO_MACOS_GAMMA=0`) | **`19` (`19`)** (`max Δ=124`) | **`25` (`+29.20%`)** | **`25` (`+29.20%`)** | `cairo-ft-font.c:1777–1918` (`_get_pattern_ft_options`) never queries `opticalcompensation`/`stemdarkening`; `_cairo_ft_unscaled_font_lock_face` (`:756`) never calls `FT_Face_Properties`. |
| **Cairo** — Clearstem Cairo (`1.45,0.90`) + Stock FT (darkening OFF) | **Live** | **YES (`False`)** | **NO** | n/a (FT off) | **ACTIVE (global LUT)** | `0` (`0`) | **`16` (`+9.51%`, `Δ=32`)** | **`16` (`-1.91%`, `Δ=6`)** | `0001-clearstem-polarity-linear-glyph-gamma.patch` (`cairo-image-compositor.c:1159–1240`) gates LUT solely on global env vars, never checking `info->font` / `FcPattern`. |
| **Pango + Cairo** (`pango_cairo_show_layout`) — Stock + Clearstem FT | **Live** | **YES (`False` on `PangoFcFont`)** | **NO** | **NO (IGNORED)** | Off | **`19` (`19`)** (`max Δ=124`) | **`25` (`+29.20%`)** | **`25` (`+29.20%`)** | `pango_fc_font_get_pattern()` retains `stemdarkening=False` intact, then `pangocairo-fcfont.c` forwards `FcPattern` straight to `cairo_ft_font_face_create_for_pattern()`. |
| **GTK4 GSK** (`GskGLRenderer`, real GPU) — Stock GTK4 + Clearstem FT | **Live** | **YES (`False` on `PangoFcFont`)** | **NO** | **NO (IGNORED)** | Off (`CLEARSTEM_GTK_GAMMA=0`) | **`8`* (`8`)** (`max Δ=124`) | **`18` (`+19.77%`)** | **`18` (`+19.77%`)** | `gskgpucachedglyph.c` rasterizes glyph tiles via Pango+Cairo (`CAIRO_OPERATOR_SOURCE`), inheriting Cairo's FT gap. *(\*Exterior overhang clipped to un-darkened Pango `ink_rect`, leaving 8 interior bleed px.)* |
| **GTK4 GSK** (`GskGLRenderer`, real GPU) — Clearstem GTK4 (`1.45,0.90`) + Stock FT | **Live** | **YES (`False` on `PangoFcFont`)** | **NO** | n/a (FT off) | **ACTIVE (`gskgpucolorize.glsl`)** | `0` (`0`) | **`16` (`+10.32%`, `Δ=35`)** | **`16` (`-2.89%`, `Δ=10`)** | `0001-clearstem-gsk-polarity-text-gamma.patch` (`gskgpunodeprocessor.c:2831`) calls `clearstem_compute_shader_params(color, ...)` without inspecting `font` (`PangoFont*`) or `FcPattern`! |
| **GTK4 GSK** (`GskCairoRenderer`) — Stock / Clearstem Cairo | **Live** | **YES (`False` on `PangoFcFont`)** | **NO** | **NO (IGNORED)** | Mirrors Cairo | **`19` (`19`)** / `0` | **`25` (`+29.20%`)** / **`16` (`+9.51%`)** | **`25` (`+29.20%`)** / **`16` (`-1.91%`)** | Identical to Pango+Cairo. |
| **Qt6 6.12.1** (`QFontconfigDatabase` via `QFont("Unbroken")` **and** `addApplicationFont`) | **Live** | **YES (`False`)** | **NO** | **NO (IGNORED)** | Off for TTF (`expectsGammaA8=0`), **ON (`1.7`) for CFF** | **`19` (`19`)** (`rawA8=24`) | **`25` (`+29.20%`)** | **`25` (`+29.20%`)** | `QFontconfigDatabase::setupFontEngine()` never reads `opticalcompensation`/`stemdarkening` or calls `FT_Face_Properties`. Disassembly of `QFontEngineFT::expectsGammaCorrectedBlending()` (`libQt6Gui.so.6`) confirms it returns `stemDarkeningDriver` (`movzbl 0x11f(%rdi),%eax`), which Qt6 queries only on CFF/Type1/autofitter drivers, never checking per-font Fontconfig policy. |
| **Chromium / Skia** (`SkTypeface_Fontations`, Linux Chromium 159+ HEAD) | **Source-verified** | **Dropped at IPC** | **NO** | n/a (skrifa has 0 darkening today) | **ALWAYS ON (`SkMaskGamma 1.2/0.2` on A8 & LCD16!)** | `0` (binary) | **All 16 AA px** (`-1.2%` BoW) | **All 16 AA px** (`+3.7%` WoB, `Δ=17`) | `ui/gfx/font_render_params_linux.cc:227–313` ignores custom FC keys; `@font-face` skips FC per-family rules (`font_custom_platform_data.cc:421`); `SkTypeface_Fontations::onFilterRec()` (`SkTypeface_fontations.cpp:259–279`) omits `rec->ignorePreBlend()` for `kA8_Format`. |
| **Skia Legacy** (`SkFontHost_FreeType` + `SkFontMgr_fontconfig`) | **Source-verified** | **Dropped in `FontIdentity`** | **NO** | **NO (inherits FT)** | LCD16 only (A8 strips preblend) | Inherits FT | Inherits FT | Inherits FT | `SkFontHost_FreeType.cpp` never reads FC `stemdarkening` or calls `FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING)`; `onFilterRec()` (`:861–866`) strips A8 preblend on Linux but still applies `SkMaskGamma` to LCD16. |
| **Skrifa** (`skrifa 0.50.0` + Clearstem prototype) | **Source-verified** | n/a (no FC layer) | **Caller API** | **Yes when `None`** | Owned by host compositor | `0` (`0`) | `0` (`+0.00%`) | `0` (`+0.00%`) | Stateless outline crate; caller (`Skia`, `Parley`/`Vello`, `cosmic-text`) must translate FC policy into `DrawSettings::with_stem_darkening(None)` **and** bypass compositor gamma LUTs. |

*(Full 34-row dataset across both `10` and `20` ppem is saved in [`results/toolkit_propagation_audit.csv`](results/toolkit_propagation_audit.csv).)*

### 4.2 Key Takeaways from the Propagation Audit
1. **Shipping a Fontconfig XML file alone does NOT protect `Unbroken` in any desktop app today.** Even though `fc-match -v Unbroken` and `pango_fc_font_get_pattern()` both confirm `stemdarkening=False` is attached to the resolved `FcPattern`, **Cairo, Pango, GTK4 (`GskGLRenderer` & `GskCairoRenderer`), and Qt6 (`fc` & `appfont`) all produced identical 19-pixel straight-stem bleed (`8` interior clipped bleed in `GskGLRenderer`) and `+29.20%` `o` bloat** at 10 ppem (`37` bleed pixels on `H` and `55` changed pixels on `o` at 20 ppem).
2. **Two separate hooks are missing in every Clearstem-enabled toolkit:**
   - **Rasterizer hook:** Forwarding `FcPattern` policy to `FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING = 0)` (or `skrifa::DrawSettings::with_stem_darkening(None)`).
   - **Compositor hook:** Bypassing per-glyph coverage/gamma LUTs (`cairo-image-compositor.c`, `gskgpunodeprocessor.c` / `gskgpucolorize.glsl`, `QFontEngineFT::expectsGammaCorrectedBlending`, `SkScalerContextRec::ignorePreBlend`) for opted-out fonts.

---

## 5. Curved Antialiased Glyphs & Coverage Correction Audit (`Unbroken-Regular.ttf`)

To prove empirically whether outline-darkening opt-out alone is sufficient for hybrid pixel-aligned fonts, [`curved_glyph_coverage_audit.c`](curved_glyph_coverage_audit.c) renders BOTH:
- **Straight-stem group (9 glyphs):** `H, I, L, T, E, F, n, l, i` *(7 purely rectilinear glyphs with `0` off-curve points + `n` with `10` off-curve arch points / `9` AA px + `i` with `8` off-curve circular tittle points / `5` AA px)*
- **Curved antialiased group (16 glyphs):** `o, e, c, s, a, g, d, b, p, q, 0, 8, O, C, S, Q` *(`12–40` quadratic-Bézier off-curve points per glyph; `235` total AA pixels at 10 ppem, `579` at 20 ppem, `930` at 30 ppem)*

across `10`, `20`, and `30` ppem, BOTH polarities (**BoW** `#000` on `#FFF` and **WoB** `#FFF` on `#000`), and the full 2×2 matrix (`outline_darkening` ∈ `{OFF, ON}` × `coverage_correction` ∈ `{OFF, IEC sRGB ~2.2, CoreText 1.8/0.25, Clearstem OLED 1.45/0.90, Qt6 g=1.7, Chromium/Skia Fontations 1.2/0.2}`) plus `antialias=OFF` (`FT_RENDER_MODE_MONO`).

![Unbroken-Regular.ttf Curved Glyphs vs Straight Stems 2x2 Coverage Audit](results/unbroken_curved_coverage_audit.png)

### 5.1 Aggregate 2×2 Matrix Results on 16 Curved Antialiased Glyphs (`results/curved_glyph_coverage_audit.csv`)

| Mode (`outline_darken`, `coverage_corr`) | 10 ppem BoW: Changed (Bleed) / Max Δ / Mass Δ | 10 ppem WoB: Changed (Bleed) / Max Δ / Mass Δ | 20 ppem BoW: Changed / Max Δ / Mass Δ | 30 ppem BoW: Changed / Max Δ / Mass Δ | 30 ppem WoB: Changed / Max Δ / Mass Δ |
|---|---:|---:|---:|---:|---:|
| **`(OFF, OFF)` Reference** (normal AA preserved) | **`0` (`0`) / `0` / `+0.00%`** | **`0` (`0`) / `0` / `+0.00%`** | **`0` / `0` / `+0.00%`** | **`0` / `0` / `+0.00%`** | **`0` / `0` / `+0.00%`** |
| `(ON, OFF)` Darken Only (Clearstem FT) | `442` (`207`) / `124` / `+29.26%` | `442` (`207`) / `124` / `+29.26%` | `946` / `106` / `+11.91%` | `791` / `10` / `+0.54%` | `791` / `10` / `+0.54%` |
| **`(OFF, ON)` Cov Only: IEC sRGB Linear (~2.2)** | **`235` (`0`) / `66` / `-17.24%`** | **`235` (`0`) / `73` / `+15.63%`** | **`579` / `73` / `-9.42%`** | **`930` / `73` / `-6.51%`** | **`930` / `73` / `+6.15%`** |
| **`(OFF, ON)` Cov Only: Qt6 `gamma=1.7`** | **`235` (`0`) / `44` / `-11.44%`** | **`235` (`0`) / `49` / `+10.68%`** | **`579` / `49` / `-6.27%`** | **`929` / `49` / `-4.35%`** | **`930` / `49` / `+4.13%`** |
| **`(OFF, ON)` Cov Only: CoreText `1.8 / c=0.25`** | **`235` (`0`) / `38` / `-9.63%`** | **`235` (`0`) / `54` / `+11.64%`** | **`579` / `41` / `-5.34%`** | **`929` / `41` / `-3.67%`** | **`930` / `54` / `+4.59%`** |
| **`(OFF, ON)` Cov Only: Clearstem OLED `1.45/0.90`** | **`235` (`0`) / `35` / `+7.59%`** | **`235` (`0`) / `10` / `-2.13%`** | **`578` / `34` / `+4.13%`** | **`930` / `35` / `+2.88%`** | **`925` / `10` / `-0.79%`** |
| **`(OFF, ON)` Cov Only: Chromium/Skia A8 `1.2/0.2`** | **`229` (`0`) / `6` / `-1.20%`** | **`235` (`0`) / `17` / `+3.72%`** | **`354` / `7` / `-0.72%`** | **`635` / `7` / `-0.50%`** | **`926` / `17` / `+1.40%`** |
| `(ON, ON)` Full Clearstem (`FT + OLED 1.45/0.90`) | `441` (`207`) / `155` / `+44.69%` | `442` (`207`) / `114` / `+24.95%` | `937` / `139` / `+19.93%` | `1155` / `44` / `+3.94%` | `1102` / `13` / `-0.35%` |
| `(ON, ON)` Full (`FT + IEC sRGB Linear`) | `440` (`206`) / `81` / `+4.18%` | `441` (`207`) / `185` / `+61.79%` | `945` / `86` / `-0.60%` | `1130` / `75` / `-6.08%` | `1156` / `83` / `+8.12%` |
| **`(AA=OFF)` Monochrome (`FT_RENDER_MODE_MONO`)** | **`235` (`0`) / `130` / `-6.27%`** | **`235` (`0`) / `130` / `-6.27%`** | **`579` / `123` / `+4.33%`** | **`930` / `138` / `-2.27%`** | **`930` / `138` / `-2.27%`** |

### 5.2 Per-Glyph Highlights at `10 ppem` (BoW) — Why Outline Opt-Out Alone Fails

| Glyph | Group (`off_curve`) | Ref AA px | `darken_only` | `cov_only_srgb_linear` (`~2.2`) | `cov_only_clearstem_oled` (`1.45`) | `cov_only_qt6_g17` (`1.7`) | `mono_aa_off` |
|---|---|---:|---:|---:|---:|---:|---:|
| `H, I, L, T, E, F, l` | Pure rectilinear (`0`) | `0` | `10–20 px`, `Δ88–124`, `+28.4%..+36.6%` | **`0 px` (`+0.00%`)** | **`0 px` (`+0.00%`)** | **`0 px` (`+0.00%`)** | **`0 px` (`+0.00%`)** |
| `n` | Straight + arch (`10`) | `9` | `20 px`, `Δ108`, `+33.18%` | `9 px`, `Δ70`, **`-13.21%`** | `9 px`, `Δ35`, `+6.39%` | `9 px`, `Δ46`, `-8.79%` | `9 px`, `Δ71`, `-5.99%` |
| `o` | Curved (`24`) | `16` | `25 px`, `Δ119`, `+29.20%` | `16 px`, `Δ66`, **`-23.89%`** | `16 px`, `Δ35`, **`+10.32%`** | `16 px`, `Δ42`, **`-15.84%`** | `16 px`, `Δ75`, `-8.74%` |
| `8` | Curved (`40`) | `26` | `37 px`, `Δ119`, `+27.89%` | `26 px`, `Δ66`, **`-26.13%`** | `26 px`, `Δ35`, **`+11.54%`** | `26 px`, `Δ43`, **`-17.39%`** | `26 px`, `Δ130`, `-13.33%` |
| `S` | Curved (`36`) | `24` | `37 px`, `Δ121`, `+30.01%` | `24 px`, `Δ66`, **`-28.14%`** | `24 px`, `Δ35`, **`+12.15%`** | `24 px`, `Δ42`, **`-18.66%`** | `24 px`, `Δ75`, `-10.32%` |
| `0` | Curved (`32`) | `24` | `34 px`, `Δ119`, `+30.97%` | `24 px`, `Δ66`, **`-19.89%`** | `24 px`, `Δ35`, **`+10.81%`** | `24 px`, `Δ42`, **`-13.39%`** | `24 px`, `Δ88`, `-13.51%` |
| `s` | Curved (`24`) | `12` | `28 px`, `Δ107`, `+26.66%` | `12 px`, `Δ63`, `-13.64%` | `12 px`, `Δ31`, `+5.03%` | `12 px`, `Δ44`, `-8.97%` | `12 px`, **`Δ123`**, **`+11.76%`** |

### 5.3 Three Empirical Conclusions
1. **Outline-darkening opt-out alone FAILS on Unbroken's curved glyphs whenever coverage correction stays active:** On `H, I, L, T, E, F, l`, `cov_only_*` touches `0` pixels (because every curve fixes binary `0`/`255` endpoints). On all 16 curved glyphs (`o, e, c, s, a, g, d, b, p, q, 0, 8, O, C, S, Q`) — and even `n` and `i` — **100% of intermediate AA pixels are altered** (`235 / 235` at 10 ppem, `579 / 579` at 20 ppem, `930 / 930` at 30 ppem).
2. **At `30 ppem`, coverage correction dominates outline darkening by `12×`:** By 30 ppem (`3.0 px` stems), Clearstem's stem darkening has almost tapered to zero (`max Δ = 10`, `+0.54%`), whereas IEC sRGB coverage correction still hits **`930` curved pixels (`max Δ = 73/255`, `-6.51%` BoW / `+6.15%` WoB)**!
3. **`antialias=OFF` is NOT a valid opt-out for Unbroken:** Monochrome rasterization preserves `H, I, L, T, E, F, l` bit-exactly (`0` changed px), but collapses every curved bowl into harsh 1-bit staircases (`235` changed px at 10 ppem, `max Δ = 130`; `930` changed px at 30 ppem, `max Δ = 138`). Normal grayscale AA must remain preserved.

---

## 6. Standardized Rendering-Policy Property Proposal (`opticalcompensation`)

Because outline stem darkening and compositor coverage correction are a **coupled optical compensation pair**, a narrow boolean `stemdarkening=false` is architecturally insufficient: it controls only the rasterizer half and leaves the compositor half warping curved AA pixels.

### 6.1 Proposed Property Specification (`FC_OPTICAL_COMPENSATION` / `"opticalcompensation"`)

We propose standardizing a Fontconfig string/enum property **`opticalcompensation`** with four orthogonal, unambiguous values (canonical profile: [`fontconfig/65-optical-compensation-policy.conf`](fontconfig/65-optical-compensation-policy.conf); backwards-compatible profile setting both `opticalcompensation=none` and `stemdarkening=false`: [`fontconfig/65-clearstem-pixel-fonts.conf`](fontconfig/65-clearstem-pixel-fonts.conf)):

| Value | High-Level Policy Alias | Outline Stem Darkening | Compositor Coverage / Gamma Compensation | Synthetic Emboldening (`FC_EMBOLDEN`) | Normal Antialiasing (`FC_ANTIALIAS`) | Intended Use Case |
|---|---|---|---|---|---|---|
| **`auto`** *(default)* | **`default`** / **`optical`** | Platform/toolkit default (adaptive) | Platform/toolkit default (gamma-aware or perceptual) | Per `FC_EMBOLDEN` | Per `FC_ANTIALIAS` | Standard scalable vector fonts (Inter, IBM Plex, Noto, GeistMono, Source Serif). |
| **`none`** | **`preserve`** | **OFF** | **OFF** | **OFF** *(unless explicitly forced)* | **PRESERVED** (orthogonal!) | Pixel-aligned fonts (`Unbroken`, `CozetteVector`, `unscii`, `Terminus TTF`), **font-design tools, technical drawing apps, and typography comparison software**. Guarantees bit-exact `(OFF, OFF)` reference rendering with smooth AA bowls intact. |
| **`outline-only`** | *(diagnostic)* | Platform default (ON) | **OFF** | Per `FC_EMBOLDEN` | Per `FC_ANTIALIAS` | Diagnostic A/B testing or compositors already blending in linear framebuffers without extra alpha LUTs. |
| **`coverage-only`** | *(diagnostic)* | **OFF** | Platform default (ON) | Per `FC_EMBOLDEN` | Per `FC_ANTIALIAS` | Pure linear-light vector compositing without outline dilation (e.g. matching upstream `skrifa 0.50.0` + `SkMaskGamma`). |

**Precedence & Backwards Compatibility:**
1. If `opticalcompensation` is present in `FcPattern`, it takes precedence over legacy `stemdarkening`.
2. If `opticalcompensation` is absent and legacy `stemdarkening=false` is present, treat outline darkening as OFF (and log/recommend migrating to `opticalcompensation=none` when compositor coverage compensation is active).
3. `antialias` remains strictly orthogonal: `opticalcompensation=none` MUST NOT disable grayscale antialiasing.

### 6.2 Exact Per-Toolkit Wiring Contract

| Component | Exact File / Hook | Required Behavior for `opticalcompensation` |
|---|---|---|
| **Fontconfig** | `fontconfig/fontconfig.h` + `src/fcobjs.h` | Register `FC_OPTICAL_COMPENSATION` (`"opticalcompensation"`, `FcTypeString`) and symbolic constants (`auto`, `none`, `outline-only`, `coverage-only`). Already works via arbitrary string properties in XML rules today (`fc-match -v` verified). |
| **Cairo** | 1. `src/cairo-ft-font.c`: `_get_pattern_ft_options()` (`:1777`) & `_cairo_ft_unscaled_font_lock_face()` (`:756`)<br>2. `src/cairo-image-compositor.c`: `composite_glyphs()` (`:1159`) | 1. Parse `opticalcompensation` (fallback: `stemdarkening`) into `cairo_ft_options_t` / `cairo_ft_unscaled_font_t` (`disable_outline_darkening`, `disable_coverage_compensation`). On face lock/creation, when `disable_outline_darkening` is set, call `FT_Face_Properties(face, 1, &FT_PARAM_TAG_STEM_DARKENING(0))`.<br>2. In Clearstem's `composite_glyphs()`, expose a flag on `cairo_scaled_font_t` (propagated from `cairo_ft_options_t`) and skip `use_luma_bucket` / `clearstem_apply_glyph_lut()` whenever `disable_coverage_compensation` is set. |
| **Pango** | `pango/pangocairo-fcfont.c` (`pango_cairo_fc_font_create_font_face`) + `pango/pangofc-font.c` | `PangoFcFont` already preserves the full `FcPattern` (verified live!). Ensure `FcPattern` forwarded to `cairo_ft_font_face_create_for_pattern()` retains `opticalcompensation`, and expose a helper (e.g., `pango_fc_font_get_pattern` check) for non-Cairo renderers (GTK4 GSK). |
| **GTK4 (GSK)** | `gsk/gpu/gskgpunodeprocessor.c`: `gsk_gpu_node_processor_add_glyph_node()` (`:2831`) & `clearstem_compute_shader_params()` | Pass `PangoFont *font` into `clearstem_compute_shader_params(font, color, &clearstem_params)`. When `PANGO_IS_FC_FONT(font)`, inspect `pango_fc_font_get_pattern()` for `opticalcompensation` ∈ `{"none", "outline-only"}` (cached once per `PangoFont*`) and emit `graphene_vec4_init(params_out, 0.0f, 1.0f, 0.0f, 0.0f)` so `gskgpucolorize.glsl` bypasses coverage warping while Cairo's FT hook handles `FT_Face_Properties`. |
| **Qt6** | `src/gui/text/unix/qfontconfigdatabase.cpp` (`QFontconfigDatabase::setupFontEngine`) + `src/gui/text/freetype/qfontengine_ft.cpp` (`QFontEngineFT::init`) | Query `FcPatternGetString(match, "opticalcompensation", ...)` (fallback `stemdarkening`). When outline darkening is disabled, call `FT_Face_Properties(face, 1, &FT_PARAM_TAG_STEM_DARKENING(0))`. When coverage compensation is disabled, force `fe->stemDarkeningDriver = false` so `QFontEngineFT::expectsGammaCorrectedBlending()` returns `false` and `QPainter` / `QRasterPaintEngine` bypasses the `QColorTrcLut(1.7)` alpha-gamma blend. |
| **Chromium / Skia** | 1. `ui/gfx/font_render_params.h` & `ui/gfx/font_render_params_linux.cc` (`QueryFontconfig`, `:227–313`)<br>2. `components/services/font/public/mojom/font_service.mojom` + `WebFontRenderStyle`<br>3. `skia/src/ports/SkTypeface_fontations.cpp` (`onFilterRec`, `:259`) & `SkFontHost_FreeType.cpp` (`onFilterRec`, `:861`) | 1. Read `opticalcompensation` in `QueryFontconfig()` and carry an enum field across `FontRenderParams` / `WebFontRenderStyle` → `SkFont` / `SkScalerContextRec` flags.<br>2. When `none` or `outline-only`, call `rec->ignorePreBlend()` in `SkTypeface_Fontations::onFilterRec()` (fixing the unconditional Linux A8 `SkMaskGamma(1.2, 0.2)` warp!) and `SkTypeface_FreeType::onFilterRec()`.<br>3. When `none` or `coverage-only`, pass `None` to `skrifa::DrawSettings::with_stem_darkening()` (or `FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING = 0)` in `SkFontHost_FreeType`). *(Note: `@font-face` web fonts bypass Fontconfig per-family rules in Blink today and would require CSS/font-descriptor or font-level metadata for web pixel fonts.)* |
| **Skrifa** | `skrifa::outline::DrawSettings` (`with_stem_darkening(Option<StemDarkening>)`) | Keep `None` as the zero-overhead default; caller translates `opticalcompensation` into `None` (`none` / `coverage-only`) vs `Some(...)` (`auto` / `outline-only`) and coordinates compositor gamma bypass externally. |

### 6.3 Comparison: macOS 3-Level Control vs Linux/Clearstem Architecture

| Control Level | macOS (CoreText / Quartz) | Linux + Clearstem Target Architecture |
|---|---|---|
| **System-wide** | `defaults -currentHost write -g AppleFontSmoothing -int 0` (blunt hammer: degrades *every* normal UI font across the OS just to fix one pixel font!) | `FREETYPE_PROPERTIES="truetype:no-stem-darkening=0 ..."` + opt-in compositor gamma (`CLEARSTEM_MODE`), **without** forcing users to degrade normal fonts globally |
| **Per-application / per-context** | `CGContextSetShouldSmoothFonts(ctx, false)` (each app must expose a custom toggle) | Per-face `FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING)` + `skrifa::DrawSettings::with_stem_darkening(None)` + per-font compositor LUT bypass |
| **Per-font policy** | *None* (macOS provides no per-family smoothing exclusion table) | **Fontconfig `65-optical-compensation-policy.conf`** (`opticalcompensation=none` per family) — disables BOTH outline darkening AND coverage compensation *only* for Unbroken / pixel fonts while preserving normal AA and keeping Inter/GeistMono/Source Serif compensated *(pending toolkit wiring in §6.2)* |
| **Font-file metadata** | *None* (no OpenType bit disables CoreText font smoothing) | **No proprietary Clearstem SFNT table** + optional **conservative geometry guard** (subject to held-out validation) + standards-track OpenType discussion (`gasp` v2 / `meta` `pxgd`) |

### 6.4 Why Clearstem Avoids a Proprietary SFNT Table — & Standards-Track Path
- **Why NOT invent a Clearstem-specific SFNT table (e.g. `CLST`):** Existing pixel-aligned fonts (`Unbroken`, `Unscii`, `Cozette`, `Terminus TTF`) already ship without custom tables; font compilers strip unrecognized private tables; and pixel alignment is **size-dependent** (`Unbroken-Regular` is pixel-aligned at `10/20/30 ppem`, *not* `13 ppem`).
- **OpenType Spec Discussion (long-term, standards-track):** Unbroken sets `gasp = [(65535, 0x000F)]`, identical to normal modern TTFs. If type designers ever want explicit font-level declaration (especially for `@font-face` web fonts that bypass Fontconfig), propose a **`gasp` v2 flag** (e.g. `GASP_NO_OPTICAL_COMPENSATION = 0x0010` per `rangeMaxPPEM`) or a **`meta` table tag** (`pxgd` declaring native pixel-grid ppems) through the OpenType / MPEG OFF working group — *only* as a standards-track supplement to Fontconfig `opticalcompensation`, never as a Clearstem-proprietary extension.

---

## 7. Reproducing Everything

```bash
cd research/pixel-aligned-fonts

# 1. Generate deterministic offline synthetic 6x10 and 12x20 Retina TTF fixtures
python3 generate_pixel_grid_ttf.py

# 2. Download & SHA-256-verify Erik's Unbroken Font (OFL-1.1) into gitignored .fonts/
python3 fetch_fonts.py

# 3. Build & run the conservative detector sweep across pixel fonts + 69-face corpus
gcc -O2 -Wall -Wextra -DPIXEL_ALIGNED_DETECTOR_MAIN pixel_aligned_detector.c \
    $(pkg-config --cflags freetype2) -L../../../clearstem-v2-work/ft-build -lfreetype -lm \
    -o pixel_aligned_detector
env -u CLEARSTEM_DARKEN -u FREETYPE_MACOS_DARKEN -u CLEARSTEM_FT_GAMMA -u FREETYPE_MACOS_GAMMA \
    FREETYPE_PROPERTIES="" LD_LIBRARY_PATH=../../../clearstem-v2-work/ft-build \
    ./pixel_aligned_detector

# 4. Build & run the bit-exact FreeType regression & bleed audit suite (49 assertions)
gcc -O2 -Wall -Wextra pixel_aligned_regression_test.c pixel_aligned_detector.c \
    $(pkg-config --cflags freetype2) -L../../../clearstem-v2-work/ft-build -lfreetype -lm \
    -o pixel_aligned_regression_test
env -u CLEARSTEM_DARKEN -u FREETYPE_MACOS_DARKEN -u CLEARSTEM_FT_GAMMA -u FREETYPE_MACOS_GAMMA \
    FREETYPE_PROPERTIES="" LD_LIBRARY_PATH=../../../clearstem-v2-work/ft-build \
    ./pixel_aligned_regression_test
CAIRO_MACOS_GAMMA=0 CLEARSTEM_CAIRO_GAMMA=0 python3 render_comparison.py

# 5. Build & run the End-to-End Toolkit Propagation Audit (Fontconfig/FT/Cairo/Pango/GTK4/Qt6)
gcc -O2 -Wall -Wextra probe_ft_cairo_pango_gtk4.c \
    $(pkg-config --cflags gtk4 pangocairo pangoft2 cairo-fc fontconfig freetype2) \
    -L../../../clearstem-v2-work/ft-build \
    $(pkg-config --libs gtk4 pangocairo pangoft2 cairo-fc fontconfig freetype2) \
    -o probe_ft_cairo_pango_gtk4
QT_VER=$(pkg-config --modversion Qt6Gui)
g++ -O2 -std=c++17 -Wall -Wextra -fPIC probe_qt6_fc.cpp \
    $(pkg-config --cflags Qt6Gui Qt6Core fontconfig freetype2) \
    -I/usr/include/qt6/QtGui/$QT_VER -I/usr/include/qt6/QtGui/$QT_VER/QtGui \
    -I/usr/include/qt6/QtCore/$QT_VER -I/usr/include/qt6/QtCore/$QT_VER/QtCore \
    -L../../../clearstem-v2-work/ft-build \
    $(pkg-config --libs Qt6Gui Qt6Core fontconfig freetype2) \
    -o probe_qt6_fc
python3 run_toolkit_propagation_audit.py

# 6. Build & run the Curved Antialiased Glyphs + Coverage Correction Audit (2x2 + Mono)
gcc -O2 -Wall -Wextra curved_glyph_coverage_audit.c \
    $(pkg-config --cflags freetype2) -L../../../clearstem-v2-work/ft-build -lfreetype -lm \
    -o curved_glyph_coverage_audit
env -u CLEARSTEM_DARKEN -u FREETYPE_MACOS_DARKEN -u CLEARSTEM_FT_GAMMA -u FREETYPE_MACOS_GAMMA \
    FREETYPE_PROPERTIES="" LD_LIBRARY_PATH=../../../clearstem-v2-work/ft-build \
    ./curved_glyph_coverage_audit
CAIRO_MACOS_GAMMA=0 CLEARSTEM_CAIRO_GAMMA=0 python3 render_curved_coverage_audit.py
```

### Files in This Directory
- [`fetch_fonts.py`](fetch_fonts.py) — Downloads & SHA-256-verifies Unbroken Font (OFL-1.1) into gitignored `.fonts/`.
- [`generate_pixel_grid_ttf.py`](generate_pixel_grid_ttf.py) — Pure-Python deterministic generator for `fixtures/SyntheticPixel6x10.ttf` and `fixtures/SyntheticPixel12x20Retina.ttf`.
- [`pixel_aligned_detector.h`](pixel_aligned_detector.h) / [`pixel_aligned_detector.c`](pixel_aligned_detector.c) — Two-tier conservative pixel-aligned outline detector + 69-face corpus sweep CLI.
- [`pixel_aligned_regression_test.c`](pixel_aligned_regression_test.c) — Bit-exact FreeType regression test suite (49 assertions).
- [`probe_ft_cairo_pango_gtk4.c`](probe_ft_cairo_pango_gtk4.c) — Live Fontconfig / FreeType / Cairo / Pango / GTK4 GSK propagation probe.
- [`probe_qt6_fc.cpp`](probe_qt6_fc.cpp) — Live headless Qt6 (`QFontconfigDatabase` / `QFontEngineFT` / `QPainter`) propagation probe.
- [`run_toolkit_propagation_audit.py`](run_toolkit_propagation_audit.py) — Isolated subprocess orchestrator writing `results/toolkit_propagation_audit.csv`.
- [`curved_glyph_coverage_audit.c`](curved_glyph_coverage_audit.c) — Full 2×2 (+ `antialias=OFF`) straight-vs-curved glyph coverage audit on `Unbroken-Regular.ttf`.
- [`render_comparison.py`](render_comparison.py) — `pycairo` generator for `results/pixel_aligned_comparison.png`.
- [`render_curved_coverage_audit.py`](render_curved_coverage_audit.py) — `pycairo` generator for `results/unbroken_curved_coverage_audit.png`.
- [`fontconfig/65-optical-compensation-policy.conf`](fontconfig/65-optical-compensation-policy.conf) — Canonical standardized `opticalcompensation=none` Fontconfig policy profile.
- [`fontconfig/65-clearstem-pixel-fonts.conf`](fontconfig/65-clearstem-pixel-fonts.conf) — Backwards-compatible Fontconfig profile setting both `opticalcompensation=none` and `stemdarkening=false`.
- [`results/toolkit_propagation_audit.csv`](results/toolkit_propagation_audit.csv) — End-to-end toolkit propagation measurements & source-verified audit rows.
- [`results/curved_glyph_coverage_audit.csv`](results/curved_glyph_coverage_audit.csv) — Per-glyph 10/20/30 ppem BoW/WoB 2×2 coverage correction measurements (`1,800` rows).
- [`results/unbroken_curved_coverage_audit.png`](results/unbroken_curved_coverage_audit.png) — 13× zoomed BoW & WoB visual proof across the 2×2 matrix + monochrome.
- [`results/pixel_aligned_audit.csv`](results/pixel_aligned_audit.csv) — Structured FreeType regression & bleed measurements.
- [`results/detector_corpus_sweep.csv`](results/detector_corpus_sweep.csv) — Full 8–32 ppem sweep across pixel fonts + all 69 normal corpus faces + 2 extra mono faces.
- [`results/pixel_aligned_comparison.png`](results/pixel_aligned_comparison.png) — 16× zoomed side-by-side visual proof of stem darkening bleed.
