# Clearstem Experimental PGOC Optical Compensation

> **Status:** Focused experimental implementation off `main` (`experiment/pgoc-optical-compensation`). **Zero changes** to shipping Clearstem presets (`coretext`, `oled`, `accurate`, `retina`, `stock`), installers, or live desktop configuration.

This directory provides:
1. **An independent, foreground-agnostic optical compensation C11 library** ([`src/pgoc_geom.h`](src/pgoc_geom.h), [`src/pgoc_geom.c`](src/pgoc_geom.c)) implementing both **full PGOC** (`PGOC_MODE_PGOC`: H/V segment pairing + hydraulic fallback + smooth counter clearance) and the **simpler Hydraulic-only model** (`PGOC_MODE_HYDRAULIC`: `w = 2|A|/P` + clearance) in zero steady-state heap allocations (`PgocScratch`), with face/strike-level pixel-grid detection (`pgoc_detect_face_pixel_grid`) and orthogonal hinting (`HINT_NONE` default; `HINT_SLIGHT` optional — **no** continuous Y-alignment default).
2. **A compositor feasibility, weak-PGOC+sRGB, and split counter-loss probe** ([`src/pgoc_investigate.c`](src/pgoc_investigate.c)) with **true native FreeType CFF production parity** for `coretext` (dual `FT_Library` contexts so CFF fonts run real `cff:no-stem-darkening=0` with `500,325,1000,250,1667,200,2333,0` while TT runs `tt_compute_darkening_26_6`).
3. **An isolated, interactive same-font visual comparison app** ([`viewer.py`](viewer.py) + `libpgoc_compare.so`) rendering 9 pipelines side-by-side through the exact same FreeType + HarfBuzz C11 backend (never browser text rendering), with live sliders for font, ppem (`10–36`), variable weight (`100–900`), compensation strength (`0.0–1.5`), orthogonal hinting (`None` / `Slight`), foreground/background color, foreground alpha, checkerboard background, zoom (`1×–4×`), and `opticalcompensation=none` opt-out.

---

## 1. C2 Compositor Architecture Feasibility Audit (Do Not Assume C2 Is Upstream-Ready)

Before proposing any compositor changes upstream, we tested whether **actual-background-dependent `C2` (`C2_TRUE`)** can be implemented cleanly using existing GPU/2D compositor abstractions (Cairo/Pixman, GTK4 GSK, Qt6 QRhi, Skia) — specifically testing **transparent offscreen surfaces (FBOs / Wayland subsurfaces / `cairo_push_group`)**, **overlapping text edges**, and **fixed-function Porter-Duff GPU blending** — and compared it directly against a **cacheable 1D pre-blend LUT (`C2_LUT_1D`, `dst = 1 − src`)** and shipping **`SkMaskGamma(1.8, 0.25)`** ([`results/c2_compositor_feasibility.csv`](results/c2_compositor_feasibility.csv)).

### Key Architectural Finding: `C2_TRUE` Is NOT Upstream-Ready for Standard Compositors

| Compositing Requirement | `C0_sRGB` | `SkMaskGamma(1.8, 0.25)` | **`C2_LUT_1D` (Cacheable 1D)** | **`C2_TRUE` (Actual-Bg Exponent)** | `C1_Linear` (`FRAMEBUFFER_SRGB`) |
|---|---|---|---|---|---|
| Fixed-function GPU blend (`SRC_ALPHA, ONE_MINUS_SRC_ALPHA`) | Yes | Yes (1D LUT / fragment alpha remap) | **Yes** (drop-in 1D LUT / fragment alpha remap) | **No** — requires destination readback (`EXT_shader_framebuffer_fetch` / `VK_KHR_dynamic_rendering_local_read` / texture barrier) | Yes (hardware `SRGB8_ALPHA8` + `GL_FRAMEBUFFER_SRGB`) |
| Transparent offscreen FBO → opaque backdrop (`Tr ≠ Opq max ΔE`) | **`0.00`** (associative) | **`0.00`** (consistent) | **`0.00`** (consistent) | **BROKEN: `17.17 ΔE` on BoW, `15.69 ΔE` on Red/Green, `14.51 ΔE` on Semi50 BoW** | **`0.00`** (physically exact) |
| BoW `0 on 1` opaque / transparent FBO `Mean ΔE` | `19.27 / 19.27` | `8.24 / 8.24` | `10.91 / 10.91` | `10.90 /` **`22.37`** (worse than sRGB!) | `0.00 / 0.00` |
| `Red on Green` opaque / transparent FBO `Mean ΔE` | `22.10 / 22.10` | `22.51 / 22.51` | `23.18 / 23.18` | `16.20 /` **`23.62`** | `0.00 / 0.00` |
| `Blue on White` opaque / transparent FBO `Mean ΔE` | `14.27 / 14.27` | `13.15 / 13.15` | `14.90 / 14.90` | `11.76 /` **`17.06`** | `0.00 / 0.00` |
| Unseen 24-face achromatic `Ink/GT` & `WoB/BoW` (with PGOC) | `1.071 / 1.049` | `0.951 / 1.471` (`coretext`) | **`0.950 / 1.229`** | **`0.949 / 1.229`** | `0.790 / 1.917` |

**Concrete verdict on compositing architecture:**
1. **Why `C2_TRUE` fails in real compositors:** Raising `bg` to a foreground-dependent exponent `bg^γ(L_fg)` breaks Porter-Duff associativity and cannot run in fixed-function GPU blending. Whenever text is rendered into a transparent surface (Wayland subsurfaces, GTK `GtkSnapshot` opacity/clip FBOs, Cairo `push_group`, Chromium compositor tiles), `bg = (0,0,0,0)` gets baked into `fg * ap^(1/γ)` and later sRGB-composited over the real backdrop — producing **`14.5–17.2 ΔE` dark halos** (BoW error jumps from `10.90` to **`22.37 ΔE`**, worse than stock sRGB!).
2. **What `C2_LUT_1D` solves — and what it honestly does NOT solve:** Replacing `C2_TRUE` with a cacheable 1D pre-blend LUT (`C2_LUT_1D`, using `dst = 1 − src` exactly like Skia's `SkMaskGamma` and GTK4 GSK's `gskgpucolorize.glsl`) reproduces **`C2_TRUE`'s exact achromatic typography** (`Ink/GT = 0.950 vs 0.949`, `WoB/BoW = 1.229 vs 1.229`, `OptWallBrk = 13.08% vs 13.08%`), is **100% consistent across transparent offscreen surfaces (`0.00 ΔE` drift)**, and works natively in Cairo/Pixman, GTK4 GSK, Qt6, and Skia with `1×` glyph cache. **However**, because `C2_LUT_1D` still blends in encoded sRGB after alpha remapping, it gives **zero chromatic-fringe improvement** (`Red on Green ΔE = 23.18` vs `22.10` stock sRGB; `Blue on White = 14.90` vs `14.27`).
3. **Implication for upstream:** There are only **two** genuinely clean upstream compositing architectures:
   - **Standard sRGB render-target compositors (Cairo, GTK4, Qt6, Skia default):** A cacheable 1D foreground-luma LUT (`SkMaskGamma` or `C2_LUT_1D`) — or plain sRGB paired with subtle geometry compensation (Section 2 below). Do **not** pitch `C2_TRUE` upstream.
   - **Linear-light GPU framebuffers (`GL_FRAMEBUFFER_SRGB` / HDR compositors):** True `C1_Linear` blending (`0.00 ΔE` chromatic & transparent exactness), where stronger optical compensation is required to prevent BoW washout.

---

## 2. Can Weak / Simpler PGOC + sRGB Preserve Contrast Stability Without Excessive Weight?

Yes — [`results/pgoc_experimental_probes.csv`](results/pgoc_experimental_probes.csv) (24 strictly unseen faces, `10–32 ppem`, `HINT_NONE` default) shows a clear, surprisingly strong operating point around **`strength = 0.35`** (mean expansion `dx = 0.047 px`):

| Config (Unseen 24 Faces, `10–32 ppem`) | Mean `dx` | `PhCV` ↓ | `PhCV 10–16` ↓ | `Ink/GT` (`1.0`) | `Ink 10–16` | `WoB/BoW` (`1.0`) | `ShH` ↑ | **`GeomDest%`** ↓ | **`OptWallBrk%`** ↓ | `TotLoss%` ↓ |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `Stock_sRGB` | `0.000` | `1.31%` | `2.28%` | `0.967` | `0.957` | `1.055` | `0.326` | `0.00%` | `0.00%` | `0.00%` |
| `Stock_Slight_sRGB` (orthogonal H1) | `0.000` | `1.19%` | `2.11%` | `0.988` | `0.992` | `1.052` | **`0.337`** | `6.07%` | `0.00%` | `6.07%` |
| `CoreText_ProdParity` (TT + native CFF) | `0.162` | `1.65%` | `2.72%` | `0.951` | `0.992` | `1.471` | `0.318` | `2.65%` | `18.63%` | `21.28%` |
| `macOS_PR13_Encoded` (5× cache) | `0.222` | **`0.89%`** | **`1.65%`** | `1.125` | `1.109` | `1.235` | `0.335` | `1.79%` | `0.00%` | `1.79%` |
| `PGOC_0.20_sRGB` | `0.025` | `1.23%` | `2.15%` | `0.984` | `0.980` | `1.054` | `0.328` | **`0.68%`** | `0.00%` | **`0.68%`** |
| **`PGOC_0.35_sRGB`** | **`0.047`** | `1.17%` | `2.04%` | **`1.000`** | **`1.004`** | **`1.053`** | `0.329` | **`0.77%`** | **`0.00%`** | **`0.77%`** |
| `PGOC_0.50_sRGB` | `0.068` | `1.11%` | `1.95%` | `1.017` | `1.027` | `1.052` | `0.330` | `1.03%` | `0.00%` | `1.03%` |
| `PGOC_1.00_sRGB` | `0.134` | `0.91%` | `1.61%` | `1.071` | `1.101` | `1.049` | `0.334` | `1.71%` | `0.00%` | `1.71%` |
| **`Hyd_0.35_sRGB`** (simpler model) | `0.052` | `1.15%` | `2.01%` | `1.007` | `1.012` | `1.053` | `0.330` | **`0.68%`** | **`0.00%`** | **`0.68%`** |
| `PGOC_1.00_C2_LUT` (1D cacheable) | `0.134` | `1.53%` | `2.65%` | `0.950` | `0.948` | `1.229` | `0.319` | `1.71%` | `13.08%` | `14.79%` |
| `Hyd_1.00_C2_LUT` (simpler + 1D LUT) | `0.148` | `1.49%` | `2.58%` | `0.965` | `0.964` | `1.227` | `0.320` | `2.31%` | `5.81%` | `8.12%` |
| `PGOC_1.00_Linear` | `0.134` | `2.57%` | `4.39%` | `0.790` | `0.746` | `1.917` | `0.312` | `1.71%` | `49.57%` | `51.28%` |

**Takeaway:**
- **`PGOC_0.35_sRGB`** (and simpler **`Hyd_0.35_sRGB`**) hits exact **`Ink/GT = 1.000`** (`1.004` at `10–16 ppem`, `0.987` on Thin/ExtraLight, `0.996` on Heavy/Bold, `0.993` on CFF, `1.007` on TrueType) with **`WoB/BoW = 1.053`**, **`0.00%` optical stroke breakage**, **`0.77%` geometric counter loss** (8× less than `Stock_Slight_sRGB`'s `6.07%`), and **cuts fractional-phase shimmer by `-11%`** vs stock sRGB (`2.28% → 2.04%` at `10–16 ppem`, matching `Stock_Slight_sRGB`'s `2.11%` without any hinting!).
- Full `PGOC_1.00_sRGB` cuts `10–16 ppem` shimmer much further (`2.28% → 1.61%`), **but** only by adding `+10.1%` weight (`Ink/GT = 1.101`, `+11.9%` on Thin). So there is an irreducible physics trade-off under sRGB: `0.35×` gives **zero weight inflation + modest shimmer reduction**, whereas `1.0×` gives **macOS-level shimmer suppression + visible emboldening**.

---

## 3. Geometric Counter Destruction vs Threshold-Dependent Optical Stroke Breakage

Splitting 4-connected counter loss into **`GeomDest%`** (holes physically closed on raw pre-composited analytic coverage `cov >= 128`) vs **`OptWallBrk%`** (holes that survived geometrically on `cov >= 128`, then broke open ONLY because compositor gamma/LUT lightened a thin BoW stroke wall below `ink = 128`) resolves a major ambiguity from PR #14:

- **Almost none of PGOC's or CoreText's previously reported "hole loss" was geometric counter plugging!**
  - `CoreText_ProdParity`: **`2.65%`** geometric destruction vs **`18.63%`** optical stroke-wall breakage (and **`0.00%` geom vs `48.98%` optical breakage** on Thin/ExtraLight!).
  - `PGOC_1.00_C2_LUT`: **`1.71%`** geometric destruction vs **`13.08%`** optical stroke-wall breakage (`0.00%` geom vs `16.33%` optical breakage on Thin/ExtraLight).
  - `PGOC_1.00_Linear`: **`1.71%`** geometric destruction vs **`49.57%`** optical stroke-wall breakage (`0.00%` geom vs `69.39%` optical breakage on Thin/ExtraLight).
  - `Hyd_1.00_C2_LUT`: slightly *more* geometric counter destruction (`2.31%` vs `1.71%` for PGOC, especially on Heavy/Bold `2.92% vs 2.27%` and Small `3.60% vs 2.47%`), while its slightly larger `dy` produces *less* optical wall breakage (`5.81% vs 13.08%`) because PGOC intentionally holds thin horizontal hairlines lighter to preserve serif contrast.

---

## 4. Production CFF Parity Correction

In PR #14's `audit_harness.c`, `A4_shipping_coretext` applied the TrueType `tt_compute_darkening_26_6` approximation to **both** TT and CFF fonts. Shipping Clearstem (`main`) actually runs FreeType's native CFF darkener (`cff:no-stem-darkening=0`, `cff:darkening-parameters=500,325,1000,250,1667,200,2333,0`) on CFF faces, which uses the font's Private-dict `stdHW`/`stdVW` stem widths rather than `OS/2 usWeightClass`.

Measured across all 88 CFF face-sizes vs 104 TrueType face-sizes in the unseen 24-face corpus using real native FreeType CFF darkening (`CoreText_ProdParity`):
- **TrueType (`n=104`):** `dx = 0.159 px`, `Ink/GT = 0.944`, `GeomDest = 1.19%`, `OptWallBrk = 10.03%`.
- **CFF native (`n=88`):** `dx = 0.166 px`, `Ink/GT = 0.959`, `GeomDest = 4.12%`, `OptWallBrk = 27.32%` (vs `PGOC_1.00_C2_LUT` CFF `GeomDest = 2.41%`, `OptWallBrk = 19.76%`).

---

## 5. Interactive Same-Font Visual Comparison

### Static Contact Sheets (Generated Directly from `libpgoc_compare.so`)

| Inter Variable (TT, 14 ppem, BoW & WoB) | Source Serif 4 (CFF, 14 ppem, BoW & Dark UI) | Chromatic Fringe (16 ppem, Red/Green & Blue/White) |
|---|---|---|
| ![Inter 14 ppem](results/snapshots/compare_inter_14_bow_wob.png) | ![Source Serif 4 CFF 14 ppem](results/snapshots/compare_sourceserif_cff_14_22.png) | ![Chromatic Fringe 16 ppem](results/snapshots/compare_chromatic_fringe_16.png) |

### Run the Live Interactive Comparison UI Locally
```bash
cd experiments/pgoc
make all
python3 viewer.py --port 8765
# Open http://127.0.0.1:8765 in your browser
```
Live controls include: font picker (TT, CFF, CFF2 Variable, CJK, pixel-aligned `Unbroken`), size (`10–36 ppem`), variable `wght` (`100–900`), compensation strength (`0.0–1.5`), orthogonal hinting (`None` / `Slight`), 1×–4× nearest-neighbor macro zoom, FG/BG color pickers & quick polarity/chromatic presets, FG alpha + checkerboard background, and `opticalcompensation=none` toggle.

### Re-Run the Probes
```bash
cd experiments/pgoc
make all test snapshots
./pgoc_investigate results/unseen_audit_manifest.tsv results
```

---

## 6. Unified Automatic Font Smoothing, FreeType 2.15.0, Skrifa & Desktop Evaluation (Experimental)

See [`MAINTAINER_NOTES.md`](MAINTAINER_NOTES.md) for the complete macOS mechanism verification, 7-way candidate comparison (geometry-only vs. spatial-coverage-only vs. unified `auto`), pinned-core performance & shared-scratch benchmarks, fractional scaling & per-glyph preservation audits, real desktop application rendered-pixel coverage matrix, Arch + Fedora/Aurora install/rollback guides, and patent/prior-art review.

### Native 1× Reference & Preservation Contact Sheets

| Light & Dark Full Typography (Native 1×) | Weight Ladder, Dense CJK, Color & Transparent FBO (Native 1×) |
|---|---|
| ![Native 1x Light & Dark](results/snapshots/native1x_light_dark_columns.png) | ![Native 1x Preservation Stress](results/snapshots/native1x_preservation_stress.png) |

| macOS Reference Comparison — UI Light (Native 1×) | macOS Reference Comparison — UI Dark (Native 1×) | macOS Reference Comparison — Serif Light (Native 1×) |
|---|---|---|
| ![Unified vs Apple UI Light](results/snapshots/sheet_ui_light.png) | ![Unified vs Apple UI Dark](results/snapshots/sheet_ui_dark.png) | ![Unified vs Apple Serif Light](results/snapshots/sheet_serif_light.png) |

| macOS Reference Comparison — Thin Dark (Native 1×) | macOS Reference Comparison — Japanese Dark (Native 1×) | macOS Reference Comparison — Pixel Grid (Native 1×) |
|---|---|---|
| ![Unified vs Apple Thin Dark](results/snapshots/sheet_thin_dark.png) | ![Unified vs Apple Japanese Dark](results/snapshots/sheet_japanese_dark.png) | ![Unified vs Apple Grid Light](results/snapshots/sheet_grid_light.png) |

Key additions:
- **FreeType 2.15.0 patch:** [`patches/freetype2/0005-experimental-pgoc-optical-compensation.patch`](patches/freetype2/0005-experimental-pgoc-optical-compensation.patch) — default `OFF` (bit-exact vs upstream 2.15.0, `0 B` scratch, `0.99×` noise), neutral `smooth:optical-compensation` (`auto`/`on`, `auto:<scale>`, `pgoc:<strength>`, `hydraulic:<strength>`, `off`), **lock-free stack-backed scratch (`0 B` persistent per face or library, TSan-clean across 8 concurrent threads sharing 1 `FT_Library`)**, continuous fractional transform-aware `32.0 → 56.0 ppem` taper with exact `>= 56 ppem` bypass preserving stock native CFF/Type1/autohinter darkening, consistent PGOC-gated strictly support-preserving 2-row local coverage polish across immediate `FT_LOAD_RENDER`, deferred `FT_Render_Glyph`, `FT_Get_Glyph`/`FT_Glyph_To_Bitmap`, and `FTC_ImageCache`, zero `libm`, zero-fuzz coexistence on top of Arch `0001..0004`.
- **Skrifa (Fontations) & Browser integration:** [`rust/clearstem/src/pgoc.rs`](../../rust/clearstem/src/pgoc.rs) + [`rust/clearstem/src/fontations_bridge.rs`](../../rust/clearstem/src/fontations_bridge.rs) + verified upstream Skia patch [`patches/skia/0001-experimental-skia-fontations-optical-compensation.patch`](patches/skia/0001-experimental-skia-fontations-optical-compensation.patch) (`#![forbid(unsafe_code)]`, `0` steady-state heap allocations, `19/19` Rust tests) + [`BROWSER_COVERAGE.md`](BROWSER_COVERAGE.md) (live pixel-verified: WebKitGTK 6.0 `17,405` px, Mozilla Firefox 162.0.2 `19,227` px with `0` px 58 px bypass, and real compiled upstream Skia + Fontations build `11,103` px with `0` px 58 px bypass; stock prebuilt Chromium binaries remain unbuilt/unaffected until Chromium is rebuilt with the verified Skia patch).
- **Linear-light / HDR optical compensation:** [`LINEAR_HDR_ARCHITECTURE.md`](LINEAR_HDR_ARCHITECTURE.md) + [`rust/clearstem/src/linear_hdr.rs`](../../rust/clearstem/src/linear_hdr.rs) + WGSL `clearstem_condition_linear_hdr_alpha` (PGOC v2 Stage 1, `WoB/BoW` `1.839 → 1.016`, `OptBrk 50.91% → 19.49%`, `<= 5×` `DrawTimeShader` / `Cached5Bucket` caching modes, `Tr FBO ΔE = 0.0000`, honest end-to-end multi-glyph chromatic ΔE table, and ITU-R BT.2408 HDR paper-white normalization).
- **Independent blind visual preference study & experimental release bundle:** [`eval_study/README.md`](eval_study/README.md), standalone shareable zero-backend [`eval_study/blind_study.html`](eval_study/blind_study.html), [`eval_study/analyze_study.py`](eval_study/analyze_study.py) (participant-clustered bootstrap 95% CIs, paired participant permutation p-values, and inclusion/exclusion sensitivity analysis), [`eval_study/objective_audit.csv`](eval_study/objective_audit.csv), and deterministic checksummed release packager [`release/build-experimental-release.sh`](release/build-experimental-release.sh).
- **Patent clearance dossier:** [`PATENT_CLEARANCE_DOSSIER.md`](PATENT_CLEARANCE_DOSSIER.md) (22 verified patents including active Apple `US8085271B2` [exp `2028-06-23`] and active Adobe `US8330760B1` [exp `2031-06-07`], verbatim claim-by-claim mappings, and candid counsel FTO checklist).
- **Hardening, thread-safety, parity & perf suites:** [`tests/test_pgoc_hardening.c`](tests/test_pgoc_hardening.c) (48 assertions), [`tests/test_ft_patch.c`](tests/test_ft_patch.c) (1,189 assertions), [`tests/test_ft_review_fixes.c`](tests/test_ft_review_fixes.c) (330 assertions verified in both Release and ThreadSanitizer builds), and [`tests/bench_ft_pgoc.c`](tests/bench_ft_pgoc.c).
- **Opt-in desktop install & rollback (Arch + Fedora / Aurora):** [`arch/install-arch-pgoc.sh`](arch/install-arch-pgoc.sh) + [`arch/freetype2-clearstem-pgoc/PKGBUILD`](arch/freetype2-clearstem-pgoc/PKGBUILD), [`fedora/install-fedora-pgoc.sh`](fedora/install-fedora-pgoc.sh) (`dnf4`/`dnf5` & `rpm-ostree`, `%autosetup -N` safe, post-build symbol verification, full subpackage rollback), and [`bin/clearstem`](../../bin/clearstem) (`clearstem smooth on|off`, `clearstem preset pgoc-auto`, instant rollback via `clearstem preset coretext`).
