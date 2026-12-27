# Clearstem — Principled, Display-Agnostic Font Smoothing

> *Respect the design. Compensate for the limitations of rasterization. Intervene only as much as necessary.*

This research track (`research/principled-smoothing`, isolated off `main` without altering any shipping presets or live desktop configuration) derives, implements, and validates a **principled, display-agnostic, resolution-aware, minimum-intervention font-smoothing algorithm** designed for long-term upstream adoption across FreeType, Fontations (`skrifa`), Cairo, GTK4, Qt6, Skia, and Fontconfig.

---

## Executive Summary & Headline Findings

1. **Neither pure linear light nor macOS-fit copying is optimal:**
   - Pure linear-light compositing without compensation (`A2_stock_linear`) washes out black-on-white perceptual ink by **`-35%` to `-38%`** at `10–16 ppem`, doubles phase shimmer, distorts Inter Variable's weight ladder (`w200/w400 = -24.4%`, `w700/w400 = +18.0%`), and creates a **`2.20–2.39×`** WoB/BoW polarity asymmetry.
   - Coverage-only compensation (`A3_coverage_only`) cannot replace geometry compensation: it degrades edge sharpness (`ShH = 0.484`, lowest of all 7 architectures) while still leaving `1.53×` polarity asymmetry and high shimmer.
   - Directly copying macOS's offscreen empirical curve (`A5_pr13_macos_fit`) multiplies glyph-cache memory by **`5×`**, produces the **worst polarity asymmetry (`WoB/BoW = 2.00–2.12×`)** when paired with linear light, ignores weight hierarchy, and keeps expanding `32 ppem` strokes by `+0.376 px`.
   - Legacy Clearstem `coretext` (`A4_legacy_coretext`) relies on `OS/2 usWeightClass`, drops off a sharp cliff around `25–31 ppem` (hurting 2× Retina UI text), lacks counter-clearance protection (`1.6%` plugged counters on held-out `Noto Serif CJK Bold`), leaves `WoB/BoW = 1.43–1.47×`, and corrupts `59–71%` of pixels on pixel-aligned fonts (`Unbroken-Regular` at `10/20 ppem`).

2. **PGOC (`G4` + `C2`, and `G4 + H2 + C2`) achieves Pareto-leading fidelity at `1×` cache and `+1.1 µs/glyph`:**
   - **Zero display/hardware parameters:** Driven strictly by actual rasterized outline geometry — scaled stroke widths $(w_x, w_y)$ with hydraulic fallback $2|A|/P$, interior hole & inter-stroke clearance $c_{\text{eff}}$, and pixel-grid alignment fraction $f_{\text{grid}}$.
   - **Smooth, zero-cliff curve:** $C^\infty$ sampling-theory law $\delta_{\text{opt}}(w, s)$ with a proportional thin-stem guard (`Inter w700/w400` error `-3.0%`, `w200/w400` error `-6.5%`), staying gently active across `20–28 ppem` Retina UI text and tapering smoothly toward zero at display sizes.
   - **Matches the expensive per-vertex LFS ray-cast reference (`G3`, `95.11 µs/glyph`) within `0.003` on perceptual ink and `0.001` on counter openness — at `37×` lower CPU cost (`2.56 µs/glyph`, zero heap allocations)!**
   - **Bit-exact on native pixel-aligned fonts:** Automatically detects `Unbroken-Regular.ttf` at `10` & `20 ppem` and synthetic `1.00 px` grids, returning **`Δ = 0.0000 px`** and **`0.00%` modified pixels** (vs `59–71%` corrupted on `coretext` and PR #13).
   - **Clean `1×`-cache polarity balance:** Moving polarity compensation to a foreground-luminance-coupled compositor blend (`C2`) cuts `WoB/BoW` asymmetry in half vs legacy `coretext` (`1.431 → 1.186–1.198` on 25 unseen held-out faces) with **zero** extra glyph atlas bytes.
   - **Smooth Continuous Y-Alignment (`A7_pgoc_cont_y`):** Blending Y-only autofitting via $\lambda_y = \operatorname{smoothstep}(22, 13, \text{ppem})$ preserves exact **`0.000000 px`** horizontal advance error, boosts `10–16 ppem` horizontal edge sharpness by **`+10%` to `+12.4%`**, lowers small-size phase shimmer (`2.45% → 2.02%` held-out), and vanishes identically at `≥ 22 ppem`.

---

## Headline Comparison — Strictly Disjoint 25-Face Held-Out Corpus (`10–32 ppem`)

| Architecture | Max Adv Err | Clip % | Phase CV ↓ | BoW Ink/GT (`1.0`) | WoB/BoW (`1.0`) | Edge ShH (`10–16` ppem) ↑ | Counter Open ↑ | Unbroken `10/20` Mod % ↓ | Geom µs/g | Cache |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `A1_stock_srgb` | `0.0000` | `0.00` | `1.04%` | `0.975` | `1.047`* | `0.535` | `0.977` | `0.00%` | `1.45` | `1×` |
| `A2_stock_linear` | `0.0000` | `0.00` | `3.27%` | `0.728` | `1.851` | `0.444` | `0.987` | `>60%` | `1.41` | `1×` |
| `A3_coverage_only` | `0.0000` | `0.00` | `2.39%` | `0.857` | `1.525` | `0.436` | `0.976` | `>55%` | `1.39` | `1×` |
| `A4_legacy_coretext` | `0.0000` | `0.00` | `1.24%` | `0.975` | `1.431` | `0.496` | `0.967` | `71.2% / 59.0%` | `2.40` | `1×` |
| `A5_pr13_macos_fit` | `0.0000` | `0.00` | `2.41%` | `0.855` | `1.999` | `0.474` | `0.981` | `61.8% / 57.7%` | `2.57` | `5×` |
| **`A6_pgoc_principled`** | **`0.0000`** | **`0.00`** | `1.24%` | `0.962` | **`1.198`** | `0.503` | `0.973` | **`0.00% / 0.00%`** | `2.56` | **`1×`** |
| **`A7_pgoc_cont_y`** | **`0.0000`** | **`0.00`** | **`1.02%`** | **`0.982`** | **`1.186`** | **`0.553`** | `0.972` | **`0.00% / 0.00%`** | **`2.35`** | **`1×`** |
| `A8_g3_ref_opt` (Oracle) | `0.0000` | `0.00` | `1.29%` | `0.959` | `1.200` | `0.504` | `0.974` | `0.00% / 0.00%` | `95.11` | `1×` |

*\*Note: `A1_stock_srgb` achieves low achromatic `WoB/BoW` because sRGB blending happens to approximate CIE $L^*$, but causes chromatic dark-fringing on colored text/backgrounds and lacks subpixel vertical alignment.*

![Held-Out 25-Face Trade-Off Frontier and Counter Preservation](charts/heldout_pareto_and_counters.png)

---

## Deliverables & Directory Map

| Deliverable | File | Summary |
|---|---|---|
| **1. Fundamentals Study** | [`01-fundamentals-study.md`](01-fundamentals-study.md) | Phase 1 source-cited study: designer intent (`opsz`, `GRAD`, `gasp`, blue zones, pixel fonts), sampling theory, hinting vs continuous Y-alignment, LFS & counter clearance, color science |
| **2. Critical Assessment & Ablations** | [`02-critical-assessment-and-ablations.md`](02-critical-assessment-and-ablations.md) | Aggressive critique of Clearstem `coretext`, PR #13, and stock baselines; controlled 7-architecture ablation attributing each mechanism cleanly |
| **3. Reference Renderer & Harness** | [`harness/ref_renderer.c`](harness/ref_renderer.c) & [`harness/analyze_and_plot.py`](harness/analyze_and_plot.py) | Standalone C11 + FreeType + HarfBuzz 3-stage renderer (`H0–H2`, `G0–G4`, `C0–C4`), zero host-library contamination, reproducible analysis & SVG/PNG plotting |
| **4. Candidate Algorithms** | [`03-candidate-algorithms.md`](03-candidate-algorithms.md) | Mathematical derivation of `G3` (LFS ray-cast oracle), `G4` (`PGOC` fast $O(N)$), `H2` (continuous Y-alignment), `C2` (`1×`-cache fg-aware compositor), `Off/Light/Standard/Strong` UX |
| **5. Validation & Benchmarks** | [`04-validation-and-benchmarks.md`](04-validation-and-benchmarks.md) & [`results/`](results/) | Synthetic fixtures, 69-face dev ablation, strictly disjoint 25-face held-out validation, 1-ppem size-continuity sweep (`8–36 ppem`), and explicit objective-vs-subjective caveats |
| **6. Upstream Architecture** | [`05-upstream-architecture.md`](05-upstream-architecture.md) | Responsibility split across FreeType/Skrifa, Cairo/GTK4/Qt6/Skia/WebRender, Fontconfig/DEs, `opticalcompensation` opt-out, and 5 focused maintainer questions |
| **7. Analytical Charts** | [`charts/`](charts/) | `size_continuity_curves.png`, `heldout_pareto_and_counters.png`, `synthetic_fixtures_summary.png` |

---

## Clear, Evidence-Grounded Recommendation for Next Implementation

**Do not replace Clearstem's shipping `coretext` defaults yet** — instead execute a staged, low-risk engineering plan backed by real-hardware visual inspection:

1. **Phase A — Ship P0 Cross-Toolkit Consistency First (No Algorithm Churn):**
   - Land Qt6 foreground-aware perceptual compositing alignment (eliminating the KDE vs GTK mismatch) and upstream the independent Cairo LCD-bbox fix (PR #6) while discussing PR #7 collaboratively in Cairo `#987`/`!686`.
2. **Phase B — Prototype `PGOC` (`A6` & `A7`) as an Opt-In Experimental Profile (`--profile principled`):**
   - Implement `G4 (PGOC)` inside FreeType's `truetype`/`cff`/`autofitter` darkening path (single `Off/Light/Standard/Strong` strength parameter, zero `OS/2 usWeightClass` guesses, automatic `c_eff` counter bound and `f_grid` pixel-font bypass) paired with `C2` foreground-aware `1×`-cache blending in Cairo/GTK4/Qt6.
   - Include an opt-in toggle to A/B-test **`A6` (pure unhinted PGOC)** vs **`A7` (PGOC + Continuous Y-Alignment `λ_y = smoothstep(22, 13, ppem)`)** on real physical hardware across 1080p ~140 PPI IPS laptops (e.g. Ahmed's Niri/Noctalia setup), 220+ PPI Retina laptops (Neo), and OLED monitors.
3. **Phase C — Standardize `opticalcompensation` Opt-Out & Begin Upstream Maintainer Dialogue:**
   - Use [`05-upstream-architecture.md`](05-upstream-architecture.md) to open collaborative design discussions (not surprise competing MRs) with FreeType, Fontations (`skrifa`), Fontconfig, and toolkit maintainers once human visual validation confirms the objective findings.

### How to Reproduce Everything Locally
```bash
cd research/principled-smoothing
gcc -O2 -Wall -Wextra -Werror harness/ref_renderer.c -o harness/ref_renderer \
    $(pkg-config --cflags --libs freetype2 harfbuzz) -lm
./harness/ref_renderer results
python3 harness/analyze_and_plot.py > results/summary_report.txt
```
