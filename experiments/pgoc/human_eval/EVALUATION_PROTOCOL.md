# Clearstem Public Human Visual Evaluation Protocol & Decision Criteria

**Candidates Under Evaluation (Strictly Frozen):**
1. **Stock (`PgocMode::Off`)** — Unmodified outlines and coverage.
2. **Unified Auto (`PgocMode::Auto`)** — Frozen production-oriented aesthetic baseline (global PGOC v2 + Stage 2 coverage polish).
3. **AutoNeedV2 (`PgocMode::AutoNeedV2`)** — Frozen hardened need-aware candidate (exact spatial-grid DDA local stroke/clearance need + 8x8 authority-grid Stage 2 polish).

---

## 1. Study Design & Anti-Bias Safeguards

- **Neutral presentation:** The standalone study ([public_blind_study.html](file:///tmp/clearstem-release-prep/experiments/pgoc/human_eval/public_blind_study.html), hosted at `https://clearstem.djdev.me/public_blind_study.html` and embedded as the default Blind A/B mode in the WebGPU playground) contains **zero mention of Clearstem, font smoothing, Auto, AutoNeed, Apple, or heavier/lighter expectations** prior to completion.
- **Neutral specimen copy:** All 17 typography cells (51 lossless PNGs) use everyday editorial, UI, code, Japanese, Simplified Chinese, and Traditional Chinese sentences with zero self-referential rendering text.
- **Balanced 3-way pairwise design:** Every cell generates 3 head-to-head pairs (`Stock vs Unified Auto`, `Stock vs AutoNeedV2`, `Unified Auto vs AutoNeedV2`). Sessions round-robin equally across all 3 pair types, with cryptographic `crypto.getRandomValues()` trial order and A/B side randomization.
- **Frictionless participation:** Participants pick optional language, font-size/display-scale, and light/dark preferences (defaulting to auto-matching their screen's DPR) and complete a ~90-second 15-trial session. Anonymized results submit automatically via `POST /api/submit` (no cookies, no IP or raw User-Agent logging, no manual JSON export required; offline queue + JSON backup retained as safety net).
- **Cross-platform native fidelity:** Tested CSS `image-rendering` (`-webkit-optimize-contrast`, `crisp-edges`, `pixelated`) and dynamic `devicePixelRatio` listeners ensure crisp 1:1 physical pixel rendering on macOS, Linux, and Windows (1x, 2x Retina, 3x HiDPI), while cleanly flagging fractional OS scaling (`1.25x`, `1.5x`, `1.75x`) for stratified sensitivity analysis.

---

## 2. Stratified Stimulus Coverage (27 Cells = 81 Balanced 3-Way Pairs)

| Dimension | Coverage |
|---|---|
| **Languages / Scripts** | Latin / English (16 cells), Japanese (6 cells: Noto Sans/Serif CJK JP across 1x, 2x, and 3x Mobile), Chinese (5 cells: Noto Sans/Serif CJK SC & TC across 1x, 2x, and 3x Mobile) |
| **Sizes / Scales** | 1x Standard (`14 ppem`, 6 cells), 2x Native Retina (`24 ppem`, 10 cells), 3x HiDPI Desktop (`36 ppem`, 1 cell), **3x Native Mobile (`36–48 ppem` = `12–16 logical px @ 3x`, 10 dedicated cells directly rasterized at `1020 px` width)** |
| **Typefaces** | Sans Regular (`Inter`), Thin 200 (`Inter wght=200`), High-Contrast Editorial Serif (`Source Serif 4`), Monospace Code (`Noto Sans Mono`), CJK Gothic/Hei (`Noto Sans CJK`), CJK Mincho/Song (`Noto Serif CJK`) |
| **Polarity** | Light (`#111111` on `#ffffff`, 14 cells) and Dark (`#ededed` on `#0a0a0a`, 13 cells) |
| **Inspection Classification** | 3x mobile participants default to `native_3x_mobile` (`36–48 ppem`); explicit inspection of 1x/2x desktop specimens on a 3x mobile phone is allowed but tagged `mobile_lowres_inspection` and analyzed separately from primary native-reading-size cohorts |

---

## 3. Target Recruitment Priorities

To make a confident, culturally and typographically sound decision, prioritize recruiting across:

1. **Native Japanese and Chinese readers** (target `>= 15` participants each for Japanese and Chinese stimuli, across both 1x and 2x displays) — critical because CJK Mincho/Song and dense kanji are where global emboldening and local need diverge most sharply.
2. **Typeface designers & practicing typographers** (target `>= 10` participants) — specifically to evaluate whether letterform proportions, contrast ratios, hairline integrity, and designer intent are respected.
3. **General desktop readers & developers across macOS (2x Retina), Linux (1x & 2x), and Windows (1x, 1.5x, 2x)** (target `>= 40` total participants across all groups).

---

## 4. Strict Separation of Evaluation Dimensions

Never collapse aesthetic preference, legibility, physical fidelity, and engineering cost into a single composite score. Evaluate and report all four separately:

| Dimension | Source of Truth | What It Measures |
|---|---|---|
| **1. Aesthetic Preference (Primary)** | Blinded 3-way A/B choices (`analyze_sessions.py`) | Which rendering people actually find more beautiful, natural, and balanced — reported via participant-clustered 95% CIs and 3-way Bradley-Terry ratings |
| **2. Perceived Legibility vs Beauty Divergence** | Optional non-blocking `note_tag` (`easier_to_read` vs `legibility_diverged`, `cleaner_counters`, `natural_weight`, `balanced_strokes`) | Identifies cases where a candidate looks prettier aesthetically while the other feels sharper/more legible |
| **3. Physical & Geometric Fidelity (Diagnostic)** | Automated benchmark suite (16-phase linear-light RMSE, SSIM, stem contrast, CJK counter retention, contour self-intersections) | Explains *why* preferences occur and flags geometric defects (e.g., dense CJK counter closure or stroke bloat on Retina) — **never overrides human aesthetic consensus on its own** |
| **4. Engineering & Runtime Performance** | Integrated DDA + cache benchmarks (`autoneed_v2_eval`) & cache memory budget (`2 MiB`) | Verifies production feasibility (cost per glyph, memory footprint, worst-case CJK latency) |

---

## 5. Statistical Analysis Methodology (`analyze_sessions.py`)

Never treat trials from the same participant as independent observations. [analyze_sessions.py](file:///tmp/clearstem-release-prep/experiments/pgoc/human_eval/analyze_sessions.py) implements:

1. **Whole-Participant Cluster Bootstrap (`10,000` resamples, 95% BCa/percentile CIs):** Resamples entire `session_id` clusters with replacement for every head-to-head win rate (`Auto vs Stock`, `AutoNeedV2 vs Stock`, `AutoNeedV2 vs Auto`).
2. **3-Way Bradley-Terry Preference Model (with participant-clustered bootstrap CIs):** Estimates global latent preference strength `P(i beats j)` across `{Stock, Unified Auto, AutoNeedV2}` simultaneously, detecting any intransitivity.
3. **Pre-Specified Stratified Breakdowns:**
   - By **Scale / Size** (`1x 14px`, `2x 24px`, `3x 36px`)
   - By **Language / Script** (`Latin`, `Japanese`, `Chinese`)
   - By **Typeface** (`Sans`, `Serif`, `Thin`, `Mono`)
   - By **Polarity** (`Light`, `Dark`)
   - By **Reader Group** (`Native JP/ZH readers`, `Typeface designers`, `General readers`)
   - By **Platform & DPR** (`macOS`, `Linux`, `Windows`; integer DPR vs fractional DPR)
4. **Mandatory Inclusion / Exclusion Sensitivity Table:**
   - **Primary:** Completed sessions, integer-DPR displays, ties split `0.5 / 0.5`.
   - **Sensitivity A:** Exclude ties (decided trials only).
   - **Sensitivity B:** Include partial/early-finished sessions (`>= 6` trials).
   - **Sensitivity C:** Include fractional-DPR displays (`1.25x`, `1.5x`, `1.75x`).
   - **Sensitivity D:** Exclude fast-click trials (`response_ms < 800 ms`).

---

## 6. Final Selection Decision Criteria

The objective is **genuine typographic beauty while respecting the type designer's intent** — not chasing zero RMSE against a mathematical reference and not copying Apple's historical CoreText dilation.

| Outcome | Triggering Evidence (Participant-Clustered Human Results) | Action |
|---|---|---|
| **Ship `AutoNeedV2` as Automatic Font Smoothing** | `AutoNeedV2` beats `Stock` overall (95% CI > 50%), beats or matches `Unified Auto` on 2x Retina and CJK / Type Designer cohorts without losing meaningfully on 1x Light/Dark UI (`AutoNeedV2 vs Auto` 1x CI lower bound >= 45%), AND no major CJK counter/legibility regression reported by native JP/ZH readers | Promote `AutoNeedV2` as default automatic mode; apply post-evaluation continuous `outline_bbox_px` mapping + 2 MiB cache; begin upstream FreeType/Skia work |
| **Keep `Unified Auto` as Automatic Font Smoothing** | `Unified Auto` significantly outperforms `AutoNeedV2` on human aesthetic preference (including 1x & 2x overall or among general readers & designers), even if `AutoNeedV2` is closer to a physical reference | Ship `Unified Auto` as the default automatic mode; keep `AutoNeedV2` archived as research; proceed to upstream integration with `Unified Auto` |
| **Mixed / Split Preference (e.g., `Auto` wins 1x Dark, `AutoNeedV2` wins 2x Retina & CJK)** | Statistically significant crossover interaction between 1x and 2x or between Latin and CJK | Only *after* reviewing real human evidence and per-cell divergence notes, decide whether a targeted post-evaluation refinement is warranted — still behind one automatic toggle |
| **Stock Preferred Overall on 2x & Competitive on 1x** | Neither candidate achieves clear preference over `Stock` | Re-examine default enablement scope rather than forcing unwanted intervention |
