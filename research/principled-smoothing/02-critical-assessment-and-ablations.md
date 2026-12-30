# Phase 2: Critical Assessment of Existing Algorithms & Audited Factorial Ablation

> **Goal:** Critique Clearstem's own implementations (`coretext` on `main`, PR #13 `experiment/adaptive-macos-smoothing`) just as aggressively as stock FreeType/linear-light/macOS baselines, and isolate the contribution of each rendering mechanism via controlled ablations across synthetic fixtures, a 69-face dev corpus, a 25-face held-out corpus, and a brand-new 24-face unseen audit corpus.
>
> **Audit Note ([`06-methodological-audit.md`](06-methodological-audit.md)):** An independent source audit identified two fidelity bugs in the original v1 harness (`A4_legacy_coretext` and `A5_pr13_macos_fit`) and added missing factorial controls (`B2` stock slight hinting, `B3` continuous-Y alone, `B5` G0+C2, `B6` PGOC+sRGB, `B7` PGOC+Linear, `B8` PGOC+ShipLUT, and `A9` simpler hydraulic-only geometry). Section 1 below reflects the **audited, exact baseline reproductions**.

---

## 1. Aggressive Critique of Existing Clearstem Implementations (Audited)

### 1.1 Clearstem `coretext` (`main`, exact reproduction `A4_shipping_coretext`)
Clearstem's shipping `coretext` preset (`tt_compute_darkening_26_6` with `y_mpx` in `1/1000 px`, `sy = (sx*2+1)/3`, non-centered `FT_Outline_EmboldenXY`, plus 16-bucket uint8 `SkMaskGamma(1.8, 0.25)` LUT followed by encoded sRGB Porter-Duff over — verified `0/4096` LUT diff against `main`) works well on many standard UI fonts, but a first-principles audit reveals **six structural flaws** limiting upstream adoptability:

1. **Metadata proxy instead of actual outline geometry:** `tt_estimate_stem_width_per_1000` estimates stem width from `OS/2 usWeightClass` via `40 + (weight * 35) / 400`. This breaks whenever a typeface has atypical stroke-to-weight ratios (condensed faces, high-contrast Display/Didone serifs, `GRAD` axes, or variable fonts whose active `wght` differs from the default master).
2. **Hard-coded Adobe 2013 piecewise breakpoints & Retina under-weighting:** The four-point curve `(500,325), (1000,250), (1667,200), (2333,0)` tapers down to `dx = 0.102 px` at `20–28 ppem` and `0.020 px` at `32 ppem` on the unseen 24-face corpus while keeping full `γ = 1.8` BoW lightening — dropping unseen BoW `Ink/GT` to `0.919` (`20–28 ppem`) and `0.904` (`32 ppem`).
3. **Arbitrary `n_contours > 6` step attenuation & high 4-connected counter hole loss:** A 6-contour glyph gets `100%` dilation, while a 7-contour glyph abruptly drops to `85.7%`, and 2-contour Latin glyphs with tiny enclosed holes get `0%` hole-clearance awareness. Combined with `SkMaskGamma(1.8, 0.25)` BoW thinning, exact `A4_shipping_coretext` loses **`18.34%` of 4-connected counters (`221` glyphs, p10 `CArea = 0.00`)** on the unseen 24-face corpus (and `39.58%` on Optical-Size Caption/Display serifs!).
4. **Corrupts pixel-aligned vector fonts:** On exact byte-level union-bounds checks of `Unbroken-Regular.ttf` across 4 fractional origins × 2 polarities (`10, 20, 30 ppem`), `A4_shipping_coretext` achieves **`0/24` exact matches** (`445–1153` differing pixels, max uint8 error `157`).
5. **Large BoW/WoB polarity asymmetry (`1.482`) & zero chromatic fringe relief:** Fixed `γ = 1.8` leaves `WoB/BoW = 1.482` on unseen faces (`1.607` at `10–16 ppem`; `1.959` on Thin/ExtraLight). Worse, because `SkMaskGamma` operates as a scalar alpha LUT before sRGB Porter-Duff over, its `Red on Green` chromatic error is **`Mean ΔE = 18.97`** (`Blue on White = 11.05`) — slightly *worse* than unmodified stock sRGB (`18.90` / `10.72`).
6. **Binary `hintnone` assumption:** Abandoning vertical alignment universally leaves `10–16 ppem` horizontal sharpness at `0.490` on unseen faces vs `0.562` for `B2_stock_slight_srgb` and `0.526` for `A7_pgoc_cont_y_c2`.

### 1.2 PR #13 Adaptive macOS-Fit Prototype (`experiment/adaptive-macos-smoothing`, exact `A5a_pr13_encoded` vs buggy v1 `A5b_pr13_linear`)
**Important Audit Correction:** In v1, PR #13 was mistakenly paired with `COMP_C1_LINEAR` (`A5b_pr13_linear`), which artificially inflated its `WoB/BoW` to `2.00–2.18×`. Actual PR #13 (`clearstem_cairo_state == 4`) disables Cairo's gamma LUT completely and composites in **plain encoded sRGB (`A5a_pr13_encoded`)**. Audited honestly against its real implementation:

- **Where actual PR #13 (`A5a_pr13_encoded`) is strong:** It achieves `WoB/BoW = 1.232` on unseen faces (virtually tied with `A6_pgoc_c2`'s `1.230`), the lowest fractional-phase shimmer of all 16 tested configs (`PhCV = 0.87%`), strong sharpness (`ShH = 0.556 / ShV = 0.578`), and very low BoW hole loss (`0.89%`, `19` glyphs).
- **Why actual PR #13 remains unsuitable for upstream adoption:**
  1. **5× glyph-cache blowup:** Keying FreeType/Cairo/GTK4 rasterized glyph masks by 5 linear-luminance foreground buckets multiplies glyph-cache memory up to `5×`.
  2. **Systematic over-bolding (`+12.7%` overall, `+23.6%` on Thin/ExtraLight, `+15.0%` at `32 ppem`):** Because PR #13 stacks up to `0.366 px` (`2dx = 0.73 px`) of outline dilation on top of sRGB blending, it imposes an artificial heavy/bold aesthetic on every typeface — shrinking median open-counter area on existing counters to **`0.93`** (`-7%`, p10 `0.75`) and violating "preserve artistic intent".
  3. **Full sRGB chromatic & alpha-compositing errors:** Because it uses plain encoded sRGB blending, `A5a` inherits `100%` of sRGB's chromatic dark-fringing (`Red on Green Mean ΔE = 18.90`, `-56.5%` luminance trough) and 2-pass alpha darkening (`ΔE = 23.03–30.12`).
  4. **Corrupts native pixel-aligned fonts:** `0/24` byte-exact matches on `Unbroken-Regular` at `10/20/30 ppem` (`640–2143` differing pixels, max uint8 error `139`).

### 1.3 Stock Baselines (`B1_stock_srgb`, `B2_stock_slight_srgb`, `B4_stock_linear`, `A3_coverage_only`)
- **`B1_stock_srgb` (Unhinted sRGB) & `B2_stock_slight_srgb` (Hintslight sRGB):** On achromatic black-on-white / white-on-black text alone, **stock sRGB still beats every gamma-aware/linear pipeline** (`Ink/GT = 0.971/0.990`, `WoB/BoW = 1.056/1.052`, `ShH = 0.551/0.599`, `HLoss = 0.00%/5.50%`, `s2 = 0.02 µs`). Its real, quantified defects (Audit Item 4, [`results/audit_chromatic.csv`](results/audit_chromatic.csv)) are **chromatic dark-fringing** (`Red/Green Mean ΔE = 18.90`, `Cyan/Red ΔE = 15.32`, `Amber/Dark ΔE = 16.54`, `-43% to -57%` mid-coverage luminance troughs) and **broken semi-transparent / layered compositing** (`50% alpha BoW ΔE = 11.25`, `2-pass ΔE = 19.36–30.12`).
- **`B4_stock_linear` (Unhinted + exact IEC 61966-2-1 linear light):** `0.00` chromatic ΔE, **catastrophic for uncompensated text** — severe BoW washout (`Ink/GT = 0.627` at `10–16 ppem`, `0.703` overall), `50.25%` 4-connected counter breakage, `3.34%` phase shimmer (`5.67%` at `10–16 ppem`), severe Inter weight-ladder distortion (`w200/w400 = -24.1%`, `w700/w400 = +17.6%`), and `WoB/BoW = 2.053` (`2.446` at `10–16 ppem`).
- **`A3_coverage_only` (Zero geometry change + coverage power curve in linear light):** Best chromatic accuracy of all compensated modes (`Red/Green ΔE = 9.02`, `Cyan/Red = 2.76`, `WoB = 0.00`), **but** blurs edges to the lowest sharpness of all 16 configs (`ShH = 0.464`, `ShV = 0.488` on unseen) while leaving `WoB/BoW = 1.604`, `Ink/GT = 0.850`, and `34.69%` hole loss.

---

## 2. Audited 15-Configuration Factorial Results (Dev Corpus)

> **Audit update:** The v1 7-architecture table (which contained `A4_legacy_coretext` and `A5_pr13_macos_fit` bugs) is superseded below by the audited 15-configuration factorial matrix from [`harness/audit_harness.c`](harness/audit_harness.c) (`results/audit_factorial_dev.csv`, **69 dev faces × 8 sizes `10–32 ppem`**) with exact shipping parity, real PR #13 encoded-space blending, 4-connected counter topology, and isolated per-stage timings. See [`06-methodological-audit.md`](06-methodological-audit.md) for the held-out (25 faces) and brand-new unseen (24 faces) matrices.

### 2.1 Overall Dev Corpus Summary (69 Faces, 13 Scripts, `10–32 ppem`)

| Config | Hint / Geom / Comp | `LinAdv` / `HntAdv` | `PhCV%` ↓ | `Ink/GT` (`1.0`) | `WoB/BoW` (`1.0`) | `ShH` ↑ | `HLoss%` ↓ | `CArea` | `dx` | `s2` µs | Allocs | Cache |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `B1_stock_srgb` | H0 / G0 / C0 sRGB | `0.000 / 0.000` | `1.54%` | `0.970` | `1.054` | `0.569` | `0.00%` | `1.000` | `0.000` | `0.02` | `0` | `1×` |
| `B2_stock_slight_srgb` | H1 / G0 / C0 sRGB | `0.000 / 0.508` | `1.39%` | `0.989` | `1.049` | **`0.628`** | `3.78%` | `1.273` | `0.000` | `0.02` | `0` | `1×` |
| `B3_cont_y_only_srgb` | H2 / G0 / C0 sRGB | `0.000 / 0.508` | `1.40%` | `0.985` | `1.051` | `0.600` | `3.17%` | `1.254` | `0.000` | `0.02` | `0` | `1×` |
| `B4_stock_linear` | H0 / G0 / C1 Lin | `0.000 / 0.000` | `4.27%` | `0.699` | `2.004` | `0.501` | `48.88%` | `0.631` | `0.000` | `0.02` | `0` | `1×` |
| `A3_coverage_only` | H0 / G0 / C3 Cov | `0.000 / 0.000` | `3.10%` | `0.843` | `1.593` | `0.481` | `32.91%` | `0.761` | `0.000` | `0.02` | `0` | `1×` |
| `B5_g0_c2_only` | H0 / G0 / C2 FgG | `0.000 / 0.000` | `2.56%` | `0.853` | `1.252` | `0.526` | `26.37%` | `0.808` | `0.000` | `2.19` | `0` | `1×` |
| `B6_pgoc_srgb` | H0 / G4 / C0 sRGB | `0.000 / 0.000` | **`0.99%`** | `1.080` | `1.047` | `0.577` | `0.78%` | `1.340` | `0.143` | `3.33` | `0` | `1×` |
| `B7_pgoc_linear` | H0 / G4 / C1 Lin | `0.000 / 0.000` | `3.23%` | `0.796` | `1.869` | `0.528` | `39.05%` | `0.725` | `0.143` | `3.12` | `0` | `1×` |
| `B8_pgoc_ship_lut` | H0 / G4 / ShipLUT | `0.000 / 0.000` | `2.16%` | `0.918` | `1.500` | `0.531` | `18.18%` | `0.879` | `0.143` | `3.08` | `0` | `1×` |
| `A4_shipping_coretext` | H0 / G1 / ShipLUT | `0.000 / 0.000` | `1.92%` | `0.945` | `1.466` | `0.543` | `16.31%` | `0.919` | `0.171` | `0.98` | `0` | `1×` |
| `A5a_pr13_encoded` | H0 / G2 / C0 sRGB | `0.000 / 0.000` | `1.04%` | `1.118` | `1.224` | `0.570` | `0.43%` | `1.331` | `0.217` | `1.16` | `0` | `5×` |
| `A5b_pr13_linear` | H0 / G2 / C1 Lin | `0.000 / 0.000` | `3.29%` | `0.833` | `2.122` | `0.526` | `35.72%` | `0.738` | `0.217` | `1.13` | `0` | `5×` |
| **`A6_pgoc_c2`** | **H0 / G4 / C2 FgG** | **`0.000 / 0.000`** | `1.82%` | `0.958` | `1.224` | `0.540` | `9.46%` | `0.952` | `0.143` | `3.31` | `0` | **`1×`** |
| **`A7_pgoc_cont_y_c2`** | **H2 / G4 / C2 FgG** | `0.000 / 0.508` | `1.54%` | `0.976` | `1.210` | `0.572` | `6.71%` | `1.212` | `0.143` | `2.84` | `0` | **`1×`** |
| **`A9_simple_hyd_c2`** | **H0 / G5 / C2 FgG** | **`0.000 / 0.000`** | `1.94%` | `0.951` | `1.225` | `0.539` | `12.66%` | `0.921` | `0.153` | `3.13` | `0` | **`1×`** |

### 2.2 Clean Mechanism Attribution (What Actually Causes Each Improvement)

1. **Compositing space (`B1 → B4`):** Switching from sRGB to pure linear light causes `-27.9%` BoW ink washout (`0.970 → 0.699`), `+177%` worse phase shimmer (`1.54% → 4.27%`), `48.88%` 4-connected counter breakage, and `WoB/BoW` explosion (`1.054 → 2.004`), in exchange for `0.00` chromatic ΔE.
2. **Compositor choice under identical PGOC geometry (`B6 / B7 / B8 / A6`):**
   - `B7_pgoc_linear` (`WoB/BoW = 1.869`, `HLoss = 39.05%`) proves `G4` alone cannot tame pure `γ = 2.2` linear light.
   - `B8_pgoc_ship_lut` (`WoB/BoW = 1.500`, `HLoss = 18.18%`) vs `A6_pgoc_c2` (`WoB/BoW = 1.224`, `HLoss = 9.46%`) proves that **replacing shipping `SkMaskGamma(1.8, 0.25)` with `C2` drives the majority of `A6`'s polarity and counter-retention gains over shipping `coretext`**.
3. **Geometry contribution under identical `C2` (`B5 → A9 → A6`):** Adding hydraulic-only `G5` (`A9`) recovers ink (`0.853 → 0.951`), cuts shimmer (`2.56% → 1.94%`), and halves hole loss (`26.37% → 12.66%`). Adding full H/V pairing (`A6`) further trims hole loss (`12.66% → 9.46%`) and shimmer (`1.94% → 1.82%`).
4. **Continuous Y-alignment (`B1 → B3` and `A6 → A7`):** `B3_cont_y_only_srgb` (`ShH: 0.569 → 0.600`) and `A7_pgoc_cont_y_c2` (`ShH: 0.540 → 0.572`) prove that **100% of `A7`'s horizontal sharpness gain comes from `H2` (FreeType slight hinting)**, which preserves `linearHoriAdvance` (`0.0002 px`) but inherits `0.508 px` rounded `horiAdvance` drift and `2.06 px` discrete Y jumps at `10–14 ppem` (see Audit Item 9).

![Size Continuity and Mechanism Separation](charts/size_continuity_curves.png)

---

## 3. Weight-Ladder Fidelity Audit (Inter Variable `wght=200..700` at `14 ppem`, Audited)

True vector area ratios at `14 ppem`: `w200 / w400 = 0.529`, `w700 / w400 = 1.505`.

| Architecture | `w200 / w400` (err vs GT) | `w700 / w400` (err vs GT) | Assessment |
|---|---:|---:|---|
| `B1_stock_srgb` | `0.510` (`-3.8%`) | `1.507` (`+0.2%`) | Preserves hierarchy cleanly |
| `B2_stock_slight_srgb` | `0.509` (`-3.9%`) | `1.514` (`+0.6%`) | Preserves hierarchy cleanly |
| `B4_stock_linear` | `0.402` (**`-24.1%`**) | `1.769` (**`+17.6%`**) | Severe thin washout exaggerates contrast |
| `A3_coverage_only` | `0.496` (`-6.2%`) | `1.605` (`+6.7%`) | Moderate bold skew |
| `A4_shipping_coretext` | `0.565` (`+6.7%`) | `1.475` (`-1.9%`) | Slightly over-darkens thin `w200` at `14 ppem` |
| `A5a_pr13_encoded` | `0.565` (`+6.7%`) | `1.453` (`-3.4%`) | Over-darkens thin `w200` (`+23.6%` overall on Thin faces) |
| `A5b_pr13_linear` | `0.445` (**`-16.0%`**) | `1.648` (`+9.6%`) | Weight-blind dilation under linear light |
| **`A6_pgoc_c2`** | `0.498` (`-6.0%`) | `1.460` (`-2.9%`) | Balanced hierarchy derived purely from outline geometry |
| **`A7_pgoc_cont_y_c2`** | `0.495` (`-6.6%`) | `1.457` (`-3.2%`) | Consistent hierarchy with sharper horizontal bars |
| **`A9_simple_hyd_c2`** | `0.491` (`-7.2%`) | `1.476` (`-1.9%`) | Within `1.2 pp` of full PGOC without H/V pairing |

> **Important honest finding:** An early unguarded version of `G4` without a proportional thin-stem cap (`rel_cap = 0.14 * w_px`) over-fattened `wght=200` by `+25.7%` because `1 / (1 + (w/w0)^2)` assigns its largest absolute dilation to the thinnest stems. Adding the proportional thin-stem guard (`rel_cap · tanh(raw / rel_cap)`) reduced `w200/w400` error from `+25.7%` down to `-6.5%` — proving the value of testing against explicit weight-progression invariants rather than guessing curves.
