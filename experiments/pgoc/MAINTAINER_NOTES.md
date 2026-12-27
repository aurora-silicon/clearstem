# Maintainer & Desktop Evaluation Notes: Unified Automatic Font Smoothing (Experimental)

> **Status:** Experimental integration on Draft PR #15 (`experiment/pgoc-optical-compensation`).
> Shipping defaults (`coretext`) are **not** changed; all shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) are preserved; no toolkit/compositor patches are introduced in this PR; no external upstream submissions have been opened.

---

## 1. Unified Automatic Enhancement Architecture & macOS Mechanism Verification

### 1.1 Independent Verification of the macOS Smoothing Mechanism Archive

We directly verified the complete macOS smoothing mechanism archive (`Archive.zip`: `source/fit.py`, `source/transfer.py`, `source/shapes.py`, `source/reference.py`, `source/render.m`, all 15 CSVs, raw `.npz` alpha masks across 1,728 synthetic glyphs, 20 native-resolution macOS reference samples with 8/8 exact SHA-256 font matches on Linux, and the visual gallery):

1. **Why `fit.py`'s local coverage predictor (`6.44` RMSE) beat symmetric outline expansion (`12.15` RMSE):** Direct alpha-mask inspection (`ttf12/20/32/48.npz`) revealed two conflated effects:
   - *Asymmetric vertical baseline pinning (undesirable centroid drift):* On `bar100 @ 20 ppem`, Apple expands horizontally symmetrically (`+0.114 / +0.114 px`) but vertically **strictly upward** (`+0.231 px` top, `0.000 px` bottom), shifting every glyph's vertical centroid upward by `dy ≈ -0.0058 × ppem` (`-0.071, -0.115, -0.186, -0.280 px` at `12/20/32/48 ppem`). Simply shifting symmetric outline expansion upward drops its RMSE from `12.15 → 8.02`.
   - *Genuine local edge-contrast concentration (desirable):* `fit.py`'s dominant feature across all sizes (`+0.352 → +0.723`) is the symmetric concave curvature `c(1 − c)`, which firms antialiased outer edges and raises edge concentration `E = Σα² / Σα` (`+0.027..+0.038` on light UI/serif text).
2. **Apple's `samples/*.png` compositing & dark-mode over-bloom:** Direct blend-space verification confirms Apple's reference PNGs composited in **encoded sRGB** (`blendMAE = 0.33–0.66/255` vs `34–43/255` linear), while still applying Apple's 5-bucket linear-Y thickening (`+0.235 → +0.602 px` at 20 ppem) — compounding sRGB white-on-dark optical bloom (`ui-dark 1.354×`, `thin-dark 1.728×`, `japanese-dark 1.463×` blurring `憂鬱`).
3. **Why Apple's fitted regression model must NOT be shipped directly:** Beyond training-size specificity, Apple's own `apple_on` masks lose `38/324` closed counters, seal `40/326` open apertures, bloat hairlines by `+53.5%` and detached dots by `+49.4%`, add `+13.30%` ink at `48 ppem`, and shift vertical centroids by `0.168 px`.

### 1.2 Geometry-Only vs. Spatial-Coverage-Only vs. Unified Automatic Enhancement

Evaluated head-to-head against ground-truth `apple_on` across **1,728 synthetic glyphs** (`test.ttf` + `test.otf` × `12/20/32/48 ppem` × 8 subpixel phases), **all 20 aligned native-resolution macOS reference samples**, and **6 unseen real fonts** (native 1× visual comparison sheets in [`results/snapshots/`](results/snapshots/)):

| Candidate | Holes Lost (↓) | Gaps Sealed (↓) | Hairline% (↓) | MainStem% | DotInk% (↓) | 48ppem% (↓) | `\|dy\|` px (↓) | Light Ink / `E` | Dark Ink | Thin Ink | Grid Ink / `E` | Pad |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Stock Linux (OFF) | `0/309` | `0/318` | `0.0%` | `0.0%` | `0.0%` | `0.00%` | `0.0000` | `1.000× / 0.768` | `1.000×` | `1.000×` | `1.000× / 1.000` | `0` |
| Apple `apple_on` (macOS GT) | `38/324` | `40/326` | `+53.5%` | `+6.5%` | `+49.4%` | `+13.30%` | `0.1682` | `1.201× / 0.802` | `1.391×` | `1.525×` | `1.000× / 1.000` | — |
| Legacy `coretext` v2 | `56/309` | `62/318` | `+89.7%` | `+10.8%` | `+90.0%` | `+10.43%` | `0.0367` | `1.219× / 0.802` | `1.219×` | `1.398×` | `1.064× / 0.946` | `0` |
| Spatial-Only 3×3 (unconstrained) | `32/309` | `33/318` | `+41.3%` | `+10.9%` | `+51.0%` | `+7.33%` | `0.0170` | `1.201× / 0.779` | `1.201×` | `1.370×` | `1.162× / 0.874` | `1 px` |
| Spatial-Only 3×3 (valley-guarded) | `4/309` | `7/318` | `+41.3%` | `+10.8%` | `+51.0%` | `+7.33%` | `0.0170` | `1.199× / 0.779` | `1.199×` | `1.366×` | `1.155× / 0.876` | `1 px` |
| PGOC v2 Geometry-Only | **`1/309`** | **`11/318`** | **`+21.1%`** | `+3.4%` | **`+10.3%`** | **`0.00%`** | **`0.0037`** | `1.112× / 0.786` | `1.112×` | `1.157×` | **`1.000× / 1.000`** | `0` |
| **Unified `auto` (PGOC v2 + Guarded Polish)** | **`1/309`** | **`12/318`** | **`+21.1%`** | **`+4.6%`** | **`+9.9%`** | **`+0.36%`** | **`0.0084`** | **`1.178× / 0.804`** | **`1.178×`** | **`1.204×`** | **`1.000× / 1.000`** | **`0`** |

### 1.3 Why the Unified Two-Stage Design Works (and Its Honest Limitations)

The unified `FT_OPTCOMP_AUTO` (`clearstem smooth on` / `smooth:optical-compensation=auto`) algorithm combines:

1. **PGOC v2 Outline Geometry Authority (pre-rasterization):**
   - Measures anisotropic stroke widths `(w_x, w_y, w_x_min, w_y_min)`, closed-counter clearance `min_hole`, AND **open-aperture clearance** (`min_gap_x`, `min_gap_y` between opposite-facing outward edges) via O(N log N) sorted direction-split pairing.
   - Applies symmetric zero-centroid-shift per-contour emboldening (`w0 = 2.10 px`, `delta_max = 0.072 px`, `w_min = 0.50 px`, `rho_thin = 0.14`, `beta_clear = 0.18`) with **per-contour detached-dot/diacritic attenuation** (`0.20–0.45×` on secondary small contours), **single-contour variable-font notch guard** (fixes `InterVariable 'e'`), **strike-level pixel-grid + native integer-step exemption**, and a **smooth `32 → 56 ppem` display taper** (with an immediate zero-work early exit at `>= 56 ppem`).
2. **PGOC-Gated, Strictly Support-Preserving Local Coverage Polish (at grayscale rasterization time):**
   - Operates directly on the 8-bit `FT_PIXEL_MODE_GRAY` bitmap via a 2-row streaming window in L1-resident scratch (`0 px` atlas padding, `0` neighbor bleed, `1×` foreground-independent glyph cache, zero compositor readback).
   - **Never alters `c == 0` or `c == 255`** (strictly support-preserving).
   - **Valley/counter guard:** `g_v = clamp(1 − 3.5 · max(min(L,R) − c, min(T,B) − c), 0, 1)` protects 1-px counters and open apertures.
   - **Core-support ridge guard:** `g_c = clamp((max(L,R,T,B) − 0.55) / 0.35, 0, 1)` guarantees **0.0% extra hairline bloat** (`+21.1%` vs `+21.1%` geometry-only) and **zero detached-dot bloat** (`+9.9%` vs `+10.3%`), while firming core-adjacent outer edges to match Apple's edge concentration (`E = 0.804` vs Apple `0.802` and `coretext` `0.802`).

**Explicit architectural limitations (documented candidly):**
- **Coverage-only support limit:** A strictly support-preserving coverage operator (`c == 0 → 0`) can firm and concentrate existing antialiased fringes, but *cannot* create coverage outside the original rasterized mask support or shift outline edges by fractional pixels — which is why spatial-coverage-only enhancement without PGOC outline authority either blurs (`E = 0.779`) or requires `1 px` padding that breaks atlases, hairlines, and pixel fonts.
- **No `C2_TRUE` / no foreground-luminance readback:** Unified `auto` is intentionally foreground-independent (`1×` glyph cache, `0.00 ΔE` transparent-FBO consistency). On light mode (`BoW`), `auto` is slightly lighter than Apple's maximum dark-ink bucket (`1.178×` vs `1.201×`), while on dark mode (`WoB`) it avoids Apple's `1.391×–1.728×` white-on-dark over-bloom.
- **Linear-light compositors kept separate:** Genuinely linear-light pipelines (`GL_FRAMEBUFFER_SRGB` / linear Vello / HDR) exhibit a `2.11×` WoB/BoW perceptual asymmetry at `strength = 0` (`BoW/GT = 0.653`, `WoB/GT = 1.378`) and require a separate foreground-luminance curve; do not assume the stock encoded-sRGB operating point applies unchanged to linear-light render targets.

---

## 2. Performance & Shared-Scratch Optimization (FreeType 2.15.0 + Skrifa)

Patch: [`patches/freetype2/0005-experimental-pgoc-optical-compensation.patch`](patches/freetype2/0005-experimental-pgoc-optical-compensation.patch) (6 files, zero fuzz on both pristine FreeType 2.15.0 and Arch `0001..0004`, strictly 0 compiler warnings on GCC 16.2.1).

### Optimizations Implemented

1. **Shared per-`FT_Library` scratch (`0 B` per `FT_Face`, `0 B` when OFF):** Moved `optcomp_scratch` from `FT_Face_InternalRec` (`~44 KB/face`) to `FT_LibraryRec` (`~40 KB` total across all active faces, lazily allocated only on first enabled glyph load and freed in `FT_Done_Library`). Across 24 active faces, persistent optcomp scratch drops from **~1,062 KB → 39.5 KB (~96% reduction)** with `0 B` when disabled.
2. **Inline OFF fast-path & `>= 56 ppem` display early-exit:** Disabled mode skips `ft_optcomp_apply_slot` via an inline check (`+0.5%` noise vs upstream; bit-exact FNV-1a hash `4f72fb7b927da3b4` across 156 glyphs). In `auto` mode, glyphs `>= 56 ppem` return immediately before outline flattening (`+1%` vs upstream).
3. **Zero-division portable IEEE-754 inverse-sqrt + algebraic miter identity:** Replaced 4-iteration double-division `sqrt` loops with zero-division `ft_oc_rsqrtf`, carried unit tangents forward between adjacent vertices (halving normalizations), reused `main_sign` from outline analysis (eliminating redundant `FT_Outline_Get_Orientation`), and used the exact identity `sqrt(miter)/|n1+n2| = 1/(1+dot)` for `dot >= 0`.
4. **Zero-division LUT-driven 2-row streaming coverage polish:** Precomputed 256-entry `ft_oc_conc_lut` and `ft_oc_gc_lut` with reciprocal shift for the valley guard and a 2-row streaming window (`+160 ns/glyph` over geometry-only PGOC).
5. **Zero-alloc branch-and-bound strike pixel-grid probing:** Reordered probes (`'o','e','a',...` first) with exact branch-and-bound early exit after 3 probes on normal fonts and stack buffers for `<= 512` points.

### Pinned-Core Benchmarks (Cold + Realistic Workloads, `taskset -c 0`)

| Build / Mode | Cold 14 ppem (TT/CFF/Mono/CJK) | Large 56 ppem (Early Exit) | 24-Face App Startup | Live Heap (24 Faces) / Lib Rem | 128k Cached Terminal (`FTC_ImageCache`) | Multilingual HB+Cairo (30×) |
|---|---:|---:|---:|---:|---:|---:|
| Pristine Upstream 2.15.0 | `1.92 µs/gl` (`1.00×`) | `2.94 µs/gl` (`1.00×`) | `3.69 ms` | `6,316 KB` / `2 KB` | `0.88 ms` | `2.70 ms` |
| Patched (`optcomp=off`) | `1.93 µs/gl` (`1.005×`) | `2.95 µs/gl` (`1.003×`) | `3.55 ms` | `6,318 KB` / `2 KB` (**0 B scratch**) | `0.85 ms` | `2.73 ms` (`+1.1%`) |
| Before (`51d8661` `pgoc-auto`) | `4.93 µs/gl` (`2.57×`) | `5.54 µs/gl` (`1.88×`) | `6.52 ms` (`+77%`) | `7,378 KB` (`+1,062 KB`) / `2 KB` | `0.98 ms` | `4.07 ms` (`+51%`) |
| **After (`auto` unified)** | **`4.09 µs/gl` (`2.13×`)** | **`2.97 µs/gl` (`1.01×`)** | **`5.44 ms` (`+47%`)** | **`6,504 KB` / `41 KB` (`0 B/face`)** | **`0.97 ms`** (`+0.7 ns/gl`) | **`3.51 ms` (`+30%`)** |
| After (`pgoc:0.35` geom-only) | `3.93 µs/gl` (`2.05×`) | `4.21 µs/gl` (`1.43×`) | `5.22 ms` | `6,504 KB` / `41 KB` (`0 B/face`) | `0.92 ms` | `3.54 ms` |
| After (`hydraulic:0.50`) | `3.47 µs/gl` (`1.81×`) | `4.14 µs/gl` (`1.41×`) | `4.92 ms` | `6,504 KB` / `41 KB` (`0 B/face`) | `0.95 ms` | `3.38 ms` |

- **Rust Skrifa (`rust/clearstem/src/pgoc.rs`):** Synchronized with `PgocMode::Auto`, `coverage_beta`, `ppem` taper/early-exit, open-aperture clearance, per-contour detached-dot attenuation, single-contour notch guard, and zero-alloc `polish_grayscale_bitmap`. Verified `13/13` tests passing under `RUSTFLAGS="-D warnings"`, including **0 steady-state heap allocations per glyph** via counting `#[global_allocator]`.
- **FreeType hardening suite (`tests/test_ft_patch.c`):** `1,189/1,189` assertions pass on **both** standalone patched FreeType 2.15.0 AND combined Arch `0001..0004 + 0005`.

---

## 3. Fractional Scaling, Subpixel Origin & Per-Glyph Preservation Audit

Measured directly on patched FreeType 2.15.0 (`smooth:optical-compensation=auto` vs `OFF`):

- **Fractional ppem sweep (`12.00 → 18.00` in `0.25` steps = 25 sizes covering `1.0×`, `1.25×`, `1.5×`, `1.75×`, `2.0×`, `InterVariable 400`):**
  - Smooth optical weight transition `1.1991×` (12 ppem) → `1.1688×` (18 ppem): **CV = `1.02%`**, max 0.25-ppem jump = **`0.0078` (`< 0.8%`)**, **`0` advance / `linearHoriAdvance` mismatches**.
  - Edge concentration `E` improves smoothly at every fractional size (`+0.025..+0.060`, CV = `2.47%`).
- **Fractional X/Y glyph origin grid (`{0.0, 0.25, 0.50, 0.75}²`):**
  - `14.0 ppem`: `ink_CV = 0.50%`, **`E_CV` cut in half** (`OFF 3.78% → AUTO 1.79%`), centroid RMSE `dx = 0.027 px`, **`dy = 0.013 px`** (vs Apple's systematic `-0.081 px` upward drift).
  - `17.5 ppem`: `ink_CV = 0.72%`, centroid RMSE `dx = 0.032 px`, **`dy = 0.016 px`**.
  - *Candid note:* Across the 25 fractional sizes, isolated asymmetric glyphs can reach `max|dy| ≈ 0.11 px` due to asymmetric top/bottom horizontal bars, while symmetric glyphs (`'H'`, `'o'`) stay `< 0.03 px`.
- **Per-glyph preservation ("know when to leave text alone"):**
  - **`InterVariable 'e'` notch fix:** `'e' = 1.195×` @ 14 ppem (vs `'a'=1.205×, 'o'=1.221×`) and `1.123×` @ 24 ppem (vs `'a'=1.116×, 'o'=1.107×`) — abnormal notch inflation eliminated.
  - **Thin weight (`Inter 200 @ 14`):** `1.165×–1.184×` (vs Apple `1.525×–1.728×`).
  - **Diacritics & small contours (`i j é Å ï . : ; @ 14`):** `1.143×–1.210×` (no dot/punctuation bloat).
  - **High-contrast serif (`SourceSerif4 @ 15`):** `1.139×–1.199×`, preserving thick/thin stroke modulation.
  - **Dense CJK (`NotoSansCJK @ 14`):** Automatically backs off to **`1.068×` (`響`) / `1.074×` (`鬱`) / `1.113×` (`憂`)** so crowded counters stay open.
  - **Pixel-aligned fonts (`SyntheticPixel6x10 @ 10 & 20`, `SyntheticPixel12x20 @ 20`):** **`6/6` bit-exact no-op (`1.000×`, `dE = 0.000`)** at both `1×` and `2×` Retina scales.
  - **Large display typography:** Smooth taper `36 ppem (1.05×)` → `48 ppem (1.004×)` → **`56 ppem (1.000×, 4/4 bit-exact no-op)`** → **`72 ppem (1.000×, 4/4 bit-exact no-op)`**.

---

## 4. Real Desktop Application Coverage Matrix (Rendered Pixels vs. Dependency Analysis)

Tested using combined Arch `0001..0004 + 0005` `libfreetype.so.6` with clean environment (`OFF` vs `FREETYPE_PROPERTIES="smooth:optical-compensation=auto"`):

| Application / Toolkit | Verification Method | Actual Rendered Result (`OFF` → `AUTO`) | Notes / Caveats |
|---|---|---|---|
| **GTK3 (Pango + Cairo)** | **Rendered PNG pixel diff** | **`4,188` changed px, `1.157×` ink** | Active cleanly; `clearstem smooth on` zeroes legacy Cairo/FT gamma. |
| **GTK4 (`GtkSnapshot` / GSK)** | **Rendered PNG pixel diff** | **`2,378` changed px, `1.168×` ink** | Active cleanly via PangoCairo/FreeType glyph masks. |
| **Qt6 Widgets (`QPainter`)** | **Rendered PNG pixel diff** | **`4,367` changed px, `1.069×` ink** | Active cleanly; RGB LCD mode applies PGOC outline without grayscale-only polish corruption. |
| **Qt6 Quick (QML, Software)** | **Rendered PNG pixel diff** | **`1,910` changed px, `1.202×` ink** | Both default & `NativeRendering` active on Software backend; on **GPU RHI**, default `QtRendering` uses 64-ppem SDFs (`>=56 ppem` bypass), so `bin/clearstem` sets `QML_DISABLE_DISTANCEFIELD=1`. |
| **`foot` terminal (`fcft 3.3.3`)** | **Rendered PGM pixel diff** | **`1,258` changed px, `1.195×` ink** | Active cleanly via `libfcft` → `libfreetype.so.6`. |
| **Chromium (`/usr/bin/chromium`)** | **Rendered PNG pixel diff** (`--headless --screenshot`) | **`0` changed px (`1.000×`)** | **Bypassed system FreeType** despite `ldd` showing `libfreetype.so.6` — modern Chromium/Skia renders standard outlines via bundled **Fontations (`skrifa`)**. Confirms why our Rust `skrifa` implementation is essential for browser coverage! |
| **Coexistence (`0004` + `0005`)** | **Rendered PNG pixel diff** | `AUTO` vs `AUTO + CLEARSTEM_DARKEN=1.0`: **`0` changed px** | `0005` structurally suppresses `0004`'s TrueType darkening (zero double-darkening). However, if `CLEARSTEM_FT_GAMMA` is left non-1.0 in env, `0004`'s gamma LUT *does* activate — `bin/clearstem` explicitly resets `CLEARSTEM_FT_GAMMA=1.0` and `CLEARSTEM_CAIRO_GAMMA=0`. |
| Firefox, Ghostty, Alacritty, Kitty | *Not installed on test host* | Not pixel-verified here | Expected behavior by architecture: Alacritty/Kitty/Firefox-Linux-FT link system FreeType (except Firefox/Chromium Fontations paths); Ghostty uses CoreText/FreeType depending on platform. |

---

## 5. Experimental Desktop Install & Clean Rollback (Arch Linux & Fedora / Aurora)

Both installers layer `0005` (default `OFF`) cleanly on top of shipping `0004`, so **all shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) remain 100% intact**.

### Arch Linux

```bash
# Install experimental freetype2-clearstem-pgoc (0001..0004 + 0005, default OFF):
./experiments/pgoc/arch/install-arch-pgoc.sh

# Enable / disable automatic Font Smoothing (stock compositor, legacy gamma cleared):
./bin/clearstem smooth on          # or: clearstem preset pgoc-auto
./bin/clearstem smooth auto:0.85   # optional advanced scaling
./bin/clearstem smooth off         # equivalent to stock

# Instant rollback to shipping coretext preset or package:
./bin/clearstem preset coretext
./experiments/pgoc/arch/install-arch-pgoc.sh --rollback
```

### Fedora Workstation & Fedora Atomic / Aurora (`dnf` & `rpm-ostree`)

```bash
# Fedora Workstation (downloads matching SRPM, injects 0004+0005, builds & reinstalls):
./experiments/pgoc/fedora/install-fedora-pgoc.sh

# Fedora Atomic / Aurora (build RPMs inside matching Fedora toolbox/distrobox, then override on host):
#   Inside toolbox: ./experiments/pgoc/fedora/install-fedora-pgoc.sh --build-only ~/clearstem-pgoc-rpms
#   On Aurora host: sudo rpm-ostree override replace ~/clearstem-pgoc-rpms/freetype-*.rpm && systemctl reboot

# Enable / rollback:
./bin/clearstem smooth on
./bin/clearstem preset coretext
./experiments/pgoc/fedora/install-fedora-pgoc.sh --rollback
```

---

## 6. Patent & Prior-Art Review (Required Before Any External Upstream Submission)

> **Disclaimer:** This is an engineering prior-art & risk inventory, **not legal advice**. Independent clean-room implementation and architectural differences do **not** automatically resolve patent claim scope (including equivalents or dependent claims). No external upstream PRs or issues should be opened without explicit maintainer & legal review.

### Key Prior Art & Patent Families Reviewed

1. **Apple Inc. — US Patent 8,085,271 B2 (*"System and method for dilation for glyph rendering"*, Derek B. Clegg et al.):**
   - **Timeline:** Non-provisional filing **June 8, 2007**; granted **December 27, 2011**; nominal 20-year statutory expiration **June 8, 2027** (subject to exact USPTO Patent Term Adjustment and maintenance fee status — **potentially STILL ACTIVE as of late 2026**).
   - **Subject matter:** Computing a glyph dilation factor from rendering/display/color parameters and applying dilation to glyph outlines or coverage masks during glyph rendering.
   - **Technical distinctions (for legal FTO evaluation):** Clearstem's unified `auto` algorithm is strictly **display-agnostic and foreground/background-color-independent** (never derives a dilation factor from display type, background, or foreground luminance), derives outline compensation strictly from **per-glyph stroke-width and open-aperture/closed-counter geometry** (PGOC v2), and uses a **strictly support-preserving (`c == 0 → 0`) local concave edge-contrast polish** rather than morphological dilation.
   - **Action required before upstreaming:** Formal freedom-to-operate (FTO) verification of **US 8,085,271 B2** (and any continuation / foreign counterparts, exact PTA expiration date) by qualified patent counsel before proposing FreeType/Skrifa upstream integration — or staging upstream discussion after verified expiration.
2. **Adobe Systems / FreeType CFF Stem Darkening (2013):**
   - Adobe contributed the CFF rasterizer and stem-darkening engine directly to FreeType in 2013 under FreeType's license (with explicit patent/license clearance for FreeType distribution). Size-dependent stem darkening (`darkening-parameters`) has been public open-source prior art in FreeType for >13 years.
3. **Microsoft ClearType & Gamma-Corrected Subpixel Rendering:**
   - Core ClearType subpixel filtering and gamma-corrected subpixel patents (e.g., **US 6,188,385**, **US 6,219,025**, **US 6,239,783**, **US 7,221,381**) have **expired** (by 2019–2024). Moreover, Clearstem's unified `auto` does not perform subpixel LCD filtering or RGB subpixel weighting.
4. **Foundational TrueType Bytecode & Grid-Fitting Patents:**
   - Apple's original TrueType hinting bytecode patents expired around **2010**.

### Upstream Readiness Assessment

- **Engineering readiness:** High for FreeType (`0005`, 0 warnings, 0 B/face shared scratch, 0 B OFF, bit-exact OFF, zero `libm`, 1,189 tests) and Skrifa (`pgoc.rs`, `#![forbid(unsafe_code)]`, 0 steady-state allocs, 13 tests).
- **Recommended next gating steps before any upstream proposal:**
  1. Formal legal FTO check on **US 8,085,271 B2** (and exact PTA expiration date).
  2. Real-world desktop user evaluation on Arch and Fedora/Aurora via `clearstem smooth on` (with instant rollback to `coretext`).
  3. Separate research track for linear-light / HDR compositors (`GL_FRAMEBUFFER_SRGB` / Vello) where foreground-independent sRGB tuning is insufficient.
