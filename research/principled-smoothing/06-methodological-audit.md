# Phase 6: Methodological Correction & Independent Baseline Audit

> **Purpose:** Independent, adversarial audit of every baseline reproduction, experimental control, invariant claim, and implementation detail in PR #14 prior to any production library integration. All audit experiments were implemented in a separate hardened harness ([`harness/audit_harness.c`](harness/audit_harness.c)) and validated on a **brand-new, strictly unseen 24-face corpus** ([`results/unseen_audit_manifest.tsv`](results/unseen_audit_manifest.tsv)) with **zero parameter retuning** against either the original 25-face held-out set or the new 24-face unseen set.

---

## Executive Verdict (No Spin)

Before discussing individual audit items, here are the direct, evidence-grounded answers to the three central engineering questions:

1. **Does PGOC (`A6_pgoc_c2`) still outperform the properly reproduced baselines?**
   - **Against exact shipping Clearstem (`A4_shipping_coretext`, verified `0/4096` LUT diff vs `main`):** **Yes, clearly.** On the brand-new 24-face unseen corpus (`10–32 ppem`), `A6_pgoc_c2` cuts `WoB/BoW` polarity asymmetry from **`1.482` → `1.230`**, cuts 4-connected counter hole loss from **`18.34%` (`221` glyphs, p10 CArea `0.00`) → `11.37%` (`132` glyphs, p10 CArea `0.68`)**, fixes Retina/display under-weighting (`20–28 ppem`: `0.955` vs `0.919`; `32 ppem`: `0.957` vs `0.904`), cuts `Red on Green` chromatic error (`ΔE = 12.86` vs `18.97`), and preserves native pixel-aligned fonts (`8/8` byte-exact at `10/20/30 ppem` vs `0/8` for `A4`). However, the factorial control `B8_pgoc_ship_lut` (`WoB/BoW = 1.525`, `HLoss = 19.23%`) proves that **most of `A6`'s polarity and chromatic advantage over `A4` comes from replacing `SkMaskGamma(1.8, 0.25)` with `C2`**, while `G4`'s geometry contributes the counter protection and smooth Retina taper.
   - **Against actual PR #13 (`A5a_pr13_encoded`, real encoded-space blending — NOT the buggy v1 `A5b_pr13_linear`):** **Mixed — not a clean sweep.** Fixing PR #13 to its real `clearstem_cairo_state == 4` encoded-sRGB blending completely invalidates v1's claim that PR #13 has catastrophic `2.18×` polarity asymmetry. Actual `A5a_pr13_encoded` achieves **`WoB/BoW = 1.232`** (virtually tied with `A6`'s `1.230`), **better** phase stability (`0.87%` vs `1.50%`), **higher** sharpness (`ShH = 0.556` vs `0.521`), and **far lower** BoW hole loss (`0.89%` vs `11.37%`). `A6_pgoc_c2` beats `A5a_pr13_encoded` on **artistic weight fidelity** (`Ink/GT = 0.953` vs `A5a`'s systematic **`+12.7%` over-bolding**, rising to **`+23.6%` on Thin/ExtraLight** and `+15.0%` at `32 ppem`), **open-counter shrinkage** (median `CArea = 1.00` vs `A5a`'s `0.93`), **`1×` vs `5×` glyph cache**, **chromatic/alpha compositing** (`Red/Green ΔE = 12.86` vs `18.90`; `50% alpha BoW ΔE = 5.29` vs `11.25`), and **pixel-font preservation** (`8/8` vs `0/8`).
   - **Against stock sRGB (`B1_stock_srgb` unhinted, `B2_stock_slight_srgb` hintslight):** **No on achromatic metrics alone.** Stock sRGB beats `A6_pgoc_c2` on every achromatic grayscale metric (`Ink/GT = 0.971/0.990`, `WoB/BoW = 1.056/1.052`, `PhCV = 1.27%/1.19%`, `ShH = 0.551/0.599`, `HLoss = 0.00%/5.50%`, `s2 = 0.02 µs`). The justification for moving beyond `C0_sRGB` is **not** achromatic black-on-white accuracy — it is quantified by Audit Item 4: sRGB causes severe **chromatic dark-fringing** (`Red/Green Mean ΔE = 18.90`, `-56.5%` linear luminance trough; `Cyan/Red ΔE = 15.32`; `Amber/Dark ΔE = 16.54`) and **broken semi-transparent / 2-pass compositing** (`ΔE = 11.25` at 50% alpha; `2-pass ΔE = 19.36–30.12`), and linear-light GPU pipelines (`B4_stock_linear`) collapse without optical compensation (`Ink/GT = 0.703`, `WoB/BoW = 2.053`, `HLoss = 50.25%`).

2. **Which trade-offs remain?**
   - **`C2` is a pragmatic compromise, not true linear light:** With `γ_eff ∈ [1.10, 1.55]`, `C2` reduces sRGB's worst chromatic and transparency errors by `25–53%` (`Red/Green ΔE: 18.90 → 12.86`, `50% alpha BoW: 11.25 → 5.29`), but still leaves `ΔE = 8.5–16.8` error vs exact linear light (`C1`), and its `γ = 1.55` BoW lightening still breaks `11.37%` of marginal thin-walled counters (especially high-contrast Songti CJK, CFF bold serifs, and Thai).
   - **Stage-2 CPU cost is `~3.1 µs/glyph` (not `1.1 µs` net over `A4`):** `G4` is `3.3×` slower than `A4`'s metadata lookup (`0.93 µs`) because it flattens curves and pairs H/V segments, though it is zero-allocation (`0` heap allocs) and `39×` faster than the `G3` oracle (`119 µs`).
   - **Individual-glyph oracle gap:** While `G4` tracks the `G3` oracle within `0.004` in corpus mean `Ink/GT`, per-glyph paired discrepancy `|G4 − G3|` has `p50 = 0.015`, `p90 = 0.043`, `p99 = 0.098`, and **`max = 0.164`** on small complex non-Latin/italic glyphs at `10 ppem`.
   - **`H2` continuous-Y still jumps `~2.06 px` at `10–14 ppem`:** `A7`'s entire horizontal sharpness advantage (`+0.046` at `10–16 ppem`) comes from `H2` (borrowing FreeType `FT_LOAD_TARGET_LIGHT`), NOT from PGOC geometry, and in the `10–14 ppem` full-snap zone `H2` inherits `H1`'s discrete auto-hinter jumps (`2.06 px` max per `0.25 ppem` step vs `0.27 px` for `H0`).
   - **Per-glyph pixel-grid detection has `0.03%` false positives (`5 / 16,224`):** Rectangular ordinary glyphs (`ו`, bars) can trigger per-glyph `f_grid >= 0.82`. Face/strike-level aggregation eliminates all false positives (`0 / 936` strikes), and non-integer scales of pixel fonts (`Unbroken @ 14 ppem`) still require explicit opt-out.

3. **Would a simpler algorithm be preferable upstream?**
   - **Yes — for an initial upstream rasterizer proposal, `A9_simple_hyd_c2` (hydraulic width `w = 2|A|/P` + hole-clearance cap, dropping H/V segment pairing) is dramatically simpler (~50% less code, zero segment-pairing tables) and lands within `0.001–0.003` of full PGOC on `Ink/GT`, `WoB/BoW`, and `ShH/ShV`.**
   - Full PGOC (`A6`) earns its extra H/V segment-pairing complexity **only** where high-contrast/thin faces matter: across all three corpora (dev, held-out, unseen), H/V pairing consistently cuts hole loss by **`2.5–4.3 pp`** overall — and by **over half (`16.46% → 7.90%`) on Thin/ExtraLight** and **`15.10% → 10.87%` on Optical-Size Caption/Display serifs** — because it separates thin horizontal hairlines (`w_y`) from thick vertical stems (`w_x`).
   - **Recommended upstream decomposition:** Do **not** pitch monolithic `G4 + H2 + C2` as one giant patchset. Propose **independent, minimal upstream pieces**:
     1. **Compositors (`Qt6`, `Cairo`, `GTK4`, `Skia`):** Foreground-luminance-coupled `1×`-cache blending (`C2` or parameterized `SkMaskGamma`) — yields the single largest cross-toolkit and polarity-parity gain on its own.
     2. **FreeType / Skrifa:** Start maintainer dialogue with the **simple hydraulic + hole-clearance law (`A9`)** (uniform across TT/CFF/CFF2, zero `OS/2` dependency, smooth `w_0` taper) and present H/V anisotropic pairing (`G4`) as an empirically quantified optional refinement for high-contrast/thin faces (`-8.6 pp` hole loss on Thin).
     3. **Pixel-font opt-out:** Standardize explicit `opticalcompensation=none` (Fontconfig / toolkit option) plus **face/strike-level** grid detection (`0/936` FPs), not per-glyph heuristic switching.
     4. **Keep `H2` strictly optional / separate** because of its `10–14 ppem` fractional-ppem jump behavior and dependence on `linearHoriAdvance`.

---

## Item-by-Item Audit Findings (All 12 Review Items)

### Items 1 & 2 — Exact Reproduction of Shipping Clearstem (`A4`) and Actual PR #13 (`A5a`)

Source inspection of `main` and `origin/experiment/adaptive-macos-smoothing` revealed **two serious fidelity bugs** in v1 [`harness/ref_renderer.c`](harness/ref_renderer.c) that distorted both Clearstem baselines:

| Baseline | v1 Bug in `ref_renderer.c` | Corrected Implementation in `audit_harness.c` | Verification Against Production Source |
|---|---|---|---|
| **`A4_shipping_coretext`** (`main`) | 1. Multiplied `scaled_stem_px * (y_mpx / 1000)` instead of treating `y_mpx` as `1/1000 px`.<br>2. Blended directly in `γ = 1.8` space on actual `bg` instead of building Cairo's `SkMaskGamma` uint8 LUT + sRGB over. | Exact verbatim port of `main:patches/freetype2/0004-clearstem-stem-darkening-and-gamma.patch` (`tt_compute_darkening_26_6`, `sx = (y_mpx*64+500)/1000`, `sy = (sx*2+1)/3`, non-centered `FT_Outline_EmboldenXY`) + verbatim 16-bucket uint8 `SkTMaskGamma(1.8, 0.25)` LUT from `main:patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch` followed by encoded sRGB Porter-Duff over. **Production parity caveat (CFF):** `audit_harness.c` applied this TrueType darkening function uniformly to CFF faces as well; actual shipping `main` runs FreeType's native CFF stem darkener (`cff:no-stem-darkening=0`, reading Private-dict `stdHW`/`stdVW`) on CFF outlines. True dual-library CFF production parity is measured in PR #15 (`experiment/pgoc-optical-compensation`, `CoreText_ProdParity`: CFF `dx = 0.166 px, Ink/GT = 0.959` vs TT `dx = 0.159 px, Ink/GT = 0.944`). | **Bit-exact LUT parity:** `0 / 4,096` byte differences across all 16 buckets × 256 alpha values (`bucket 0: 64→46, 128→94, 192→151`; `bucket 15: 64→118, 128→174, 192→218`). **TrueType darkening parity:** exact vs `main` `ttgload.c`. **CFF darkening parity:** approximated by TT model here; exact native FreeType CFF parity verified separately in PR #15. |
| **`A5a_pr13_encoded`** vs **`A5b_pr13_linear`** (PR #13) | 1. Paired PR #13's geometry with `COMP_C1_LINEAR`, inflating `WoB/BoW` to `2.00–2.18×`! Actual PR #13 sets `clearstem_cairo_state = 4`, disabling Cairo's LUT completely so compositing is **plain encoded sRGB (`C0`)**.<br>2. Used sRGB luma instead of linear Rec.709 luminance `(int)(4*y_lin + 0.5)` and capped `dx` instead of applying `limit = min(n_contours>=8 ? 0.5 : 1.0, min_span_26_6 / 160.0)` multiplicatively. | Implemented **both** `A5a_pr13_encoded` (exact PR #13: linear Rec.709 5-bucket dilation + multiplicative `span/160` limit + **encoded sRGB blending**) and `A5b_pr13_linear` (same geometry + linear-light blending) independently. | Matches `origin/experiment/adaptive-macos-smoothing`: `patches/freetype2/0005-clearstem-macos-experimental.patch` & `patches/cairo/0002-clearstem-macos-experimental.patch`. |

---

### Item 3 — Complete Factorial Controls (Brand-New Unseen 24-Face Corpus)

To separate hinting (`H0/H1/H2`), geometry (`G0/G1/G2/G3/G4/G5`), and compositing (`C0/C1/ShipLUT/C2/C3`), we evaluated **16 configurations** on a brand-new, strictly unseen 24-face corpus ([`results/unseen_audit_manifest.tsv`](results/unseen_audit_manifest.tsv), zero overlap with the 69 dev or 25 held-out faces; includes CFF serifs/mono, `SourceSerif4` Caption/Display/ExtraLight, `GeistMono` ExtraLight/Black, `JetBrainsMono` Bold/Italic, `Liberation` Mono/Sans, `AdwaitaMono` Italic, `iAWriterDuospace`, `InterVariable-Italic`, Arabic Kufi Bold, Tamil, Bengali, Thai Black, Armenian, Georgian, CJK Thin & Black).

![Audited Factorial and Exact Baseline Comparison on 24 Strictly Unseen Faces](charts/audited_factorial_unseen.png)

#### Full Factorial Table — Brand-New Unseen 24 Faces × 8 Sizes (`10–32 ppem`, [`results/audit_factorial_unseen.csv`](results/audit_factorial_unseen.csv))

| Config | Hint | Geom | Comp | `LinAdv` | `HntAdv` | `PhCV%` ↓ | `Ink/GT` (`1.0`) | `WoB/BoW` (`1.0`) | `ShH` ↑ | `ShV` ↑ | `HLoss%` ↓ | `CArea` (`1.0`) | `Aper` | `dx` | `s1` µs | `s2` µs | `rs` µs | `cp` µs | Allocs | Cache |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`B1_stock_srgb`** | H0 | G0 | C0 sRGB | `0.000` | `0.000` | `1.27%` | `0.971` | `1.056` | `0.551` | `0.569` | `0.00%` | `1.000` | `1.000` | `0.000` | `1.4` | `0.02` | `1.9` | `7.9` | `0` | `1×` |
| **`B2_stock_slight_srgb`** | H1 | G0 | C0 sRGB | `0.000` | `0.504` | `1.19%` | `0.990` | `1.052` | **`0.599`** | **`0.579`** | `5.50%` | `1.365` | `1.047` | `0.000` | `10.4` | `0.02` | `1.9` | `7.4` | `0` | `1×` |
| **`B3_cont_y_only_srgb`** | H2 | G0 | C0 sRGB | `0.000` | `0.500` | `1.22%` | `0.986` | `1.054` | `0.573` | `0.576` | `3.61%` | `1.268` | `1.043` | `0.000` | `3.8` | `0.02` | `1.8` | `7.7` | `0` | `1×` |
| **`B4_stock_linear`** | H0 | G0 | C1 Lin | `0.000` | `0.000` | `3.34%` | `0.703` | `2.053` | `0.481` | `0.519` | `50.25%` | `0.584` | `0.975` | `0.000` | `1.5` | `0.02` | `1.8` | `11.9` | `0` | `1×` |
| **`A3_coverage_only`** | H0 | G0 | C3 Cov | `0.000` | `0.000` | `2.41%` | `0.850` | `1.604` | `0.464` | `0.488` | `34.69%` | `0.735` | `0.986` | `0.000` | `1.5` | `0.02` | `1.8` | `12.6` | `0` | `1×` |
| **`B5_g0_c2_only`** | H0 | G0 | C2 FgG | `0.000` | `0.000` | `2.03%` | `0.855` | `1.255` | `0.507` | `0.532` | `27.12%` | `0.804` | `0.981` | `0.000` | `1.5` | `1.91` | `1.8` | `12.4` | `0` | `1×` |
| **`B6_pgoc_srgb`** | H0 | G4 | C0 sRGB | `0.000` | `0.000` | `0.88%` | `1.076` | `1.049` | `0.560` | `0.577` | `0.92%` | `1.439` | `1.046` | `0.137` | `1.5` | `3.12` | `1.9` | `8.0` | `0` | `1×` |
| **`B7_pgoc_linear`** | H0 | G4 | C1 Lin | `0.000` | `0.000` | `2.57%` | `0.792` | `1.924` | `0.505` | `0.541` | `42.70%` | `0.669` | `0.992` | `0.137` | `1.5` | `2.94` | `1.8` | `12.2` | `0` | `1×` |
| **`B8_pgoc_ship_lut`** | H0 | G4 | ShipLUT | `0.000` | `0.000` | `1.76%` | `0.914` | `1.525` | `0.511` | `0.537` | `19.23%` | `0.872` | `0.988` | `0.137` | `1.5` | `2.87` | `1.8` | `9.0` | `0` | `1×` |
| **`A4_shipping_coretext`** | H0 | G1 | ShipLUT | `0.000` | `0.000` | `1.57%` | `0.947` | `1.482` | `0.524` | `0.546` | `18.34%` | `0.974` | `1.093` | `0.162` | `1.5` | `0.93` | `1.8` | `8.8` | `0` | `1×` |
| **`A5a_pr13_encoded`** | H0 | G2 | C0 sRGB | `0.000` | `0.000` | **`0.87%`** | `1.127` | `1.232` | `0.556` | `0.578` | `0.89%` | `1.526`* | `1.060` | `0.219` | `1.5` | `1.22` | `1.9` | `8.0` | `0` | **`5×`** |
| **`A5b_pr13_linear`** | H0 | G2 | C1 Lin | `0.000` | `0.000` | `2.58%` | `0.838` | `2.175` | `0.508` | `0.541` | `37.73%` | `0.700` | `0.986` | `0.219` | `1.5` | `1.19` | `1.8` | `12.3` | `0` | **`5×`** |
| **`A6_pgoc_c2`** | H0 | G4 | C2 FgG | `0.000` | `0.000` | `1.50%` | `0.953` | `1.230` | `0.521` | `0.545` | `11.37%` | `0.939` | `0.985` | `0.137` | `1.5` | `3.07` | `1.8` | `12.8` | `0` | `1×` |
| **`A7_pgoc_cont_y_c2`** | H2 | G4 | C2 FgG | `0.000` | `0.500` | `1.39%` | `0.970` | `1.219` | `0.544` | `0.551` | `9.56%` | `1.211` | `1.024` | `0.136` | `5.0` | `2.72` | `1.9` | `12.8` | `0` | `1×` |
| **`A9_simple_hyd_c2`** | H0 | G5 | C2 FgG | `0.000` | `0.000` | `1.57%` | `0.950` | `1.231` | `0.520` | `0.544` | `13.89%` | `0.907` | `0.983` | `0.149` | `1.5` | `2.92` | `1.9` | `12.8` | `0` | `1×` |
| **`A8_g3_ref_opt_c2`** | H0 | G3 | C2 FgG | `0.000` | `0.000` | `1.45%` | `0.957` | `1.231` | `0.521` | `0.545` | `11.20%` | `0.952` | `0.994` | `0.130` | `1.6` | `119.0` | `2.2` | `12.8` | `0` | `1×` |

*\*Note on aggregate `CArea > 1.0` for `B2`, `B3`, `B6`, `A5a`, `A7`: aggregate `CArea` divides total candidate counter pixels by total reference (`B1`) counter pixels. When emboldening or hinting closes a thin stroke wall that was `< 128` ink in `B1`, newly enclosed counter pixels push the aggregate ratio above `1.0`. On glyphs that already had open counters in `B1` (Item 12 glyph-level `CArea[p50]` below), `A5a_pr13_encoded` actually **shrinks** median counter area to `0.93`, while `A6_pgoc_c2` preserves `1.00`.*

#### Unseen Subgroup Breakdown (Where PGOC's H/V Geometry Matters Most)

| Subgroup (Unseen 24 Faces) | `B1 sRGB` (Ink / WoB / HLoss) | `A4 ShipCT` (Ink / WoB / HLoss) | `A5a PR#13` (Ink / WoB / HLoss) | `A6 PGOC+C2` (Ink / WoB / HLoss) | `A9 SimpleHyd` (Ink / WoB / HLoss) |
|---|---:|---:|---:|---:|---:|
| **Thin / ExtraLight** (`n=24`) | `0.936 / 1.118 / 0.0%` | `0.983 / 1.959 / 22.6%` | **`1.236`** `/ 1.427 / 0.0%` | `0.915 / 1.460 /` **`7.9%`** | `0.887 / 1.468 / 16.5%` |
| **Optical Size Caption/Display** (`n=16`) | `0.964 / 1.063 / 0.0%` | `0.947 / 1.562 / 39.6%` | `1.158 / 1.282 / 0.0%` | `0.945 / 1.265 /` **`10.9%`** | `0.950 / 1.265 / 15.1%` |
| **Heavy / Black / Bold** (`n=64`) | `0.981 / 1.037 / 0.0%` | `0.932 / 1.336 / 18.5%` | `1.084 / 1.163 / 1.2%` | `0.955 / 1.160 / 10.6%` | `0.961 / 1.159 / 9.9%` |
| **CFF Serifs / Mono** (`n=32`) | `0.979 / 1.043 / 0.0%` | `0.938 / 1.389 / 22.2%` | `1.104 / 1.193 / 0.5%` | `0.959 / 1.184 / 14.2%` | `0.961 / 1.184 / 17.1%` |
| **Non-Latin (7 scripts)** (`n=64`) | `0.969 / 1.059 / 0.0%` | `0.937 / 1.503 / 18.3%` | `1.117 / 1.226 / 0.7%` | `0.945 / 1.240 / 15.7%` | `0.946 / 1.241 / 17.4%` |

**Causal attribution proved by the factorial controls:**
- **`B5_g0_c2_only` vs `A6_pgoc_c2` (`G0` → `G4` under `C2`):** Adding `G4` geometry on top of `C2` recovers BoW ink (`0.855 → 0.953`), cuts phase CV (`2.03% → 1.50%`), cuts hole loss by more than half (`27.12% → 11.37%`), and lifts `CArea` (`0.804 → 0.939`).
- **`B8_pgoc_ship_lut` vs `A6_pgoc_c2` (`ShipLUT` → `C2` under `G4`):** Replacing shipping `SkMaskGamma(1.8, 0.25)` with `C2` is what cuts `WoB/BoW` from `1.525 → 1.230` and hole loss from `19.23% → 11.37%`!
- **`B1` → `B3` vs `A6` → `A7` (effect of `H2` continuous-Y):** `B3_cont_y_only_srgb` (`ShH@10–16 = 0.557` vs `B1`'s `0.513`, `+0.044`) and `A7_pgoc_cont_y_c2` (`ShH@10–16 = 0.526` vs `A6`'s `0.480`, `+0.046`) prove that **100% of `A7`'s horizontal sharpness gain comes from `H2` (FreeType slight hinting), not from PGOC geometry**.

---

### Item 4 — Quantifying Stock sRGB Chromatic, Transparency & Layered Compositing Errors

Instead of dismissing `B1_stock_srgb` qualitatively, [`results/audit_chromatic.csv`](results/audit_chromatic.csv) sweeps all 254 partial coverage levels `α ∈ [1/255, 254/255]` across 8 controlled scenarios (achromatic, complementary RGB fringes, UI colors, 50% semi-transparent text, and 2-pass layered alpha compositing), measuring exact **CIE $\Delta E_{76}$**, **max $\Delta E_{76}$**, **mid-coverage (`α = 0.5`) linear luminance error %**, and **2-pass layered $\Delta E_{76}$** against true physical linear light (`C1_Linear_GT`).

![Chromatic and Semi-Transparent Compositing Error Comparison](charts/audit_chromatic_deltaE.png)

| Scenario | `C0_sRGB` (Mean ΔE / Max / MidLum / 2-Pass) | `Ship SkMaskGamma LUT` | `C2_PGOC_FgGamma` | `C3_CovOnly` (Linear+Curve) |
|---|---:|---:|---:|---:|
| **`Red_on_Green_fringe`** | `18.90 / 25.92 / -56.5% / 23.03` | `18.97 / 26.47 / -56.9% / 23.47` | `12.86 / 18.26 / -38.8% / 17.86` | **`9.02 / 13.09 / -5.3% / 11.22`** |
| **`Cyan_on_Red_fringe`** | `15.32 / 22.80 / -52.0% / 12.05` | `13.52 / 21.25 / -35.3% / 12.43` | `12.24 / 18.66 / -41.4% / 9.63` | **`2.76 / 4.70 / +3.4% / 2.28`** |
| **`Blue_on_White_UI`** | `10.72 / 16.19 / -20.8% / 13.98` | `11.05 / 16.71 / -21.8% / 14.44` | `8.47 / 12.79 / -17.8% / 12.07` | **`4.88 / 6.58 / -10.2% / 8.21`** |
| **`Amber_on_Dark_UI`** | `16.54 / 26.14 / -43.4% / 10.67` | `7.79 / 13.89 / -19.3% / 1.38` | `12.47 / 20.51 / -33.2% / 7.15` | **`2.42 / 4.88 / +6.6% / 1.71`** |
| **`SemiTransp_50pct_BoW`** | `11.25 / 21.61 / -30.3% / 19.36` | `6.45 / 19.93 / -15.7% / 9.72` | `5.29 / 8.61 / -16.2% / 10.03` | **`3.03 / 4.28 / -11.2% / 7.04`** |
| **`SemiTransp_50pct_RGB`** | `10.03 / 13.71 / -27.2% / 13.60` | `9.93 / 13.60 / -27.6% / 13.24` | `6.73 / 8.71 / -20.0% / 7.88` | **`2.94 / 4.27 / -1.1% / 5.96`** |
| **`BoW_achromatic`** | `19.27 / 30.61 / -57.4% / 30.12` | `8.24 / 12.86 / -28.4% / 13.83` | `10.90 / 16.97 / -36.1% / 17.94` | `9.72 / 11.85 / -33.8% / 17.54` |
| **`WoB_achromatic`** | `19.27 / 30.61 / -57.0% / 11.87` | `4.65 / 8.05 / -15.7% / 1.55` | `16.80 / 27.05 / -50.7% / 10.04` | **`0.00 / 0.00 / +0.0% / 0.00`** |

**Honest takeaway:**
- `C0_sRGB` (and therefore `B1`, `B2`, and `A5a_pr13_encoded`) produces severe dark chromatic fringing (`ΔE = 15–19`, over `-50%` luminance dip at edges) and severe 2-pass alpha darkening (`ΔE = 19–30`).
- Shipping Clearstem's `SkMaskGamma` LUT **cannot** fix chromatic fringing because it warps scalar alpha before sRGB Porter-Duff blending (`Red/Green ΔE = 18.97` and `Blue/White ΔE = 11.05` are actually *worse* than stock sRGB!).
- `C2_PGOC_FgGamma` genuinely reduces sRGB's worst chromatic and transparency errors by `25–53%`, **but** because `γ_eff ∈ [1.10, 1.55]` stops well short of `2.2`, it is still an intermediate perceptual compromise — not linear-light exactness (`C3_CovOnly` achieves `2.4–9.0` ΔE because it blends in true linear light, though at the cost of blurred edges and `1.60×` WoB/BoW without geometry compensation).

---

### Item 5 — Independent Layout / Advance Metrics Audit

In v1 `ref_renderer.c`, `adv_err` was assigned `0.0` by construction. In `audit_harness.c`, we separated the two concepts explicitly:
- **Unhinted outlines (`H0`):** Horizontal advances are **preserved by construction** (`0.000000 px`), because `G0–G5` never modify advance metrics and emboldening is centered (`Translate(-dx/2, -dy/2)`).
- **Light-hinted / Continuous-Y outlines (`H1`, `H2`):** Independently queried from FreeType's `FT_Load_Glyph(..., FT_LOAD_TARGET_LIGHT)` across all 118 faces (`dev + heldout + unseen`):
  - **`|linearHoriAdvance / 65536 − design_adv_px|`:** max **`0.000203 px`** (16.16 fixed-point rounding only — layout-invariant *provided* the caller reads `linearHoriAdvance`!).
  - **`|metrics.horiAdvance / 64 − design_adv_px|`:** max **`0.507812 px`** (integer pixel rounding — callers that mistakenly read rounded `horiAdvance` under `FT_LOAD_TARGET_LIGHT` incur up to half-pixel layout drift per glyph!).

---

### Item 6 — Hardened 4-Connected Counter Topology & Aperture Preservation

Replaced v1's centroid-luminance heuristic with an exact 1:1 port of Clearstem's hardened `count_open_counters()` (4-connected exterior flood fill on composited BoW output `ink = round((1 − Y_srgb) * 255) < 128`, counting distinct interior holes, exact open pixel area, and semi-open aperture pixels inside the ink bounding box).

**Key diagnostic finding (expanded in PR #15 with explicit geometric vs optical split):** Under composited BoW thresholding (`ink >= 128`), a counter hole can be lost in **two distinct physical ways** — which must be reported separately rather than conflated as "counter destruction":
1. **Threshold-dependent optical stroke breakage (dominant cause under gamma/linear compositors):** Gamma or linear-light BoW thinning lightens a thin stroke wall below `ink = 128`, causing the 4-connected exterior flood fill to leak into the counter even though the outline geometry itself did NOT plug the hole. Follow-up split measurements in PR #15 (`experiment/pgoc-optical-compensation`) confirm that **`CoreText_ProdParity`** has only **`2.65%` geometric counter destruction (`cov >= 128`)** vs **`18.63%` optical stroke breakage**, **`PGOC+C2`** has **`1.71%` geometric destruction** vs **`13.08%` optical breakage**, and **`PGOC+Linear`** has **`1.71%` geometric destruction** vs **`49.57%` optical breakage**!
2. **True geometric counter destruction / collapse (over-emboldening or snapping on `cov >= 128`):** Excess dilation or hinting physically closes a counter before compositing (`Stock_Slight_sRGB`: `6.07%`; `CoreText_ProdParity`: `2.65%`; `PGOC`: `1.71%`; `PGOC_0.35_sRGB`: `0.77%`).

**Compositor feasibility update (PR #15):** Follow-up testing of `C2` on transparent offscreen FBOs (`experiment/pgoc-optical-compensation`) also confirmed that **actual-background-dependent `C2` is NOT upstream-ready** (requires GPU destination readback and causes `17.17 ΔE` dark halos on transparent surfaces). Only a cacheable 1D pre-blend LUT (`C2_LUT_1D`, matching `SkMaskGamma`'s architecture) or standard linear-light / sRGB compositors are cleanly upstreamable.

---

### Item 7 — Exact Byte-Level (`0` Tolerance) Pixel-Font Audit Over Union Bounds

Tested `Unbroken-Regular.ttf` across **4 sizes (`10, 20, 30` native integer multiples + `14` non-integer)** × **4 fractional X origins (`0.00, 0.25, 0.50, 0.75 px`)** × **both polarities (`BoW`, `WoB`)**, comparing every uint8 RGB byte over the **union** of reference (`B1_stock_srgb`) and candidate bounding boxes with **strict `0` tolerance** ([`results/audit_pixel_exact.csv`](results/audit_pixel_exact.csv)):

| Architecture | `10 ppem` (8 cases) | `20 ppem` (8 cases) | `30 ppem` (8 cases) | `14 ppem` off-grid (8 cases) |
|---|---|---|---|---|
| `B1_stock_srgb` (ref) | `8/8` (`0` diff, max `0`) | `8/8` (`0` diff, max `0`) | `8/8` (`0` diff, max `0`) | `8/8` (`0` diff, max `0`) |
| `B2_stock_slight_srgb` | `0/8` (`3–6 px`, max `16`) | `0/8` (`11–12 px`, max `52`) | `0/8` (`17 px`, max `76`) | `0/8` (`233 px`, max `128`) |
| `B3_cont_y_only_srgb` | `0/8` (`3–6 px`, max `16`) | `0/8` (`10–12 px`, max `8`) | `8/8` (`0` diff, `λ_y=0`) | `0/8` (`233 px`, max `124`) |
| `B4_stock_linear` | `0/8` (`217–482 px`, max `73`) | `0/8` (`544–951 px`, max `73`) | `0/8` (`857+ px`, max `73`) | `0/8` (`769 px`, max `73`) |
| `A4_shipping_coretext` | `0/8` (`445–672 px`, max `157`) | `0/8` (`952–1174 px`, max `135`) | `0/8` (`1109+ px`, max `64`) | `0/8` (`888 px`, max `143`) |
| `A5a_pr13_encoded` | `0/8` (`621–678 px`, max `107`) | `0/8` (`1350–1615 px`, max `139`) | `0/8` (`2099+ px`, max `129`) | `0/8` (`936–1072 px`, max `111`) |
| **`A6_pgoc_c2`** | **`8/8` (`0` diff, max `0`)** | **`8/8` (`0` diff, max `0`)** | **`8/8` (`0` diff, max `0`)** | `0/8` (`922–950 px`, max `54`) |
| **`A7_pgoc_cont_y_c2`** | **`8/8` (`0` diff, max `0`)** | **`8/8` (`0` diff, max `0`)** | **`8/8` (`0` diff, max `0`)** | `0/8` (`956–979 px`, max `126`) |

**Honest conclusion:** Bit-exact `0`-byte preservation holds across all 4 fractional origins and both polarities whenever scaled vertices land on integer pixel boundaries (`10, 20, 30 ppem`), and **does not** fire on non-integer scales (`14 ppem`) where the scaled grid is `1.4 px` — reinforcing that an explicit `opticalcompensation=none` opt-out is still mandatory for pixel fonts used at arbitrary sizes.

---

### Item 8 — Pixel-Grid Detector False-Positive Audit Across Ordinary Fonts

Evaluated `f_grid` across **all 117 ordinary non-pixel faces** (`dev + held-out + unseen` minus `Unbroken-Regular`) × 8 sizes = **`16,224` glyph evaluations** (`936` face-size strikes; [`results/audit_pixel_fp.csv`](results/audit_pixel_fp.csv)):
- **Per-glyph false positives (`f_grid >= 0.82` and `>= 0.90`):** **`5 / 16,224` (`0.03%`)**:
  1. `noto_sans_hebrew_reg @ 32 ppem` — `gid=3` (`f_grid = 1.00`, face mean `0.374`)
  2. `noto_sans_hebrew_bold @ 10 ppem` — `gid=3` (`f_grid = 1.00`, face mean `0.386`)
  3. `heldout_lib_serif_it_cyr @ 24 ppem` — `gid=1011` (`f_grid = 1.00`, face mean `0.286`)
  4. `heldout_lib_sans_it_grk @ 16 ppem` — `gid=845` (`f_grid = 1.00`, face mean `0.153`)
  5. `heldout_lib_sans_it_grk @ 32 ppem` — `gid=845` (`f_grid = 1.00`, face mean `0.161`)
- **Face/strike-level false positives (`face_mean >= 0.82`):** **`0 / 936` (`0.00%`)!**

**Architectural fix:** Do **not** run pixel-grid detection per-glyph in production (where a single vertical-bar glyph could silently toggle smoothing off mid-word). Check it at **face/strike initialization** (sampling a small representative set of glyphs) or rely on explicit Fontconfig/embedded-bitmap opt-outs.

---

### Item 9 — `H2` Continuous-Y Safety & Fractional-ppem Smoothness Audit

Audited across all 24 unseen faces over **57 fractional sizes (`10.00` to `24.00 ppem` in `0.25 ppem` increments)** ([`results/audit_h2_smoothness.csv`](results/audit_h2_smoothness.csv)):
- **Contour / point / curve-tag correspondence mismatches:** **`0`** across all `24 faces × 57 sizes × 11–16 glyphs` (every point index, contour endpoint, and on-curve/conic/cubic `tags[]` bit matched `100%` between unhinted and `FT_LOAD_TARGET_LIGHT`, with automatic safe fallback to unhinted if any mismatch ever occurs, e.g. tricky/composite outlines).
- **Fractional-ppem Y vertex jump (`max |y(p + 0.25) − y(p)|`):**
  - `H0` (Unhinted): mean `0.201 px`, p90 `0.219 px`, worst **`0.266 px`**
  - `H1` (`FT_LOAD_TARGET_LIGHT`): mean `1.915 px`, p90 `2.172 px`, worst **`2.953 px`** (`unseen_noto_serif_thai_black`)
  - **`H2` (Continuous-Y):** mean `1.808 px`, p90 `2.031 px`, worst **`2.062 px`** (`unseen_noto_serif_thai_black: 2.062 px`, `unseen_src_serif_extralight: 2.047 px`, `unseen_c059_italic: 2.031 px`, `unseen_c059_bold: 2.000 px`, `unseen_nimbus_roman_bold: 2.000 px`)!

**Critical correction to v1:** Because `λ_y = smoothstep(22, 13, ppem) = 1.0` for all `ppem <= 13`, `H2` does **not** eliminate discrete vertical snapping jumps at small sizes — it only smooths the transition from slight-hinted to unhinted across `13–22 ppem`. True fractional-ppem smoothness at `10–14 ppem` would require replacing FreeType's discrete stem-grid snapper itself, not merely blending its output.

---

### Item 10 — Zero-Allocation Correction & Isolated Per-Stage Timing

v1 `ref_renderer.c` claimed zero steady-state allocations while actually calling `FT_Outline_New()` inside `apply_stage2_geometry()`. `audit_harness.c` replaces all outline cloning with preallocated `GeomScratch` buffers and tracks `s2_heap_allocs` explicitly (**verified `0` across every architecture and corpus**), reporting isolated per-stage CPU timings on the unseen 24-face corpus:

| Architecture | Stage 1 (`s1` µs) | Stage 2 (`s2` µs) | Raster (`rs` µs) | Composite (`cp` µs) | `s2` Heap Allocs |
|---|---:|---:|---:|---:|---:|
| `B1_stock_srgb` | `1.4 µs` | `0.02 µs` | `1.9 µs` | `7.9 µs` | `0` |
| `B2_stock_slight_srgb` | `10.4 µs` | `0.02 µs` | `1.9 µs` | `7.4 µs` | `0` |
| `A4_shipping_coretext` | `1.5 µs` | `0.93 µs` | `1.8 µs` | `8.8 µs` | `0` |
| `A5a_pr13_encoded` | `1.5 µs` | `1.22 µs` | `1.9 µs` | `8.0 µs` | `0` |
| `A9_simple_hyd_c2` | `1.5 µs` | `2.92 µs` | `1.9 µs` | `12.8 µs` | `0` |
| `A6_pgoc_c2` | `1.5 µs` | `3.07 µs` | `1.8 µs` | `12.8 µs` | `0` |
| `A7_pgoc_cont_y_c2` | `5.0 µs` | `2.72 µs` | `1.9 µs` | `12.8 µs` | `0` |
| `A8_g3_ref_opt_c2` | `1.6 µs` | `119.0 µs` | `2.2 µs` | `12.8 µs` | `0` |

*(Note: `cp` µs is CPU scalar per-pixel benchmarking in the C harness; in GPU compositors `C2` compiles to two scalar uniforms and two `pow` ops in the fragment shader, or a 16×256 LUT on CPU.)*

---

### Item 11 — Derived vs Empirical Constants, Dev-Only Sensitivity Sweep & Simpler Alternative

To distinguish first-principles structure from empirical tuning:
- **Mathematically / physically derived structure:**
  - Inverse-square decay $(1 + (w/w_0)^2)^{-1}$ anchored around the Nyquist transition $w_0 \approx 2\text{ px}$ where box-filter peak contrast reaches `1.0` at all subpixel phases.
  - Smooth monotonic saturation $c \cdot \tanh(x/c)$ preserving $C^\infty$ continuity with zero piecewise cliffs.
  - Hydraulic width $w_{\text{hyd}} = 2|A|/P$ (exact for rectangles/stripes of arbitrary orientation via Shoelace area $A$ and perimeter $P$).
  - Foreground-luminance coupling in the compositor to maintain `1×` glyph cache invariance.
- **Empirically chosen constants (dev-only sensitivity tested in [`results/audit_sensitivity_dev.csv`](results/audit_sensitivity_dev.csv), 69 dev faces × `{10, 14, 20, 28}` ppem, zero tuning on held-out/unseen):**
  - `w0 = 1.80 px`, `delta_max = 0.16 px`, `w_min = 0.55 px`, `rho = 0.14`, `beta = 0.16`, `C2` endpoints `(γ_dark = 1.55, γ_light = 1.10, c_max = 0.20)`.

| Dev Sensitivity Variant | `PhCV%` ↓ | `Ink/GT` | `WoB/BoW` | `ShH` | `HLoss%` ↓ | `CArea` | `dx` |
|---|---:|---:|---:|---:|---:|---:|---:|
| **`PGOC_default (w0=1.80, dmax=0.16)`** | `2.25%` | `0.956` | `1.240` | `0.529` | `9.86%` | `0.949` | `0.147` |
| `PGOC_w0_140` (`w0=1.40`) | `2.33%` | `0.940` | `1.243` | `0.529` | `12.40%` | `0.930` | `0.124` |
| `PGOC_w0_220` (`w0=2.20`) | `2.22%` | `0.966` | `1.238` | `0.530` | `8.93%` | `0.950` | `0.164` |
| `PGOC_dmax_12` (`dmax=0.12`) | `2.38%` | `0.934` | `1.245` | `0.527` | `13.78%` | `0.916` | `0.117` |
| `PGOC_dmax_20` (`dmax=0.20`) | `2.16%` | `0.975` | `1.236` | `0.531` | `6.88%` | `0.972` | `0.172` |
| `PGOC_c2_g140_100_c00` (softer `C2`) | `2.19%` | `0.952` | **`1.202`** | **`0.537`** | `11.26%` | `0.938` | `0.147` |
| `PGOC_c2_g180_120_c20` (steeper `C2`) | `2.76%` | `0.898` | `1.369` | `0.518` | `22.46%` | `0.846` | `0.147` |
| `PGOC_c2_g180_180_c25` (fixed `γ=1.8`) | `2.69%` | `0.907` | `1.554` | `0.517` | `20.95%` | `0.857` | `0.147` |
| `SIMPLE_hyd_c2_default` (`A9`, no H/V) | `2.38%` | `0.948` | `1.242` | `0.528` | `14.27%` | `0.906` | `0.156` |
| `SIMPLE_hyd_srgb` (`A9` + sRGB) | `1.37%` | `1.078` | `1.051` | `0.567` | `1.16%` | `1.322` | `0.156` |

**Sensitivity takeaway:** PGOC is **robust (broad, flat optimum)** across `w0 ∈ [1.4, 2.2]` and `dmax ∈ [0.12, 0.20]` (moving `Ink/GT` smoothly by `±0.02` with zero instability), whereas **compositor gamma endpoints (`C2`) dominate polarity and counter retention** — raising `γ_dark` from `1.55 → 1.80` immediately doubles hole loss (`9.86% → 22.46%`) and degrades `WoB/BoW` (`1.240 → 1.369–1.554`).

---

### Item 12 — Glyph-Level Distributions (`p10/p50/p90/p99`), Worst Cases & Paired `|G4 − G3|` Discrepancy

From [`results/audit_glyph_dist_unseen.csv`](results/audit_glyph_dist_unseen.csv) (`3,072` individual `(face, ppem, gid)` evaluations per architecture on the 24 unseen faces):

| Architecture | `Ink/GT` `[p10 / p50 / p90]` | `WoB/BoW` `[p50 / p90 / p99]` | `PhCV%` `[p90 / p99]` | `CArea` `[p10 / p50]` | `HoleLostGlyphs` | Worst Counter Glyph |
|---|---|---|---|---|---:|---|
| `B1_stock_srgb` | `0.94 / 0.98 / 0.99` | `1.04 / 1.10 / 1.16` | `5.1 / 12.0%` | `1.00 / 1.00` | `0` | none (`holes 2→2`) |
| `B2_stock_slight_srgb` | `0.94 / 0.99 / 1.04` | `1.04 / 1.10 / 1.17` | `4.9 / 11.3%` | `0.80 / 1.00` | `65` | `unseen_c059_bold gid=84@14` (`1→0`) |
| `A4_shipping_coretext` | `0.89 / 0.94 / 1.00` | `1.41 / 1.86 / 2.32` | `7.0 / 14.5%` | **`0.00`** `/ 1.03` | **`221`** | `unseen_c059_bold gid=84@14` (`1→0`) |
| `A5a_pr13_encoded` | `1.06 / 1.12 / 1.21` | `1.21 / 1.37 / 1.75` | `3.3 / 10.2%` | `0.75 /` **`0.93`** | `19` | `unseen_geist_mono_black gid=84@10` (`1→0`) |
| **`A6_pgoc_c2`** | `0.92 / 0.96 / 0.99` | `1.19 / 1.41 / 1.65` | `6.5 / 14.0%` | `0.68 / 1.00` | `132` | `unseen_c059_bold gid=67@10` (`1→0`) |
| **`A7_pgoc_cont_y_c2`** | `0.92 / 0.97 / 1.04` | `1.19 / 1.38 / 1.65` | `6.0 / 13.3%` | `0.75 / 1.01` | `126` | `unseen_c059_bold gid=84@14` (`1→0`) |
| **`A9_simple_hyd_c2`** | `0.91 / 0.96 / 0.98` | `1.19 / 1.41 / 1.66` | `6.9 / 14.2%` | `0.67 / 1.00` | `141` | `unseen_c059_bold gid=67@10` (`1→0`) |
| `A8_g3_ref_opt_c2` | `0.93 / 0.96 / 0.98` | `1.19 / 1.41 / 1.65` | `6.4 / 13.6%` | `0.69 / 1.01` | `136` | `unseen_c059_bold gid=67@10` (`1→0`) |

**Paired Glyph-by-Glyph Discrepancy `|G4_PGOC − G3_Oracle|`:**
- **Unseen (`n = 3,072` glyphs):**
  - `|Δ(Ink/GT)|`: `p50 = 0.0154`, `p90 = 0.0428`, `p99 = 0.0975`, **`max = 0.1642`** (`unseen_noto_serif_tamil_reg gid=60@10ppem`: `G4 = 0.8398 (dx=0.1292)` vs `G3 = 1.0040 (dx=0.1914)`).
  - `|Δ(dx_px)|`: `p50 = 0.0168`, `p90 = 0.0468`, `p99 = 0.1018`, `max = 0.1711 px`.
- **Held-out (`n = 3,368` glyphs):**
  - `|Δ(Ink/GT)|`: `p50 = 0.0145`, `p90 = 0.0443`, `p99 = 0.0760`, **`max = 0.1338`** (`heldout_src_serif_var_it_400 gid=46@10ppem`: `G4 = 0.8384 (dx=0.1158)` vs `G3 = 0.9722 (dx=0.1403)`).

---

### How to Reproduce the Full Audit Locally
```bash
cd research/principled-smoothing
gcc -O2 -Wall -Wextra -Werror harness/audit_harness.c -o harness/audit_harness \
    $(pkg-config --cflags --libs freetype2 harfbuzz) -lm
./harness/audit_harness results
python3 harness/analyze_audit.py > results/audit_summary_report.txt
```
