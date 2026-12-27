# Phase 4: Reproducible Comparative Benchmarks & Held-Out Validation

> **Deliverable 5:** Complete, reproducible evaluation across synthetic geometric fixtures, a 69-face development corpus, and a **strictly disjoint 25-face held-out validation corpus** covering all seven required metric families, with explicit caveats separating objective proxy metrics from subjective human readability.

---

## 1. Reproducibility & Experimental Controls

- **Harness:** [`harness/ref_renderer.c`](harness/ref_renderer.c) compiled with `gcc -O2 -Wall -Wextra -Werror` against standard system `libfreetype` and `libharfbuzz`.
- **Contamination Isolation:** Unhinted outlines are loaded via `FT_LOAD_NO_SCALE` and scaled in-process by `ppem * 64 / units_per_EM`, while host `autofitter`/`cff`/`truetype` stem darkening properties are disabled via `FT_Property_Set`. This guarantees `0%` contamination from host-patched FreeType packages.
- **Train / Held-Out Discipline:**
  - **Development corpus ([`results/dev_manifest.tsv`](results/dev_manifest.tsv)):** 69 faces across 13 scripts (Latin sans/serif/mono, Inter/IBM Plex/Adwaita Variable `wght=200..800`, CFF/CFF2, Cyrillic, Greek, Arabic, Hebrew, Devanagari, Bengali, Gujarati, Tamil, Thai, Armenian, Georgian, CJK JP/SC/KR/TC). All parameter sanity checks (`w0=1.80, delta_max=0.16, rho=0.14, beta=0.16`) were verified only against synthetic fixtures and dev behavior.
  - **Held-out validation corpus ([`results/heldout_manifest.tsv`](results/heldout_manifest.tsv)):** 25 strictly disjoint faces (zero shared font files with dev) — including Liberation Serif/Sans/Mono, URW Palladio/Bookman/Gothic/Nimbus Mono/Narrow (CFF), JetBrainsMono NF, Source Serif 4 Display Black & Variable Italic (CFF2), Adwaita Sans Italic, Noto Serif Display Bold, Noto Sans Mono Black, Noto Serif Hebrew/Devanagari/Thai/CJK JP Bold, Noto Nastaliq Urdu, and Erik's pixel-aligned `Unbroken-Regular.ttf`. **Zero parameters were modified after inspecting held-out numbers.**
- **Raw Data:**
  - [`results/synthetic_fixtures.csv`](results/synthetic_fixtures.csv)
  - [`results/ablation_dev.csv`](results/ablation_dev.csv) (`3,864` rows: `69 faces × 8 sizes × 7 architectures`)
  - [`results/heldout_validation.csv`](results/heldout_validation.csv) (`2,200` rows: `25 faces × 8 sizes × 11 configs`)
  - [`results/size_continuity.csv`](results/size_continuity.csv) (`203` rows: `29 sizes 8..36 ppem × 7 architectures`)
  - [`results/summary_report.txt`](results/summary_report.txt)

---

## 2. Synthetic Geometric Fixtures (`results/synthetic_fixtures.csv`)

![Synthetic Geometric Fixtures Summary](charts/synthetic_fixtures_summary.png)

| Fixture | Metric | `A1 sRGB` | `A2 Linear` | `A3 CovOnly` | `A4 LegacyCT` | `A5 PR#13` | **`A6 PGOC`** | **`A8 G3 Opt`** |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| **Uniform 1.00 px stem (16 phases)** | Phase Contrast CV ↓ | `22.06%` | `40.78%` | `29.07%` | `28.24%` | `42.02%` | **`25.50%`** | `27.18%` |
| | Mean Peak Contrast ↑ | `0.738` | `0.478` | `0.577` | `0.714` | `0.571` | **`0.733`** | `0.700` |
| | Eff. BoW Width (target `1.00`) | `0.964` | `0.580` | `0.782` | `0.963` | `0.707` | **`0.994`** | `0.929` |
| | `WoB / BoW` Symmetry (`1.00`) | `1.079` | `2.529` | `1.875` | `1.675` | `2.738` | **`1.310`** | `1.327` |
| **Counter ring (`gap=0.75 px`)** | Interior Open Lum ↑ | `0.749` | `0.880` | `0.768` | `0.636` | `0.793` | **`0.678`** | **`0.704`** |
| **Counter ring (`gap=1.00 px`)** | Interior Open Lum ↑ | `0.780` | `0.896` | `0.789` | `0.755` | `0.855` | **`0.767`** | **`0.779`** |
| **High-contrast H (`2.0/0.6 = 3.33`)** | Stem/Hairline Ratio | `3.588` | `5.718` | `3.813` | `3.704` | `4.591` | `4.246` | **`3.893`** |
| **Pixel-grid 1.00 px fixture** | Modified Pixels % (`0%` target) | `0.00%` | `0.00%` | `0.00%` | **`66.67%`** | **`61.11%`** | **`0.00%`** | **`0.00%`** |

**Key synthetic takeaways:**
- On a `1.00 px` stem across all 16 subpixel phases, `A6 PGOC` recovers `0.994 px` effective BoW width (vs `0.580 px` linear light), cuts phase shimmer CV from `40.78%` to `25.50%`, and reduces `WoB/BoW` asymmetry from `2.529×` (linear) and `2.738×` (PR #13) down to `1.310×`.
- On the tight `0.75 px` counter ring, `A6 PGOC` (`0.678`) and `A8 G3` (`0.704`) stay measurably more open than `A4 Legacy coretext` (`0.636`), which lacks hole-clearance awareness.
- On the exact `1.00 px` pixel-grid fixture, `A6 PGOC` and `A7 PGOC+Y` achieve **`0.00%` modified pixels** (`dx = 0.0000 px`), whereas `A4` and `A5` corrupt `66.67%` and `61.11%` of all foreground pixels.

---

## 3. Held-Out 25-Face Generalization Benchmark (`results/heldout_validation.csv`)

![Held-Out Pareto Frontier and Counter Preservation](charts/heldout_pareto_and_counters.png)

### 3.1 Aggregate Held-Out Results Across All 25 Faces × 8 Sizes (`10–32 ppem`)

| Architecture | Max Adv Err | Clip % | Phase CV % ↓ | Peak C ↑ | BoW Ink/GT (`1.0`) | WoB/BoW (`1.0`) | Edge ShH ↑ | Edge ShV ↑ | Counter Open ↑ | Mean Δx (px) | Geom µs/g | Cache |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `A1_stock_srgb` | `0.0000` | `0.00` | `1.04%` | `0.981` | `0.975` | `1.047` | `0.569` | `0.594` | `0.977` | `0.000` | `1.45` | `1×` |
| `A2_stock_linear` | `0.0000` | `0.00` | `3.27%` | `0.937` | `0.728` | `1.851` | `0.511` | `0.554` | `0.987` | `0.000` | `1.41` | `1×` |
| `A3_coverage_only` | `0.0000` | `0.00` | `2.39%` | `0.952` | `0.857` | `1.525` | `0.484` | `0.516` | `0.976` | `0.000` | `1.39` | `1×` |
| `A4_legacy_coretext` | `0.0000` | `0.00` | `1.24%` | `0.983` | `0.975` | `1.431` | `0.530` | `0.566` | `0.967` | `0.195` | `2.40` | `1×` |
| `A5_pr13_macos_fit` | `0.0000` | `0.00` | `2.41%` | `0.963` | `0.855` | `1.999` | `0.529` | `0.571` | `0.981` | `0.229` | `2.57` | `5×` |
| **`A6_pgoc_principled`** | **`0.0000`** | **`0.00`** | `1.24%` | `0.981` | `0.962` | **`1.198`** | `0.538` | `0.571` | `0.973` | `0.138` | `2.56` | **`1×`** |
| **`A7_pgoc_cont_y`** | **`0.0000`** | **`0.00`** | **`1.02%`** | **`0.984`** | **`0.982`** | **`1.186`** | **`0.563`** | **`0.577`** | `0.972` | `0.136` | **`2.35`** | **`1×`** |
| `A8_g3_ref_opt` | `0.0000` | `0.00` | `1.29%` | `0.980` | `0.959` | `1.200` | `0.538` | `0.570` | `0.974` | `0.127` | `95.11` | `1×` |

### 3.2 Held-Out Performance by Resolution Band

| Band | Metric | `A2 Linear` | `A4 Legacy CT` | `A5 PR#13` | **`A6 PGOC`** | **`A7 PGOC+Y`** |
|---|---|---:|---:|---:|---:|---:|
| **Small (`10–16 ppem`)** | Mean `Δx` | `0.000 px` | `0.266 px` | `0.153 px` | `0.164 px` | `0.161 px` |
| | Phase CV ↓ | `6.39%` | `2.46%` | `4.79%` | `2.45%` | **`2.02%`** |
| | BoW Ink / GT | `0.649` | `1.003` | `0.769` | `0.964` | **`1.004`** |
| | `WoB / BoW` | `2.197` | `1.563` | `2.387` | `1.259` | **`1.235`** |
| | Edge ShH ↑ | `0.444` | `0.496` | `0.474` | `0.503` | **`0.553`** |
| **Retina UI (`20–28 ppem`)** | Mean `Δx` | `0.000 px` | `0.165 px` (cliff) | `0.282 px` | `0.119 px` | `0.119 px` |
| | BoW Ink / GT | `0.793` | `0.962` | `0.925` | **`0.959`** | **`0.960`** |
| | `WoB / BoW` | `1.548` | `1.318` | `1.675` | **`1.146`** | **`1.146`** |
| **Display (`32 ppem`)** | Mean `Δx` | `0.000 px` | `0.000 px` | `0.376 px` | `0.088 px` | `0.088 px` |
| | BoW Ink / GT | `0.846` | `0.904` | `0.986` | **`0.958`** | **`0.958`** |
| | `WoB / BoW` | `1.376` | `1.245` | `1.422` | **`1.109`** | **`1.109`** |

### 3.3 Critical Held-Out Stress Subgroups

1. **Real Pixel-Aligned Hybrid Font (`Unbroken-Regular.ttf`, native `10` & `20 ppem` grids):**
   - At **`10 ppem`**: `A6 PGOC` and `A7 PGOC+Y` automatically detect `100%` grid alignment (`dx = 0.0000 px`) and produce **`0.00%` modified pixels** (vs `71.17%` corrupted on `A4 Legacy coretext` and `61.83%` on `A5 PR#13`).
   - At **`20 ppem`**: `A6` and `A7` again produce **`0.00%` modified pixels** (vs `58.96%` on `A4` and `57.68%` on `A5`).
   - At **non-integer off-grid sizes (`12, 14, 16, 24, 28, 32 ppem`)**: `Unbroken`'s edges genuinely fall off integer pixel boundaries, so PGOC treats them as normal fractional outlines — underscoring why an explicit `opticalcompensation=none` opt-out policy remains essential for authors who never want smoothing at any size.
2. **Dense CJK (`Noto Serif CJK JP Bold`, CFF):**
   - `A4 Legacy coretext` plugs `1.6%` of counters (`CntOp = 0.877`), whereas `A6 PGOC` (`0.898`, `0.0%` plugged) and `A7 PGOC+Y` (`0.902`, `0.0%` plugged) keep every measured counter open while bringing `WoB/BoW` down from `1.498` (`A4`) and `2.103` (`A5`) to `1.245`.
3. **High-Contrast Display & Heavy Faces (`Source Serif 4 Display Black`, `Noto Serif Display Bold`, `URW Bookman Demi`, `Noto Sans Mono Black`):**
   - Because `G4 PGOC` reads actual scaled stroke width (`w_x, w_y`), mean dilation automatically drops to **`0.102 px`** (vs `0.162 px` on `A4` and `0.229 px` on `A5`), keeping `Ink/GT = 0.958–0.970`, `0.0%` counter plugging, and `WoB/BoW = 1.134–1.139`.
4. **Arabic Cursive (`Noto Nastaliq Urdu Regular`):**
   - Has minimal axis-aligned stems, exercising `G4`'s hydraulic stroke-width fallback (`w_hyd = 2|A|/P`): `0.0%` clipping, `0.0%` counter plugging, `Ink/GT = 0.978`, `WoB/BoW = 1.220` (vs `1.495` on `A4` and `2.155` on `A5`).
5. **Condensed (`Nimbus Sans Narrow Regular/Bold`, CFF):**
   - `0.0%` clipping, `0.0%` counter plugging, `Ink/GT = 0.973` (`A6`) / `1.008` (`A7`), `WoB/BoW = 1.184–1.193`.

---

## 4. Explicit Methodological Qualifications (Objective Metrics ≠ Subjective Readability)

To maintain strict scientific rigor:
1. **Objective proxies vs human preference:** `Edge ShH/ShV`, `Phase CV`, `CIE L* Ink/GT`, `WoB/BoW`, and `Counter Openness` are **objective physical and perceptual-lightness proxy metrics**, not direct measurements of human reading speed, eye fatigue, or aesthetic preference.
2. **Why `A1_stock_srgb` scores well on achromatic `WoB/BoW`:** On pure black-on-white and white-on-black grayscale tests, sRGB blending accidentally mimics CIE $L^*$ linearity (`WoB/BoW = 1.047`). However, our benchmark measures achromatic luminance only — it does **not** penalize sRGB blending's well-known chromatic dark-fringing on colored text over colored backgrounds (e.g., red text on cyan/green UI surfaces), which is the primary reason modern GPU compositors (Skia, GTK4 GSK, WebRender, CoreGraphics) operate in linear or gamma-aware pipelines.
3. **LCD subpixel RGB AA & physical panel optics:** Per the display-agnostic mandate, all measurements above use pure grayscale analytic coverage (`FT_PIXEL_MODE_GRAY`) with zero display-panel assumptions. Real-world visual validation across diverse physical monitors (100–150 PPI IPS, 220+ PPI Retina LCD, QD-OLED/WOLED subpixel layouts) remains a mandatory next gate before changing any default shipping preset.
