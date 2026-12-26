# Pixel-Aligned Outline Fonts & Bit-Exact Preservation for Clearstem

**Research case study inspired by Erik's [Unbroken Font](https://unbroken.se/font)**

Scalable outline stem darkening solves gamma-induced thinning on standard vector typefaces (Inter, IBM Plex, Noto, GeistMono, Source Serif), where arbitrary stem coordinates land across fractional pixel boundaries. **Pixel-aligned outline fonts** are the opposite design contract: their authors place TrueType (`glyf`) stem edges on **exact integer pixel boundaries** at target `ppem` sizes (`1.00 px` or `2.00 px` stems) so that unhinted rasterization produces razor-sharp edges with zero subpixel spill.

When stem darkening runs unguarded on such a font, outward contour emboldening (`FT_Outline_EmboldenXY`) expands a `1.00 px` stem to `1.281 px` (`+18/64 px`), smearing gray coverage haze into adjacent empty pixel columns — the exact failure mode that forces macOS users of Unbroken Font to globally disable font smoothing (`defaults -currentHost write -g AppleFontSmoothing -int 0`).

### Bit-Exact Preservation Requirement & Control Hierarchy

The hard correctness bar for pixel-aligned fonts at their intended rasterization sizes is **bit-exact preservation (`0` differing pixels / `0` differing bytes / `0` adjacent-pixel bleed vs unmodified stock FreeType)**.

Clearstem satisfies this through a clear, deterministic control hierarchy:
1. **Primary, reliable mechanism — Explicit per-font / per-face override:** Per-font Fontconfig exclusion rules (`stemdarkening=false`) translated into FreeType's standard `FT_Face_Properties(face, 1, &FT_PARAM_TAG_STEM_DARKENING(0))` (and `DrawSettings::with_stem_darkening(None)` in `skrifa`), alongside Clearstem's existing bit-exact bypasses for embedded bitmap strikes (`EBDT`/`CBDT`/`sbix`) and monochrome rendering (`FT_LOAD_TARGET_MONO` / `FT_RENDER_MODE_MONO`). Explicit opt-out is deterministic, zero-surprise, and unconditionally guarantees `0` differing pixels.
2. **Optional convenience only — Conservative geometric outline detector (`pixel_aligned_detector.c`):** A geometry-based pre-check that identifies strict pixel-grid and pixel-aligned-stem outlines at their exact integer grid `ppem`. **No geometric heuristic establishes designer intent**, and although this prototype achieved `0 / 69` false positives on the local 69-face corpus (`8–32 ppem`), **held-out validation on a broader set of unseen fonts is required** before treating automatic detection as anything more than an optional convenience alongside explicit per-font opt-out.

This directory contains a self-contained audit, deterministic offline fixtures, the optional two-tier geometry detector, a bit-exact C regression suite, a 69-face corpus false-positive sweep, and Fontconfig + upstream opt-out architecture — without modifying Clearstem's frozen core implementation.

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

- **Crucial empirical finding:** Real `Unbroken` outlines are **not** purely stair-stepped polygons. While rectangular glyphs (`H`, `I`, `E`, `L`, `F`, `T`) are 100% on-curve H/V integer polygons, curved glyphs (`o`, `e`, `a`, `0`, `A`) intentionally contain **smooth quadratic Bezier corners** (`687` off-curve points across A–Z a–z 0–9) **paired with 100%-exact integer-pixel vertical and horizontal stem edges**. Any detector that checked *only* `off_curve == 0` would miss Unbroken Font completely!
- **macOS font smoothing note:** `unbroken.se/font` explicitly warns: *"Font smoothing on macOS makes it impossible to render a pixel-perfect font. It blurs the sharp edges that the entire design depends on."* and instructs users to run `defaults -currentHost write -g AppleFontSmoothing -int 0`.

### 1.2 Local System Inventory & Deterministic Offline Fixtures
- Scanning `fc-list` on this Linux host shows **0 installed bitmap/pixel-outline fonts** (no Terminus/Cozette/Unscii/Gohu/BDF/PCF/OTB installed) and **1 embedded bitmap-strike font**: `/usr/share/fonts/noto/NotoColorEmoji.ttf` (`CBDT`/`CBLC` strike at 109 px).
- To guarantee deterministic offline regression testing with zero external dependencies, [`generate_pixel_grid_ttf.py`](generate_pixel_grid_ttf.py) (pure Python stdlib) builds two public-domain TrueType outline fixtures matching Unbroken's exact metrics (`upem=1000`, `asc=800`, `desc=-200`, `advance=600`, 82 glyphs):
  - `fixtures/SyntheticPixel6x10.ttf` — 100 FUnits/px, 100% on-curve, 100% H/V CW-outer/CCW-hole contours, exact 6×10 pixel grid at 10/20/30 ppem.
  - `fixtures/SyntheticPixel12x20Retina.ttf` — 50 FUnits/px, 100% on-curve, 100% H/V with genuine 1px Retina inner diagonal fillets so its true design grid is 20 cells/em (exact at 20 ppem only, off-grid at 10 ppem).

---

## 2. Source-Verified Audit of Existing Clearstem Preservation Paths

Every preservation path below was verified directly in source and confirmed empirically by [`pixel_aligned_regression_test.c`](pixel_aligned_regression_test.c):

| Rendering Path / Override | Source Location (Exact Lines) | Behavior with Clearstem Active | Measured Result (`pixel_aligned_audit.csv`) |
|---|---|---|---|
| **Embedded bitmap strikes (`EBDT`/`CBDT`/`sbix`)** | FreeType `src/truetype/ttgload.c:2725–2793` (`load_sbit_image` returns via `goto Exit` before `load_truetype_glyph` / `tt_apply_stem_darkening` at `:3029`), plus guard `glyph->format != FT_GLYPH_FORMAT_OUTLINE` at `:2652` and `FT_HAS_COLOR(&face->root)` / `FT_LOAD_COLOR` at `:2655–2657`. Skrifa: `skrifa-stem-darkening-prototype.patch:104–116` (`should_skip_darkening` checks `COLR`, `CBDT`, `sbix`). | **Bypassed completely** (`TT_Load_Glyph` exits early; `ftsmooth` never rasterizes an already-bitmap slot). | `NotoColorEmoji.ttf` (CBDT @ 109 px, 20 glyphs): **0 differing bytes (BIT-EXACT)** |
| **Monochrome rendering (`FT_LOAD_TARGET_MONO` / `FT_LOAD_MONOCHROME` / `FT_RENDER_MODE_MONO`)** | FreeType `src/truetype/ttgload.c:2654–2656` (`load_flags & FT_LOAD_MONOCHROME` or `FT_LOAD_TARGET_MODE(load_flags) == FT_RENDER_MODE_MONO` returns immediately). Gamma LUT in `src/smooth/ftsmooth.c:852` gates on `bitmap->pixel_mode == FT_PIXEL_MODE_GRAY`. Cairo patch `0001-clearstem-polarity-linear-glyph-gamma.patch:291` skips `format != CAIRO_FORMAT_A8`. | **Bypassed completely** even with `truetype:no-stem-darkening=0` set globally. | All 12 tested fonts (75 ASCII glyphs each): **0 differing bytes (BIT-EXACT)** |
| **Per-face `FT_PARAM_TAG_STEM_DARKENING = 0`** | FreeType `src/base/ftobjs.c:4061–4074` (`FT_Face_Properties` writes `face->internal->no_stem_darkening = TRUE` when `*(FT_Bool*)data == FALSE`). Clearstem `src/truetype/ttgload.c:2666–2667` checks `if (face->root.internal->no_stem_darkening > 0) return;` with highest precedence (above driver properties and `CLEARSTEM_DARKEN`). | **Bypassed completely** for that `FT_Face` while other faces keep darkening. | All 12 tested fonts (75 ASCII glyphs each): **0 differing bytes, 0 bleed pixels (BIT-EXACT)** |
| **Compositor coverage LUT endpoints (`0` and `255`)** | Cairo `0001-clearstem-polarity-linear-glyph-gamma.patch:222–223` (`lut[b][0] = 0; lut[b][255] = 255`), FreeType `ftsmooth.c:187–188`, Rust `rust/clearstem/src/mode.rs:124–129` (`alpha <= 0 -> 0`, `alpha >= 1 -> 1`). | Pure binary `0`/`255` pixel-grid outlines pass through Cairo/GTK4/Rust compositing bit-for-bit untouched once stem darkening is skipped. | Verified by inspection (intermediate gray `1..254` only exists when AA or stem darkening creates it). |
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

> **Scope & Limitations:** Explicit per-font override (Fontconfig exclusion + `FT_PARAM_TAG_STEM_DARKENING = 0`) is the **primary, reliable mechanism** for guaranteeing bit-exact preservation (`0` differing pixels). The geometric detector below is evaluated strictly as an **optional convenience** for out-of-the-box ergonomics when no Fontconfig rule has been installed. A geometric check inspects outline coordinates rather than designer intent, and while it achieves `0 / 69` false positives on the local corpus below, **held-out validation on unseen fonts** (including geometric display faces, technical CAD/stencil fonts, and additional pixel/bitmap-derived families) is required before enabling any automatic heuristic by default.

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

## 4. Fontconfig, macOS Comparison & Upstream Opt-Out Architecture

### 4.1 Ready-to-Use Fontconfig Per-Font Exclusion Rules
See [`fontconfig/65-clearstem-pixel-fonts.conf`](fontconfig/65-clearstem-pixel-fonts.conf) (placed after `60-clearstem.conf` in `~/.config/fontconfig/conf.d/`).

1. **Shared Fontconfig property (`stemdarkening` boolean):**
   ```xml
   <match target="font">
     <test name="family" qual="any" compare="eq"><string>Unbroken</string></test>
     <edit name="stemdarkening" mode="assign"><bool>false</bool></edit>
     <edit name="hinting" mode="assign"><bool>false</bool></edit>
     <edit name="hintstyle" mode="assign"><const>hintnone</const></edit>
   </match>
   ```
   Toolkits that already translate `FcPattern` into FreeType `FT_Face` setup — **Cairo (`cairo-ft-font.c`)**, **Pango (`pangoft2` / `pangocairo`)**, **Qt (`QFontEngineFT`)**, **Chromium/Skia (`SkFontHost_FreeType`)**, and **Alacritty (`crossfont`)** — only need ~8 lines to query `FcPatternGetBool(pattern, "stemdarkening", 0, &sd)` and call:
   ```c
   if (FcPatternGetBool(pattern, "stemdarkening", 0, &sd) == FcResultMatch && !sd) {
       FT_Bool darken = FALSE;
       FT_Parameter param = { FT_PARAM_TAG_STEM_DARKENING, &darken };
       FT_Face_Properties(face, 1, &param);
   }
   ```
   This works uniformly for **CFF, Type 1, autofitter, AND Clearstem TrueType** because `FT_PARAM_TAG_STEM_DARKENING` is already FreeType's standard per-face API (`src/base/ftobjs.c:4061`).
2. **Immediate zero-code workaround for strict binary pixel fonts (`Class A`):**
   Setting `<edit name="antialias" mode="assign"><bool>false</bool></edit>` routes through `FT_LOAD_TARGET_MONO` / `FT_RENDER_MODE_MONO`, which Clearstem already preserves bit-exactly today (0 differing bytes). *(Avoid this on Unbroken Font if you want to keep its anti-aliased rounded bowls; use `stemdarkening=false` or the geometry detector instead.)*

### 4.2 Comparison: macOS 3-Level Control vs Linux/Clearstem

| Control Level | macOS (CoreText / Quartz) | Linux + Clearstem Architecture |
|---|---|---|
| **System-wide** | `defaults -currentHost write -g AppleFontSmoothing -int 0` (blunt hammer: degrades *every* normal UI font across the OS just to fix one pixel font!) | `FREETYPE_PROPERTIES="truetype:no-stem-darkening=0 ..."` (global opt-in), **without** forcing users to degrade normal fonts globally |
| **Per-application / per-context** | `CGContextSetShouldSmoothFonts(ctx, false)` (each app like Alacritty/VS Code fork must expose a custom toggle) | Per-face `FT_Face_Properties(face, 1, &FT_PARAM_TAG_STEM_DARKENING)` (already wired in Clearstem FreeType) + `DrawSettings::with_stem_darkening(None)` (in `skrifa`) |
| **Per-font policy** | *None* (macOS provides no per-family smoothing exclusion table) | **Fontconfig `65-clearstem-pixel-fonts.conf`** (`stemdarkening=false` per family) — disables darkening *only* for Unbroken / pixel fonts while keeping Inter/GeistMono/Source Serif darkened |
| **Font-file metadata** | *None* (no OpenType bit disables CoreText font smoothing) | **No proprietary Clearstem SFNT table** + **conservative geometry guard** (automatically protects pixel-aligned outlines at their exact integer grid `ppem` with 0/69 false positives) |

### 4.3 Why Clearstem Avoids a Proprietary SFNT Table — & Upstream Proposal

**Why NOT invent a Clearstem-specific SFNT table (e.g. `CLST`):**
- Existing pixel-aligned fonts (`Unbroken`, `Unscii`, `Cozette`, `Terminus TTF`, retro pixel fonts) already ship in the wild without custom tables and would remain broken.
- Font compilers (`fontmake`, `FontForge`, `Glyphs`) strip or ignore unrecognized private tables, fragmenting the OpenType ecosystem.
- Pixel alignment is **size-dependent** (`Unbroken-Regular` is pixel-aligned at `10/20/30 ppem`, *not* at `13 ppem`), whereas a static boolean font flag cannot express multi-ppem integer grid alignment without duplicating grid metadata already encoded in the outline coordinates themselves.

**Concrete Upstream Proposal (FreeType + Fontations + Fontconfig + OpenType):**
1. **Primary mechanism — Fontconfig + Toolkit wiring (short-term, ecosystem-wide):** Standardize a boolean `FC_STEM_DARKENING` (`"stemdarkening"`) pattern element in Fontconfig (`fontconfig.h`) so Cairo, Pango, Qt, Skia, and `crossfont` forward explicit per-font opt-outs directly to `FT_Face_Properties(FT_PARAM_TAG_STEM_DARKENING)` and `skrifa::DrawSettings::with_stem_darkening(None)`. This gives users, distros, and font packages a reliable, deterministic, bit-exact (`0` differing pixels) opt-out today.
2. **Optional convenience — Conservative geometry pre-check (opt-in, subject to held-out validation):** FreeType wrappers or renderers may optionally offer an opt-in geometry pre-check (the two-tier check evaluated here: `hv_aligned_ratio >= 0.98`, `advances == 100% integer`, `design_grid_per_em <= 32`, `ppem % design_grid_per_em == 0`, cached once per `(face, ppem)` in ~50 µs) as a convenience fallback when no explicit Fontconfig rule is present. Because no heuristic establishes designer intent, explicit per-face/Fontconfig settings must always take precedence, and held-out validation on unseen fonts beyond the 69-face local corpus is required before considering it for default-on use.
3. **OpenType Spec Discussion (long-term, standards-track):** Rather than overloading `gasp` (whose `GASP_SYMMETRIC_SMOOTHING` / `GASP_DOGRAY` bits control ClearType/grayscale grid-fitting — note Unbroken sets `gasp = [(65535, 0x000F)]`, identical to normal modern TTFs!) or `OS/2` (`fsSelection` has no rendering-intent bits), if type designers ever want explicit font-level declaration, propose a **`gasp` v2 flag** (e.g. `GASP_NO_STEM_DARKENING = 0x0010` per `rangeMaxPPEM`) or a **`meta` table tag** (e.g. `pxgd` declaring native design grid ppems) through the OpenType / MPEG OFF working group — *only* as a standards-track supplement to explicit Fontconfig + `FT_Face_Properties` control, never as a Clearstem-proprietary extension.

---

## 5. Reproducing Everything

```bash
cd research/pixel-aligned-fonts

# 1. Generate deterministic offline synthetic 6x10 and 12x20 Retina TTF fixtures
python3 generate_pixel_grid_ttf.py

# 2. (Optional) Download & SHA-256-verify Erik's Unbroken Font (OFL-1.1) into .fonts/
python3 fetch_fonts.py

# 3. Build & run the conservative detector sweep across pixel fonts + 69-face corpus
gcc -O2 -Wall -Wextra -DPIXEL_ALIGNED_DETECTOR_MAIN pixel_aligned_detector.c \
    $(pkg-config --cflags freetype2) -L../../../clearstem-v2-work/ft-build -lfreetype -lm \
    -o pixel_aligned_detector
env -u CLEARSTEM_DARKEN -u FREETYPE_MACOS_DARKEN -u CLEARSTEM_FT_GAMMA -u FREETYPE_MACOS_GAMMA \
    FREETYPE_PROPERTIES="" LD_LIBRARY_PATH=../../../clearstem-v2-work/ft-build \
    ./pixel_aligned_detector

# 4. Build & run the bit-exact regression & bleed audit suite
gcc -O2 -Wall -Wextra pixel_aligned_regression_test.c pixel_aligned_detector.c \
    $(pkg-config --cflags freetype2) -L../../../clearstem-v2-work/ft-build -lfreetype -lm \
    -o pixel_aligned_regression_test
env -u CLEARSTEM_DARKEN -u FREETYPE_MACOS_DARKEN -u CLEARSTEM_FT_GAMMA -u FREETYPE_MACOS_GAMMA \
    FREETYPE_PROPERTIES="" LD_LIBRARY_PATH=../../../clearstem-v2-work/ft-build \
    ./pixel_aligned_regression_test

# 5. Render 16x zoomed pixel-grid comparison PNG
python3 render_comparison.py
```

### Files in This Directory
- [`fetch_fonts.py`](fetch_fonts.py) — Downloads & SHA-256-verifies Unbroken Font (OFL-1.1) into gitignored `.fonts/`.
- [`generate_pixel_grid_ttf.py`](generate_pixel_grid_ttf.py) — Pure-Python deterministic generator for `fixtures/SyntheticPixel6x10.ttf` and `fixtures/SyntheticPixel12x20Retina.ttf`.
- [`pixel_aligned_detector.h`](pixel_aligned_detector.h) / [`pixel_aligned_detector.c`](pixel_aligned_detector.c) — Two-tier conservative pixel-aligned outline detector + 69-face corpus sweep CLI.
- [`pixel_aligned_regression_test.c`](pixel_aligned_regression_test.c) — Bit-exact regression test suite (49 assertions across per-face override, monochrome, embedded CBDT bitmap, detector gating, and unguarded bleed quantification).
- [`render_comparison.py`](render_comparison.py) — `pycairo` generator for `results/pixel_aligned_comparison.png`.
- [`fontconfig/65-clearstem-pixel-fonts.conf`](fontconfig/65-clearstem-pixel-fonts.conf) — Ready-to-use Fontconfig per-font exclusion profile.
- [`results/pixel_aligned_audit.csv`](results/pixel_aligned_audit.csv) — Structured regression & bleed measurements.
- [`results/detector_corpus_sweep.csv`](results/detector_corpus_sweep.csv) — Full 8–32 ppem sweep across pixel fonts + all 69 normal corpus faces + 2 extra mono faces.
- [`results/pixel_aligned_comparison.png`](results/pixel_aligned_comparison.png) — 16× zoomed side-by-side visual proof.
