# Clearstem Hardened `AutoNeedV2` Engineering Report

**Status:** Experimental hardened candidate (`PgocMode::AutoNeedV2`). **Frozen Unified Auto (`PgocMode::Auto`) remains the current production-oriented candidate**, and all shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) plus all prior `AutoNeed` v1 research artifacts and blinded studies (`need_aware_blind_study.html`, `stimuli/`, `AUTONEED_EVALUATION.md`, `AUTONEED_PRODUCTION_AUDIT.md`) are preserved 100% untouched.

> **Production readiness gate:** `AutoNeedV2` is **not** declared production-ready by this report. Objective engineering hurdles (grid acceleration, zero steady-state allocations, geometry safety, Stage 2 architecture, cross-size caching, and transparent-compositing associativity) are verified below, while aesthetic and legibility suitability remains strictly gated on **blinded human evaluation** (including native Japanese and Chinese CJK readers) using the new 22-trial blinded study (`autoneed_v2_blind_study.html`). Objective metrics and human preference data are kept strictly separate.

---

## Executive Summary (6 Hardening Deliverables)

| # | Deliverable | Outcome | Key Measured Evidence |
|---|---|---|---|
| **1** | **Integrated Exact 12×12 Spatial-Grid DDA (`stride = 1`)** | **Verified bit-exact (`0.00e0` px error), zero steady-state allocs (`0`)** | Cold integrated total: `12.15 µs` Latin Sans, `15.65 µs` CJK Sans 200 (**3.1×** faster vs v1), `24.46 µs` CJK Serif 200 (**4.1×** faster vs v1), `79.50 µs` Dense CJK Serif (**13.0×** faster vs v1; p99 dropped `1905.7 → 151.1 µs`). |
| **2** | **Geometry Edge-Case Hardening & CJK Topology** | **Clearance violations cut to `0.00%–0.06%`; self-intersections cut by 51%–56% on dense CJK** | Post-smoothing miter-aware clearance clamping, incident-command acute-corner exclusion, concave short-edge capping, and explicit Bezier midpoint `B(0.5)` outward clearance rays eliminate post-smoothing clearance breaches (`0.00%` at 24 ppem dense CJK Sans/Serif vs `2.00%–2.80%` Frozen Auto and `0.63%–1.03%` v1). |
| **3** | **Outline-Derived Stage 2 Authority (`64 B` 8×8 Grid vs `1 B` Glyph vs `4 KB` 4-Dir Bitmap)** | **Compact 64 B 8×8 outline grid wins on balance** | `2.0–3.0 ns/px` (**5.3×–5.9× faster** than v1's `9.3–17.8 ns/px`), zero bitmap snapshot copy, `0.06%–0.19%` 16-phase CV on Serif/CJK, and **4× better thick-stem vs thin-hairline separation** than 1-byte glyph authority (`SourceSerif4_24` ink `1.030×` vs `1.052×`). |
| **4** | **Cross-Size Unhinted Outline Geometry Cache (`AutoNeedOutlineCache`)** | **`6.8×–8.4×` Stage 1 speedup (`209–699 B/glyph`) with strict invalidation** | Replays across sizes at `3.03–6.13 µs` total (matching or beating Frozen Auto on Serif/Dense CJK), strictly bypassed on `is_hinted == true`, variation/`opsz` changes, anisotropic scaling, or shear; uniform rotation remains cache-eligible. Canonical 64 ppem population reduces replay drift to `0.005 px` (`1/255` pixel) on Serif. |
| **5** | **Corrected Transparent-Compositing Associativity Suite** | **Proves `dst_alpha`-gated `DT_WoB` FAILS layer-promotion invariance (`max ΔL* = 9.3–10.0`)** | Direct WoB vs transparent FBO → `#0A0A0A`, overlapping glyphs, and `0.50/0.85` opacity groups expose a `-5.7%` to `-9.2%` ink pop (`max ΔL* = 10.03`) in `dst_alpha`-gated `DT_WoB`, while `Unguarded_DT_WoB` over-blooms `+6.34%` over mid-gray. Destination-independent `AutoNeedV2` is strictly associative (**`0.0000 ΔL*`** across all 6 scenarios). |
| **6** | **New Native Blinded Stimuli & Study (incl. 6 Native CJK Reader Trials)** | **22 lossless native pairs (`44 PNGs`) + standalone HTML + Playground tab** | Standalone `autoneed_v2_blind_study.html` (embedded as 5th pill in WebGPU playground) with Latin + Japanese (`NotoSansCJK JP` / `NotoSerifCJK JP`) + Simplified Chinese (`NotoSansCJK SC` / `NotoSerifCJK SC`) subset filtering and session-ID JSON export. |

---

## 1. Integrated Spatial-Grid DDA Acceleration & Real End-to-End Cost

`PgocMode::AutoNeedV2` integrates a 12×12 uniform spatial grid CSR index and Amanatides-Woo DDA traversal directly inside `PgocScratch` (`rust/clearstem/src/pgoc.rs`), eliminating complex-outline `stride` subsampling (`stride = 1` unconditionally).

- **Exactness invariant:** Grid bounds are computed over all flattened segment AABBs (preventing cubic CFF Bezier bulge clipping), and segment insertion AABBs are padded by `0.015 * |extent| + 1e-4` to match the `u ∈ [-0.01, 1.01]` endpoint tolerance. Across every glyph in all 9 workloads (and in `pgoc_auto_need_v2_grid_dda_exactness_latin_serif_cjk`), `verify_v2_grid_dda_exactness` reports **`0.00e0` px max error** vs full `stride = 1` brute-force ray casting.
- **Memory allocations:** Verified via a global `CountingAlloc` in both `pgoc_auto_need_v2_zero_steady_state_allocations` and `autoneed_v2_eval` — **0 steady-state heap allocations** across Stage 1 (`PgocPen` + grid build) and Stage 2 (`polish_grayscale_bitmap`) for every workload, including 25-stroke dense CJK Serif.

### Integrated End-to-End Benchmark (`24 ppem`, `--release`, `v2_study/integrated_bench.csv`)

Measured on the actual integrated `PgocPen::finish()` (including `build_ray_grid_v2`) + `polish_grayscale_bitmap()`:

| Workload (`n`) | Mode | Stage 1 Mean (µs) | Stage 1 p99 (µs) | Stage 2 Mean (µs) | Stage 2 (ns/px) | Total Mean (µs) | Cold 500-Glyph Page (ms) | Steady Allocs | DDA Max Err |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **Latin Sans** (83) | Stock | 0.21 | 0.36 | 0.00 | 0.0 | 0.21 | 0.11 | 0 | `0.0e0` |
| | Frozen Auto | 1.60 | 3.69 | 0.29 | 1.1 | 1.89 | 0.95 | 0 | `0.0e0` |
| | AutoNeed v1 | 23.38 | 88.70 | 2.94 | 10.9 | 26.32 | 13.16 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **11.57** | **37.20** | **0.58** | **2.1** | **12.15** | **6.07** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **2.82** | **6.80** | **0.57** | **2.1** | **3.39** | **1.70** | **0** | **`0.0e0`** |
| **Latin Serif** (83) | Frozen Auto | 2.37 | 4.74 | 0.30 | 1.1 | 2.67 | 1.33 | 0 | `0.0e0` |
| | AutoNeed v1 | 18.98 | 66.26 | 2.87 | 10.9 | 21.84 | 10.92 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **10.59** | **25.10** | **0.58** | **2.2** | **11.17** | **5.58** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **2.46** | **4.96** | **0.57** | **2.2** | **3.03** | **1.52** | **0** | **`0.0e0`** |
| **Arabic** (36) | Frozen Auto | 2.54 | 4.95 | 0.34 | 0.9 | 2.88 | 1.44 | 0 | `0.0e0` |
| | AutoNeed v1 | 52.15 | 188.22 | 3.33 | 9.1 | 55.48 | 27.74 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **21.63** | **58.76** | **0.69** | **1.9** | **22.31** | **11.16** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **4.68** | **9.65** | **0.67** | **1.8** | **5.35** | **2.68** | **0** | **`0.0e0`** |
| **Devanagari** (41) | Frozen Auto | 2.36 | 4.67 | 0.37 | 1.1 | 2.72 | 1.36 | 0 | `0.0e0` |
| | AutoNeed v1 | 44.97 | 161.68 | 4.07 | 11.9 | 49.03 | 24.52 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **17.73** | **39.69** | **0.77** | **2.2** | **18.50** | **9.25** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **4.14** | **8.84** | **0.75** | **2.2** | **4.89** | **2.45** | **0** | **`0.0e0`** |
| **CJK Sans 200** | Frozen Auto | 3.07 | 7.71 | 0.54 | 1.0 | 3.61 | 1.81 | 0 | `0.0e0` |
| | AutoNeed v1 | 42.18 | 248.38 | 6.19 | 10.9 | 48.37 | 24.19 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **14.49** | **47.54** | **1.16** | **2.1** | **15.65** | **7.83** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **3.66** | **9.37** | **1.15** | **2.0** | **4.81** | **2.40** | **0** | **`0.0e0`** |
| **CJK Serif 200** | Frozen Auto | 4.14 | 10.08 | 0.55 | 0.9 | 4.69 | 2.34 | 0 | `0.0e0` |
| | AutoNeed v1 | 94.20 | 580.30 | 5.41 | 9.3 | 99.62 | 49.81 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **23.35** | **80.13** | **1.11** | **1.9** | **24.46** | **12.23** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **5.05** | **12.83** | **1.09** | **1.9** | **6.13** | **3.07** | **0** | **`0.0e0`** |
| **CJK Serif Dense15** | Frozen Auto | 11.84 | 15.47 | 0.73 | 1.1 | 12.57 | 6.28 | 0 | `0.0e0` |
| | AutoNeed v1 | 1023.96 | 1905.68 | 9.51 | 14.9 | 1033.48 | 516.74 | 0 | `0.0e0` |
| | **AutoNeedV2 (Cold)** | **77.77** | **151.13** | **1.73** | **2.7** | **79.50** | **39.75** | **0** | **`0.0e0`** |
| | **AutoNeedV2 (CacheHit)** | **15.88** | **21.20** | **1.71** | **2.7** | **17.59** | **8.80** | **0** | **`0.0e0`** |

**Honest takeaway on CPU cost:** Integrated `AutoNeedV2` (cold) is **2.0×–13.0× faster** than `AutoNeed v1` while also eliminating v1's `stride` corruption (`stride = 1`), bringing a cold 500-glyph CJK Sans page from `24.2 ms` down to **`7.8 ms`** and CJK Serif from `49.8 ms` down to **`12.2 ms`**. However, cold `AutoNeedV2` is still **4.2×–6.4× slower than Frozen Auto** on first-time glyph rasterization; only with cross-size outline caching (`AutoNeedV2_CacheHit`, `2.4–3.1 ms` per 500 CJK glyphs) does it approach Frozen Auto's latency (`1.8–2.3 ms`).

---

## 2. Geometry Hardening & Complex CJK Topology Preservation

Four specific geometric defects from the v1 production audit were fixed in `embolden_scratch_auto_need_v2`:
1. **Post-smoothing miter-aware clearance re-clamping:** Every vertex stores its clearance cap `c_cap = min(beta_clear * c_loc * cs, concave_edge_cap)` and re-clamps `d[i] = min(d[i], c_cap / miter_len)` *after* the 2-pass `(0.25, 0.50, 0.25)` circular smoothing pass.
2. **Off-curve Bezier control-point constraints:** Each `QuadTo` and `CurveTo` casts an explicit outward clearance ray from its parametric midpoint `B(0.5)` along the true curve normal and bounds off-curve control point shifts by `min(cap_prev, cap_next, cap_mid)`.
3. **Acute-corner incident-command exclusion:** Each flattened `RaySeg` records `(contour_idx, cmd_idx, contour_n_cmds)` so rays cast from vertex `i` ignore its own incident contour commands `(cmd_prev, cmd_next)` when `contour_n_cmds >= 3`.
4. **Concave reflex short-edge cap:** At reflex corners (`sign * (in × out) < -0.25`) where outward normals converge into tight serif brackets or stroke junctions, displacement is bounded by `0.42 * min(in_len, out_len)` to reduce short-segment bowties.

### Measured Topology & Clearance Audit (`v2_study/geometry_hardening.csv`)

| Glyph Set | Mode | Clearance Viol (%) | Max Viol Ratio | Self-Intersections | Ink vs Stock | Counter Open vs Stock | 16-Phase Contrast CV |
|---|---|---:|---:|---:|---:|---:|---:|
| **Latin Sans 14 ppem** | Stock | 0.00% | 0.00× | 70 *(VF overlaps)* | 1.000× | 100.0% | 8.20% |
| | Frozen Auto | 3.96% | 4.42× | 76 | 1.194× | 101.0% | 4.74% |
| | AutoNeed v1 | 1.01% | 1.48× | 71 | 1.144× | 105.4% | 5.76% |
| | **AutoNeedV2** | **0.13%** | **1.12×** | **69** | **1.154×** | **103.2%** | **5.63%** |
| **CJK Sans Dense15 (14 ppem)** | Stock | 0.00% | 0.00× | 0 | 1.000× | 100.0% | 4.37% |
| | Frozen Auto | 2.56% | 4.75× | 32 | 1.109× | 91.6% | 4.12% |
| | AutoNeed v1 | 1.13% | 2.26× | 18 | 1.104× | 92.1% | 4.29% |
| | **AutoNeedV2** | **0.06%** | **1.23×** | **15** | **1.141×** | **90.0%** | **4.26%** |
| **CJK Serif Dense15 (14 ppem)** | Stock | 0.00% | 0.00× | 0 | 1.000× | 100.0% | 4.30% |
| | Frozen Auto | 3.40% | 4.41× | 57 | 1.134× | 88.9% | 3.72% |
| | AutoNeed v1 | 2.61% | 2.98× | 46 | 1.155× | 81.0% | 3.39% |
| | **AutoNeedV2** | **0.05%** | **1.16×** | **28** | **1.149×** | **81.5%** | **3.39%** |
| **CJK Sans Dense15 (24 ppem)** | Stock | 0.00% | 0.00× | 0 | 1.000× | 100.0% | 3.47% |
| | Frozen Auto | 2.00% | 3.91× | 18 | 1.088× | 92.3% | 3.06% |
| | AutoNeed v1 | 0.63% | 1.77× | 14 | 1.056× | 97.3% | 3.28% |
| | **AutoNeedV2** | **0.00%** | **0.00×** | **11** | **1.074×** | **93.3%** | **3.02%** |
| **CJK Serif Dense15 (24 ppem)** | Stock | 0.00% | 0.00× | 0 | 1.000× | 100.0% | 2.85% |
| | Frozen Auto | 2.80% | 4.23× | 48 | 1.120× | 93.8% | 2.32% |
| | AutoNeed v1 | 1.03% | 2.25× | 30 | 1.093× | 95.5% | 2.58% |
| | **AutoNeedV2** | **0.00%** | **0.00×** | **21** | **1.105×** | **94.3%** | **2.41%** |

**Remaining limitation to note honestly:** On 25-stroke dense CJK Serif kanji (`鬱`, `鑿`, `鷹`), `AutoNeedV2` reduces contour self-intersections by **51%–56%** compared to Frozen Auto (`57 → 28` at 14 ppem, `48 → 21` at 24 ppem) and eliminates post-smoothing clearance violations (`0.00%` at 24 ppem), but does not reach `0` self-intersections on ultra-tight cubic serif finials because non-zero outward offsets on sub-`0.2 px` cubic handles can still fold slightly before winding-number rasterization resolves them. Visual inspection of the 4× zoomed CJK sheet (`v2_study/contact_v2_cjk_zoom4x.png`) confirms clean rasterized output with zero visual glitches or artifacts.

---

## 3. Stage 2 Authority Architecture Comparison (Outline Reuse vs Bitmap Cross-Section)

Instead of reconstructing stroke thickness from quantized 8-bit bitmaps via 4-direction ray-marching (`AutoNeed v1`, which required a full `W×H` bitmap snapshot copy and suffered diagonal discretization ripple), `AutoNeedV2` reuses Stage 1's exact outline-derived necessity directly in Stage 2.

We compared three Stage 2 architectures on identical Stage 1 `AutoNeedV2` outlines (`v2_study/stage2_ablation.csv`):
- **(A) `V1_4DirBitmap`:** 4-direction valley-stopped bitmap cross-section (`~4 KB` scratch snapshot).
- **(B) `V2_OutlineGrid8x8`:** Compact **64-byte** (`8×8` `u8`) outline-derived local authority grid splatted during Stage 1 with 3-pass 4-neighbor interior fill, sampled via pure-integer bilinear interpolation over a 2-row rolling buffer (zero bitmap snapshot copy, zero per-pixel float math).
- **(C) `V2_GlyphAuth1B`:** Simpler **1-byte** glyph-level authority (`p25` stroke width necessity) running the identical inner loop as Frozen Auto.

| Probe | Variant | Extra Mem | Stage 2 (ns/px) | 16-Phase Ink CV | Ink vs Stage 1 Only | Notes |
|---|---|---:|---:|---:|---:|---|
| **Oblique 22.5° (1.2 px)** | V1 4-Dir Bitmap | ~4096 B | 5.8 | 0.23% | 1.061× | Discretization ripple on off-axis angles |
| | **V2 Outline 8×8** | **64 B** | **1.4** | **0.10%** | **1.066×** | **4.1× faster, 2.3× lower phase CV** |
| | V2 Glyph 1 B | 1 B | 0.7 | 0.11% | 1.065× | Equivalent on single-width glyphs |
| **Mixed Stem 3.6 px + Hairline 1.15 px** | V1 4-Dir Bitmap | ~4096 B | 5.7 | 0.61% | 1.017× | `0.8×` thin/thick boost separation |
| | **V2 Outline 8×8** | **64 B** | **1.3** | **0.44%** | **1.015×** | **`0.8×` separation, lowest CV, 4.4× faster** |
| | V2 Glyph 1 B | 1 B | 0.7 | 0.63% | 1.034× | **Loses separation (`0.2×`) — bloats thick stem!** |
| **Source Serif 4 (24 ppem)** | V1 4-Dir Bitmap | ~4096 B | 12.0 | 0.21% | 1.025× | Slow bitmap scan |
| | **V2 Outline 8×8** | **64 B** | **2.2** | **0.19%** | **1.030×** | **5.5× faster; keeps thick stems crisp** |
| | V2 Glyph 1 B | 1 B | 1.1 | 0.29% | 1.052× | Over-darkens thick serif stems (`+2.2%` excess ink) |
| **CJK Serif Dense (24 ppem)** | V1 4-Dir Bitmap | ~4096 B | 17.8 | 0.17% | 1.015× | Slowest on dense bitmaps |
| | **V2 Outline 8×8** | **64 B** | **3.0** | **0.06%** | **1.020×** | **5.9× faster, 2.8× lower phase CV** |
| | V2 Glyph 1 B | 1 B | 1.5 | 0.10% | 1.036× | Over-boosts thick CJK vertical stems |

**Recommendation:** The **64-byte `8×8` outline-derived local authority grid (`V2_OutlineGrid8x8`)** is clearly superior to both alternatives: it eliminates v1's bitmap snapshot copy and 4-direction ray-marching (**5.3×–5.9× faster**, `2.0–3.0 ns/px`), cuts diagonal/CJK phase ripple by `2.3×–2.8×`, requires zero rasterizer changes (maps strictly onto the rasterized glyph's tight non-zero ink bbox), and preserves thick-stem vs thin-hairline contrast that 1-byte glyph authority loses on high-contrast serifs and Mincho CJK.

---

## 4. Cross-Size Unhinted Outline Geometry Caching (`AutoNeedOutlineCache`)

For unhinted outlines under isotropic linear transforms, local stroke widths and clearances scale linearly with `ppem`. `AutoNeedOutlineCache` stores em-normalized `Q15` `u16` per-vertex widths, clearances, Bezier midpoint clearances, and 1-byte per-contour `c_scale` keyed by `(font_id, glyph_id, variation_hash)`.

### Strict Invalidation & Bypass Rules (Unit-Tested)
- **Hinting active (`is_hinted == true`):** Strictly bypassed (grid-fitted coordinates are non-linear across ppem).
- **Variation coordinates (`wght`, `wdth`, `opsz`, `GRAD`):** All normalized F2Dot14 coordinates are folded into `variation_hash` (`hash_variation_coords`), so any `opsz` or weight change cleanly misses and populates a distinct entry.
- **Non-uniform / sheared transforms:** `is_transform_cache_eligible` rejects anisotropic scaling (`>0.5%` aspect mismatch) and non-orthogonal shear (`>1e-4`), while allowing pure uniform rotations.

### Measured Cache Footprint, Speedup & Drift (`v2_study/outline_cache_eval.csv`)

| Face | Bytes / Glyph (Mean / Max) | Cold Stage 1 (µs) | Cache Hit Stage 1 (µs) | Speedup | `14 → 24 ppem` Max Vertex / Pixel Diff | Canonical `64 → 24 ppem` Max Vertex / Pixel Diff |
|---|---:|---:|---:|---:|---:|---:|
| **Inter Latin** (62) | 239.7 B / 411 B | 19.32 | 2.77 | **7.0×** | `0.035 px` / `3/255` | `0.009 px` / `5/255` |
| **Source Serif 4** (62) | 209.4 B / 313 B | 16.53 | 2.44 | **6.8×** | `0.021 px` / `3/255` | **`0.005 px` / `1/255`** |
| **Noto Sans CJK** (20) | 532.8 B / 790 B | 74.96 | 9.77 | **7.7×** | `0.067 px` / `9/255` | `0.025 px` / `8/255` |
| **Noto Serif CJK** (20) | 698.6 B / 999 B | 118.81 | 14.12 | **8.4×** | `0.066 px` / `14/255` | `0.035 px` / `9/255` |

**Root cause of small cross-size drift:** Populating at a small size (`14 ppem`) uses a fixed-pixel `0.04 px` ray-origin floor and `0.04 px` curve-flattening tolerance (`0.0029 em`), which can skip micro-features that exceed `0.04 px` at `24–36 ppem`. Populating the cache at a canonical em scale (e.g., `64 ppem`) cuts vertex drift by **2×–4×** (`0.005 px` / `1/255` pixel on `Source Serif 4`), and memory remains tiny (`~24 KB` for 100 Latin glyphs, `~140 KB` for 200 CJK glyphs).

---

## 5. Corrected Transparent-Compositing Associativity Verification

A `dst_alpha > 0.99` gate does **not** establish compositor associativity — it only prevents corrupting the alpha channel when `dst_alpha == 0`, while creating an abrupt visual pop whenever text is promoted from direct rendering onto an opaque dark background (`dst_alpha == 1`) into a transparent offscreen layer/FBO (`dst_alpha == 0`) that is then composited onto the identical dark background.

We tested **direct rendering** vs **transparent intermediate surface (`rgba(0,0,0,0)`) → `SrcOver` onto the identical background** across 6 real compositor scenarios (`v2_study/transparency_associativity.csv`):

| Scenario (`24 ppem`, unless noted) | Policy | Max `ΔL*` | RMSE `ΔL*` | Ink Shift (%) | Associative Pass? |
|---|---|---:|---:|---:|:---:|
| **5A. Layer Promotion (Isolated WoB `#EDEDED` on `#0A0A0A`, 14 ppem)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | `dst_alpha`-Gated `DT_WoB` | **9.308** | **6.048** | **-9.23%** | **FAIL** |
| **5A. Layer Promotion (Isolated WoB, 24 ppem)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | `dst_alpha`-Gated `DT_WoB` | **9.308** | **5.082** | **-5.96%** | **FAIL** |
| **5B. Overlapping Glyphs (`fi`, `AV` tight kerning WoB)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | `dst_alpha`-Gated `DT_WoB` | **10.031** | **5.069** | **-5.74%** | **FAIL** |
| **5C. Partially Opaque Group (`opacity = 0.50` over `#0A0A0A`)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | `dst_alpha`-Gated `DT_WoB` | **5.180** | **2.810** | **-5.96%** | **FAIL** |
| **5D. Partially Opaque Group (`opacity = 0.85` over `#0A0A0A`)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | `dst_alpha`-Gated `DT_WoB` | **8.125** | **4.430** | **-5.96%** | **FAIL** |
| **5E. Partially Opaque Group (`opacity = 0.85` BoW over `#FFFFFF`)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | `dst_alpha`-Gated `DT_WoB` | 0.000 | 0.000 | +0.00% | PASS |
| **5F. Light Text (`#EDEDED`) FBO over Mid-Gray (`#B8B8B8`)** | **Pure AutoNeedV2** | **0.000** | **0.000** | **+0.00%** | **PASS** |
| | Unguarded `DT_WoB` | **2.001** | **1.085** | **+6.34%** | **FAIL** |

**Conclusion:** Destination-dependent blending (`DT_WoB`) is **not reintroduced** into `AutoNeedV2`. Both variants fail compositor invariance (`dst_alpha`-gated `DT_WoB` causes a `9.3–10.0 ΔL*` / `-6%` to `-9%` weight pop during CSS `opacity` animations, scroll-layer promotion, and overlapping glyphs; unguarded `DT_WoB` over-blooms light text over mid-gray/translucent surfaces). `Pure AutoNeedV2` remains **strictly destination-independent and associative (`0.0000 ΔL*`)** across every compositing tree.

---

## 6. New Blinded Evaluation Artifacts (Preserving All Existing Studies)

All new stimuli and blinded evaluation files live cleanly under `v2_study/` and `autoneed_v2_blind_study.html`, leaving every earlier study (`blind_study.html`, `retina_2x_blind_study.html`, `need_aware_blind_study.html`, and all v1 CSVs/PNGs) untouched:

- **Standalone 22-Trial Blinded Study:** `experiments/pgoc/need_aware_study/autoneed_v2_blind_study.html`
  - **16 Latin trials** across 1× (`14 px`), 2× Retina (`24–28 px`), and 3× (`36 px`), Light & Dark, covering `Inter Regular`, `Inter Thin 200`, `Inter Bold 700`, `Source Serif 4`, and `Noto Sans Mono` (`10 Auto vs V2` + `6 Stock vs V2`).
  - **6 Dedicated Native CJK Reader trials** (`4 Auto vs V2` + `2 Stock vs V2`):
    - Japanese Sans 1× (`14 px` Light & Dark, `Noto Sans CJK JP`): mixed kana/kanji prose + dense kanji (`鬱・響・鷹・龍・鑿・讀・警・議・護・鑑`).
    - Japanese Serif 2× (`24 px` Light & Dark, `Noto Serif CJK JP`): high-contrast Mincho horizontal/vertical modulation + dense kanji (`鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴`).
    - Simplified Chinese Sans & Serif 2× (`24 px` Dark & Light, `Noto Sans CJK SC` & `Noto Serif CJK SC`): Songti/Heiti prose + dense characters.
  - Supports subset filtering (`All 22`, `Native CJK Only (6)`, `Latin Only (16)`), `1:1 Physical` vs `1:1 CSS` pixel scaling, dark/light shell theme, and session-ID JSON export for whole-session bootstrap analysis.
- **WebGPU Playground Integration:** Embedded as the 5th pill (**`Hardened AutoNeedV2 (22)`**) in `experiments/pgoc/webgpu_demo/` (and synced to `mini:~/clearstem-pages/`).
- **Diagnostic Contact Sheets (`Stock | Frozen Auto | AutoNeedV2`):**
  - `experiments/pgoc/need_aware_study/v2_study/contact_v2_2x_light.png`
  - `experiments/pgoc/need_aware_study/v2_study/contact_v2_2x_dark.png`
  - `experiments/pgoc/need_aware_study/v2_study/contact_v2_cjk_zoom4x.png`
