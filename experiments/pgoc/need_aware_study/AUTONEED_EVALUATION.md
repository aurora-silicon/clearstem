# Clearstem — Need-Aware Automatic Font Smoothing (`AutoNeed`) Investigation

> **Baseline discipline:** Frozen Unified Auto (`PgocMode::Auto`) is retained **100% untouched** as the aesthetic baseline. `PgocMode::AutoNeed` is implemented as a separate experimental candidate with zero changes to shipping defaults (`coretext`, `oled`, `accurate`, `retina`, `stock`) or `Auto`.
>
> **Product objective:** One single automatic Font Smoothing feature — **no** hardcoded Retina mode, **no** monitor/DPR detection, and **no** universal `1.8 px` cutoff.

---

## 1. Phase 1 — Methodological Corrections (Before Touching the Algorithm)

Before designing any new candidate, we upgraded the measurement harness ([`rust/clearstem/examples/need_eval.rs`](../../rust/clearstem/examples/need_eval.rs)) to correct four limitations identified in the earlier `retina_eval` study:

1. **Eliminating peak-contrast saturation via local stroke-centerline probing:**
   - Measuring global `max(pixel)` across an entire glyph saturates to `1.000` as soon as *any* thick stem hits 100% coverage, completely hiding subpixel shimmer on delicate crossbars, serifs, bowls, and thin CJK bars inside the same glyph.
   - The upgraded harness casts inward rays from every flattened outline segment to extract exact **local stroke centerlines and perpendicular thicknesses** $(c_k, w_k)$, probing local 1D perpendicular cross-sections (`[-1..+1] px`) specifically on delicate/hairline strokes ($w_k \le 1.5\text{ px}$ or bottom quartile) separately from thick stems.
2. **Full 16-phase fractional X/Y evaluation (zero integer-origin bias):**
   - Every physical, perceptual, hairline, edge-gradient, counter, contrast, and glyph-space centroid metric is evaluated and averaged across all 16 fractional offsets `(dx, dy) ∈ {0.00, 0.25, 0.50, 0.75}²` against exact phase-shifted continuous area-integrated ground truth (fixing both integer-origin bias and integer bbox-step centroid jumps).
3. **Three strictly separated evaluation axes:**
   - **Axis A — Physical Linear-Light Fidelity:** `RMSE_BoW_lin`, `RMSE_WoB_lin`, `RMSE_LinBlend_lin` (true linear-light compositor error), and `WoB/BoW` physical linear-mass parity.
   - **Axis B — Perceptual Fidelity (`CIE L*` & Typographic Structure):** `RMSE_BoW_L*`, `RMSE_WoB_L*`, saturation-free local hairline phase CV (`hlPkCV`), worst-phase hairline WoB visibility (`hlMinWoB`), directional edge-gradient phase CV (`eGradCV`), local hairline-vs-stem contrast error (`cErr`), and counter valley openness (`cntr`).
   - **Axis C — Human Aesthetic Preference:** Strictly evaluated via the sealed native-resolution blinded A/B study ([`need_aware_blind_study.html`](./need_aware_blind_study.html)), never inferred from physical RMSE alone.
4. **Actual local hairline width distributions (`w_p10`, `w_p25`, `w_p50`, `w_p90`, `% < 1.5 px`):**
   - Replacing representative single H/V stem widths revealed a major finding that global peak-max had missed:

| Typeface at 2× Retina (`20–32 ppem`) | Local Widths `p10 / p50 / p90` (px) | Outline `< 1.5 px` | Stock `hlPkCV` (BoW / WoB) | Stock `hlMinWoB` |
| :--- | :---: | :---: | :---: | :---: |
| **Regular Sans (`Inter 400`)** | `1.93 / 2.23 / 2.41` | `4.4%` | `3.33% / 2.62%` | `0.902` |
| **High-Contrast Serif (`Source Serif 4`)** | **`1.18 / 2.07 / 4.09`** | **`31.8%`** | **`13.24% / 10.17%`** | **`0.679`** |
| **Monospace (`Noto Sans Mono`)** | `1.85 / 2.10 / 2.39` | `5.5%` | `9.54% / 7.91%` | `0.650` |
| **Thin Weight (`Inter 200`)** | **`1.04 / 1.13 / 1.19`** | **`96.4%`** | **`14.08% / 11.06%`** | **`0.638`** |
| **Bold Weight (`Inter 700`)** | `2.80 / 3.59 / 3.92` | `2.0%` | `1.40% / 1.14%` | `0.952` |
| **Dense CJK (`Noto Sans CJK`)** | **`1.21 / 1.64 / 5.77`** | **`38.1%`** | **`12.42% / 9.95%`** | **`0.628`** |

**Critical Phase 1 insight:** High-contrast serifs (`Source Serif 4`) and dense CJK (`Noto Sans CJK`) at native 2× Retina contain **both** well-resolved thick stems (`4.09–5.77 px`) **and** genuinely sub-1.5 px delicate hairlines (`1.18–1.21 px`, `32%–38%` of outline perimeter, `12.4%–13.2%` local phase shimmer!). A universal global Retina shutoff or single-width glyph cutoff would **abandon** those delicate strokes, whereas frozen `Auto` over-emboldens the `4.09 px` main stems right alongside them.

---

## 2. Experimental Candidate Architecture (`PgocMode::AutoNeed`)

Implemented in [`rust/clearstem/src/pgoc.rs`](../../rust/clearstem/src/pgoc.rs) with zero steady-state allocations (`PgocScratch`), `AutoNeed` replaces frozen `Auto`'s uniform glyph-wide offset and slow global thickness decay with one continuous, $C^\infty$ **local enhancement-necessity function**:

$$N(w_{\text{local}}) = \frac{1}{1 + (w_{\text{local}} / w_n)^4}, \qquad w_n = 1.60\text{ px}$$

- **Why this curve works physically (with zero step cutoffs or display checks):**
  - Under a 1-pixel analytical box filter, worst-phase peak coverage collapses as $P_{\min}(w) = \min(1, w/2)$ below $2\text{ px}$ while partial-coverage edge energy fraction drops smoothly above $1.6\text{ px}$.
  - At $w = 0.6\text{–}1.0\text{ px}$ (1× body text, 2× Thin 200): $N \in [0.87, 0.98]$ — preserving Clearstem's proven 1× optical warmth.
  - At $w = 1.18\text{–}1.56\text{ px}$ (2× Serif hairlines, 2× CJK bars, 3× Thin 200): $N \in [0.53, 0.77]$ — retaining meaningful stabilization even at 2× and 3×.
  - At $w = 2.2\text{–}4.1\text{ px}$ (2× Regular/Bold, 2× Serif thick main stems, 3× Regular/Bold): $N \in [0.02, 0.22]$ — smoothly fading out intervention without any hardcoded Retina threshold or `32..56 ppem` cliff.

### Unified Two-Stage Local Execution
1. **Stage 1 — Per-Vertex Local Stroke & Clearance Outline Compensation (`embolden_scratch_auto_need`):**
   - At each on-curve outline vertex, casts a tightly fanned 3-ray inward probe (`0°, ±12°`) to measure exact local stroke thickness $w_{\text{local}}$ and a 3-ray outward probe to measure exact local counter/aperture clearance $c_{\text{local}}$ (interpolated onto off-curve Bezier control points and 2-pass `(0.25, 0.50, 0.25)` contour-smoothed for $C^1$-smooth stem-to-hairline transitions).
   - Thick vertical stems of a 2× serif (`4.09 px`) move `< 0.005 px` while delicate `1.18 px` hairlines inside the same glyph still receive targeted stabilization, bounded by proportional `rho_thin * w_local` and local `beta_clear * c_local`.
2. **Stage 2 — Phase-Invariant Local Cross-Section Width Coverage Polish (`polish_grayscale_bitmap_auto_need`):**
   - Retains strict 0-px atlas support preservation, valley guard (`gv`), and core-support guard (`gc`).
   - Adds a **phase-invariant 4-orientation (`H, V, D1, D2`) valley-stopped coverage integral** $W_{\text{local}}(x, y)$ (requiring each candidate orientation to enter the stroke interior so edge-parallel lines are excluded), multiplying each pixel's polish boost by $N(W_{\text{local}})$.
   - Because the integral of pixel coverage across a stroke is invariant to fractional subpixel phase $\phi \in [0, 1)$, Stage 2 introduces zero phase-dependent flicker while naturally silencing edge bloat on thick stems.
3. **Compositing Behavior (`auto_need_compositing_scale`):**
   - Default `AutoNeed` remains **100% foreground-agnostic** (preserving `1×` glyph cache compatibility for FreeType/Skrifa).
   - When a compositor knows foreground/background luminance or linear-light blend mode, `auto_need_compositing_scale(fg, bg, linear_blend)` computes the exact physical mid-edge CIE $L^*$ shortfall between sRGB and linear-light blending to smoothly separate WoB sRGB thinning (`~1.05×`) from BoW sRGB over-darkening (`~0.28×`) and linear-light compositing (`0.35×` geometric-only).

---

## 3. Quantitative Results Across `1×`, `2×` Retina, and `3×` (16-Phase Averaged)

Full 288-row dataset: [`metrics_16phase_comparison.csv`](./metrics_16phase_comparison.csv).

### Overall Across All 6 Typefaces

| Scale & Mode | Changed px / `covM` | `hlPkCV` BoW / WoB *(local stability)* | `hlMinWoB` *(hairline floor)* | `eGradCV` *(edge stability)* | `cErr` *(contrast err)* | Axis A: `BoW_lin` / `WoB_lin` / `LinBlend` RMSE | Axis B: `BoW_L*` / `WoB_L*` RMSE |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **1× Stock** | `0.0%` / `1.000×` | `14.36% / 11.70%` | `0.575` | `6.23%` | `6.2%` | `0.1182 / 0.1133 / 0.0007` | `0.1114 / 0.1169` |
| **1× Frozen Auto** | `95.0%` / `1.169×` | `12.13% / 9.71%` | `0.651` | `5.48%` | `8.4%` | `0.1709 / 0.0641 / 0.0568` | `0.1642 / 0.0694` |
| **1× AutoNeed** | `95.0%` / `1.140×` | `12.79% / 10.25%` | `0.636` | `5.60%` | `8.3%` | `0.1591 / 0.0753 / 0.0438` | `0.1520 / 0.0794` |
| **2× Stock** | `0.0%` / `1.000×` | `9.00% / 7.14%` | `0.742` | `3.78%` | `14.4%` | `0.0997 / 0.0962 / 0.0006` | `0.1006 / 0.0978` |
| **2× Frozen Auto** | `74.9%` / `1.114×` | `6.71% / 5.26%` | `0.802` | `3.53%` | `19.3%` | `0.1500 / 0.0468 / 0.0542` | `0.1511 / 0.0514` |
| **2× AutoNeed** | `71.9%` / **`1.060×`** | **`7.68% / 6.04%`** | **`0.779`** | **`3.49%`** | **`17.5%`** | **`0.1232 / 0.0739 / 0.0256`** | **`0.1236 / 0.0760`** |
| **2× AutoNeed (BoW comp)** | `62.6%` / `1.018×` | `8.58% / 6.79%` | `0.753` | `3.66%` | `15.4%` | `0.1067 / — / 0.0079` | `0.1075 / —` |
| **3× Stock** | `0.0%` / `1.000×` | `7.11% / 5.90%` | `0.743` | `3.16%` | `18.0%` | `0.0872 / 0.0841 / 0.0006` | `0.0883 / 0.0855` |
| **3× Frozen Auto** | `57.1%` / `1.052×` | `6.03% / 5.03%` | `0.774` | `3.17%` | `21.4%` | `0.1144 / 0.0567 / 0.0291` | `0.1154 / 0.0598` |
| **3× AutoNeed** | `49.1%` / **`1.023×`** | `6.77% / 5.61%` | `0.761` | **`3.12%`** | **`20.2%`** | **`0.0980 / 0.0738 / 0.0126`** | **`0.0987 / 0.0754`** |

### Selective Behavior by Typeface at 2× Retina (`20–32 ppem`) and 3× (`30–48 ppem`)

| Typeface & Scale | `covM` (`Auto → Need`) | `hlPkCV` BoW (`Stock / Auto / Need`) | `BoW L* RMSE` (`Stock / Auto / Need`) | `WoB L* RMSE` (`Stock / Auto / Need`) | `LinBlend RMSE` (`Auto → Need`) |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **2× Regular Sans** (`w50=2.23 px`) | `1.105 → 1.037` (`-65%` lift) | `3.33% / 2.28% / 2.70%` | `0.0963 / 0.1499 / 0.1143` | `0.0940 / 0.0439 / 0.0767` | `0.0569 → 0.0197` (`-65%`) |
| **2× High-Contrast Serif** (`p10=1.18`, `p90=4.09`) | `1.131 → 1.071` (`-46%` lift) | `13.24% / 9.00% / 10.49%` | `0.1003 / 0.1584 / 0.1303` | `0.0977 / 0.0446 / 0.0695` | `0.0619 → 0.0339` (`-45%`) |
| **2× Thin 200** (`w50=1.13 px`) | **`1.200 → 1.160`** *(retained!)* | **`14.08% / 10.04% / 11.16%`** | `0.0993 / 0.1562 / 0.1436` | **`0.0978 / 0.0448 / 0.0555`** | `0.0609 → 0.0475` |
| **2× Bold 700** (`w50=3.59 px`) | **`1.047 → 1.007`** (`-85%` lift) | `1.40% / 1.10% / 1.27%` | `0.0924 / 0.1276 / 0.0977` | `0.0900 / 0.0567 / 0.0852` | `0.0375 → 0.0074` (`-80%`) |
| **2× Dense CJK** (`p10=1.21`, `p90=5.77`) | `1.089 → 1.045` (`-49%` lift) | `12.42% / 10.52% / 11.39%` | `0.1194 / 0.1633 / 0.1404` | `0.1142 / 0.0764 / 0.0945` | `0.0499 → 0.0237` (`-53%`) |
| **3× Regular Sans** (`w50=3.35 px`) | **`1.039 → 1.008`** (`-79%` lift) | `0.55% / 0.42% / 0.46%` | `0.0849 / 0.1101 / 0.0901` | `0.0824 / 0.0581 / 0.0775` | `0.0268 → 0.0070` (`-74%`) |
| **3× Thin 200** (`w50=1.70 px`) | **`1.115 → 1.081`** *(retained!)* | **`7.19% / 4.79% / 5.38%`** | `0.0885 / 0.1291 / 0.1169` | **`0.0860 / 0.0473 / 0.0580`** | `0.0432 → 0.0306` |
| **3× Bold 700** (`w50=5.38 px`) | **`1.015 → 1.002`** (`-87%` lift) | `0.83% / 0.79% / 0.91%` | `0.0809 / 0.0952 / 0.0826` | `0.0785 / 0.0646 / 0.0769` | `0.0154 → 0.0039` (`-75%`) |

---

## 4. Honest Trade-Offs & Visual Recommendation Status

1. **What `AutoNeed` demonstrably achieves:**
   - **Preserves 1× aesthetics:** At 1× (`10–16 ppem`), `AutoNeed` closely matches Frozen Auto's weight and clarity across Regular Sans (`1.156×` vs `1.196×`), Serif (`1.158×` vs `1.181×`), Mono (`1.161×` vs `1.197×`), Thin 200 (`1.182×` vs `1.171×`), and CJK (`1.114×` vs `1.126×`), while trimming unnecessary `1× Bold 700` bloat (`1.144× → 1.069×`).
   - **Naturally steps back on well-resolved 2×/3× strokes without any Retina mode or cutoff:** Cuts extra ink mass by **`65%`** on 2× Regular Sans, **`85%`** on 2× Bold 700, **`79%`** on 3× Regular Sans, and **`87%`** on 3× Bold 700 — reducing linear-light compositor distortion by `65%–80%` and Light-mode BoW $L^*$ error overshoot by `50%–85%`.
   - **Retains meaningful enhancement for delicate strokes at 2× and 3×:** Continues actively stabilizing `2× Thin 200` (`1.160×`, `hlPkCV 14.08% → 11.16%`), `3× Thin 200` (`1.081×`, `hlPkCV 7.19% → 5.38%`), and `2× Source Serif 4` hairlines (`hlPkCV 13.24% → 10.49%`) while leaving thick serif stems clean.
2. **Real trade-offs to weigh in the blinded study:**
   - **Dark-mode (WoB) sRGB Regular Sans at 2×:** Because foreground-agnostic `AutoNeed` reduces coverage lift on 2× Regular Sans (`1.105× → 1.037×`), its WoB sRGB $L^*$ RMSE is `0.0767` vs Frozen Auto's `0.0439` (still better than Stock's `0.0940`). Human observers who strongly prefer CoreText-like richness on Dark Retina screens may still favor Frozen Auto unless compositor-aware polarity scaling (`auto_need_compositing_scale`) or linear-light compositing (`Linear_HDR_Unified`) is active.
   - **Corner-notch ray sensitivity (`mono_regular` 3×):** On `Noto Sans Mono` at 3×, sharp internal ink-trap notches caused `hlPkCV` to nudge slightly (`11.94% → 13.35%`) even though `BoW L*` improved dramatically (`0.1101 → 0.0899`). Adding a minimum local ray-hit floor (`~0.35 px`) for acute ink-trap corners is a clean future refinement if `AutoNeed` advances after blinded testing.
3. **Current recommendation:** **Do NOT replace Frozen Auto yet.** Evaluate human aesthetic preference directly using the sealed blinded visual study first.

---

## 5. Blinded Visual Study & 3-Column Contact Sheets

- **Sealed 18-Trial Native-Resolution Blinded Study (Frozen Auto vs AutoNeed & Stock vs AutoNeed across 1×/2×/3×):**
  - [`need_aware_blind_study.html`](./need_aware_blind_study.html) (self-contained HTML, cryptographic A/B randomization, `1:1 Physical (dpr)` / `Logical` / `100% Raw` scale toggle, Light/Dark shell, Markdown + JSON export).
- **Unblinded 3-Column Native Contact Sheets (`Left = Stock | Middle = Frozen Auto | Right = AutoNeed`):**
  - [`sheet_1x_14ppem_light.png`](./sheet_1x_14ppem_light.png) & [`sheet_1x_14ppem_dark.png`](./sheet_1x_14ppem_dark.png) — 1× aesthetic preservation
  - [`sheet_2x_24ppem_light.png`](./sheet_2x_24ppem_light.png) & [`sheet_2x_24ppem_dark.png`](./sheet_2x_24ppem_dark.png) — 2× Retina (`12 px @ 2×`)
  - [`sheet_2x_28ppem_light.png`](./sheet_2x_28ppem_light.png) — 2× Retina (`14 px @ 2×`)
  - [`sheet_3x_36ppem_light.png`](./sheet_3x_36ppem_light.png) — 3× Retina (`12 px @ 3×`)
