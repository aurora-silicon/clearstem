# Clearstem Unified Auto — Native Integer 1× / 2× (Retina) / 3× Evaluation

> **Algorithm state:** **Frozen** (`PgocMode::Auto`, `w0 = 2.15`, `delta_max = 0.095`, `w_min = 0.55`, `rho_thin = 0.11`, `beta_clear = 0.13`, `coverage_beta = 0.42`, large-size taper `32.0..56.0 ppem`). Zero parameter or algorithm edits were made during this study.
>
> **Motivation:** Evaluate the premise raised by [tonsky.me/blog/monitors/](https://tonsky.me/blog/monitors/) — whether high-resolution integer-scaled 2× Retina displays still exhibit rasterization deficiencies that font smoothing genuinely corrects, or whether smoothing unnecessarily alters text that already rasterizes cleanly.

---

## Executive Verdict

Neither extreme holds universally. Integer 2× Retina scaling **does** eliminate geometric subpixel contrast shimmer for standard weights — but it does **not** eliminate all sampling or compositing deficiencies. The governing physical boundaries are **stroke width in device pixels ($w_x$)** and **sRGB compositing polarity**, not integer scale factor alone:

1. **Where Tonsky's thesis holds (standard weights on Light / sRGB or Linear surfaces at 2× and 3×):**
   - Across **Regular Sans (Inter 400), High-Contrast Serif (Source Serif 4), Monospace (Noto Sans Mono), Bold (Inter 700), and Dense CJK (Noto Sans CJK)** at 2× Retina (`20–32 ppem`, $w_x = 1.52\text{–}4.11\text{ px}$), Stock fractional X/Y phase peak-contrast CV drops from **`4.71%` at 1×** to **`0.00%–0.02%` at 2×** (strictly `0.00%` for every font at $\ge 22\text{ ppem}$).
   - Because frozen Unified Auto begins its size taper at **`32 ppem`**, the entire 2× Retina body range (`20–32 ppem`) runs at 100% of the size envelope, modifying **`74.4%`** of non-zero pixels (`+11.3%` coverage mass) — and even at **3× (`30–48 ppem`)** it still modifies **`56.8%`** of pixels.
   - On **Light backgrounds (BoW)** under sRGB compositing, Stock is *already* darkened past continuous physical linear-light ground truth (`Mass/GT BoW lin = 1.188` at 2×). Foreground-agnostic Unified Auto pushes BoW further away from physical ground truth (`1.188 → 1.299`), increasing BoW CIE $L^*$ RMSE by **`+50.3%`** (`0.0985 → 0.1480`) and increasing H/V stroke contrast error from **`14.1% → 20.7%`**. Here, frozen Auto is providing **aesthetic emboldening** (CoreText-like weight richness), **not** correcting a sampling deficiency.

2. **Where integer 2× Retina still exhibits real deficiencies that Clearstem meaningfully improves:**
   - **Thin / ExtraLight weights (`Inter 200`, $w_x = 0.86\text{–}1.37\text{ px}$ at `20–32 ppem`):** Even at native 2× Retina, a 200-weight stem remains subpixel to ~1 px wide. Stock exhibits genuine fractional-phase peak-contrast shimmer of **`7.25%` at 20 ppem, `6.03%` at 22 ppem, `4.42%` at 24 ppem, `3.00%` at 26 ppem, and `1.69%` at 28 ppem**. Frozen Unified Auto cuts this phase shimmer roughly in **half** (`7.25% → 4.98%`, `4.42% → 2.29%`, `3.00% → 1.38%`, `1.69% → 0.71%`) and improves stem-width uniformity (`14.09% → 10.68%` FWHM CV).
   - **Dark-mode (WoB) sRGB compositing (`20–32 ppem` across all 6 typefaces):** Integer 2× scaling does not eliminate sRGB gamma thinning on antialiased edge pixels, which still make up roughly half the area of a 2 px stem. Stock loses **`18.1%`** of physical linear luminance relative to ground truth on dark surfaces (`Mass/GT WoB lin = 0.819`, `WoB/BoW = 0.695`). Unified Auto brings WoB physical mass to **`0.932`** and cuts **WoB CIE $L^*$ RMSE by `47.4%`** (`0.0956 → 0.0503`) across every single typeface tested. *(Note: On a linear-light / HDR compositor such as Clearstem's `Linear_HDR_Unified`, this polarity thinning is fixed cleanly at blend time without darkening Light-mode text.)*

3. **Conclusion for future automatic policy (without altering the frozen v2 algorithm):**
   - Leaving Retina text **entirely unchanged** is the physically optimal automatic decision for **Light-mode (BoW) or linear-light text whenever $w_x \ge 1.8\text{ px}$** (all Bold weights at 2×, standard Regular/Serif/Mono/CJK at $\ge 22\text{–}24\text{ ppem}$, and all non-Thin faces at 3×), unless a user explicitly opts into an aesthetic richness mode.
   - Retaining optical smoothing at 2× remains physically justified for **thin strokes ($w_x < 1.6\text{ px}$)** and **dark-mode (WoB) sRGB compositing** where gamma-incorrect blending cannot be replaced by linear-light compositing.

---

## 1. Experimental Protocol

- **Zero Resampling:** Every stimulus and measurement is rasterized directly at its exact physical pixel size (`ppem = logical_px × scale`) via Skrifa analytical coverage (`exact_area_coverage` with quadratic/cubic flattening to `1e-4 px` — equivalent to exact continuous area integration). No framebuffer upscaling or downscaling is performed anywhere.
- **Scale Matrix (126 cells):**
  - **7 logical sizes:** `10, 11, 12, 13, 14, 15, 16 px`
  - **3 integer scales:**
    - `1×`: `10, 11, 12, 13, 14, 15, 16 ppem`
    - `2×` (Retina primary focus): `20, 22, 24, 26, 28, 30, 32 ppem`
    - `3×`: `30, 33, 36, 39, 42, 45, 48 ppem`
  - **6 representative typefaces:**
    1. Regular Sans — `InterVariable.ttf` (`wght = 400`)
    2. High-Contrast Serif — `SourceSerif4-Regular.otf`
    3. Monospace — `NotoSansMono-Regular.ttf`
    4. Thin Weight — `InterVariable.ttf` (`wght = 200`)
    5. Bold Weight — `InterVariable.ttf` (`wght = 700`)
    6. Dense CJK — `NotoSansCJK-Regular.ttc` (`永電機響鬱議識鷹驚あのを漢字題`)
- **Subpixel Phase Sampling:** Each cell evaluates a `4 × 4` grid of fractional `(dx, dy)` pixel offsets (`0.00, 0.25, 0.50, 0.75 px` — 16 phases per glyph across 16–22 probe glyphs per typeface).
- **High-Resolution Ground-Truth Reference:** Exact continuous pixel-area integration mapped into physical linear light and perceptual CIE $L^*$ (`0..1`) for both Black-on-White (`BoW`, `#000` on `#fff`) and White-on-Black (`WoB`, `#fff` on `#000`) sRGB compositing.
- **Reproducibility:** Implemented in [`rust/clearstem/examples/retina_eval.rs`](../../rust/clearstem/examples/retina_eval.rs); complete 126-row raw data in [`metrics.csv`](./metrics.csv).

---

## 2. Overall Results Across Integer Scales (`1×` vs `2×` vs `3×`)

| Metric | 1× (`10–16 ppem`) Stock → Auto | 2× Retina (`20–32 ppem`) Stock → Auto | 3× (`30–48 ppem`) Stock → Auto |
| :--- | :---: | :---: | :---: |
| Mean vertical stem $w_x$ | `1.13 px` | `2.26 px` | `3.40 px` |
| Auto activity (`dx`, `auth/255`, `% changed px`) | `0.111 px`, `149.5`, `94.6%` | `0.094 px`, `198.4`, `74.4%` | `0.049 px`, `124.0`, `56.8%` |
| **Phase peak contrast CV** *(lower = stabler)* | `4.71% → 3.45%` (`-1.26 pp`) | `0.59% → 0.32%` (`-0.27 pp`) | `0.06% → 0.02%` (`-0.04 pp`) |
| **Phase mass CV** *(lower = stabler)* | `0.62% → 0.68%` | `0.37% → 0.32%` | `0.21% → 0.13%` |
| **Phase peak-to-peak ripple** *(lower = stabler)* | `0.1197 → 0.0894` | `0.0160 → 0.0090` | `0.0015 → 0.0005` |
| **Stem FWHM CV** *(stroke consistency)* | `22.90% → 20.84%` | `8.65% → 9.36%` | `5.55% → 5.64%` |
| **Edge gradient / GT** *(1.00 = neutral)* | `1.326 → 1.434` | `1.081 → 1.115` | `1.015 → 1.022` |
| **H/V stroke contrast error** *(lower = truer)* | `56.34% → 76.86%` | `14.09% → 20.65%` | `7.65% → 10.29%` |
| **Counter ink** *(GT / Stock → Auto)* | `0.0508 / 0.0345 → 0.0307` | `0.0156 / 0.0046 → 0.0060` | `0.0042 / 0.0023 → 0.0025` |
| **Centroid shift** (mean / phase jitter) | `0.026 px` (`0.384 → 0.385 px`) | `0.034 px` (`0.333 → 0.335 px`) | `0.023 px` (`0.347 → 0.347 px`) |
| **Raw coverage mass / GT** *(1.00 = exact)* | `1.000 → 1.170` (`+17.0%`) | `1.000 → 1.113` (`+11.3%`) | `1.000 → 1.051` (`+5.1%`) |
| **BoW physical linear mass / GT** *(1.00 = exact)* | `1.351 → 1.527` | `1.188 → 1.299` | `1.128 → 1.179` |
| **WoB physical linear mass / GT** *(1.00 = exact)* | `0.666 → 0.827` | `0.819 → 0.932` | `0.877 → 0.928` |
| **WoB / BoW polarity parity** *(1.00 = equal)* | `0.504 → 0.551` | `0.695 → 0.724` | `0.780 → 0.791` |
| **BoW CIE $L^*$ RMSE vs GT** *(lower = truer)* | `0.1090 → 0.1604` (`+47%`) | `0.0985 → 0.1480` (`+50%`) | `0.0862 → 0.1130` (`+31%`) |
| **WoB CIE $L^*$ RMSE vs GT** *(lower = truer)* | `0.1130 → 0.0669` (`-41%`) | `0.0956 → 0.0503` (`-47%`) | `0.0844 → 0.0588` (`-30%`) |

> **Key observation:** Notice that **mean `auth` actually peaks at 2× (`198.4/255`) rather than 1× (`149.5/255`)**. That happens because at 1× many glyphs trigger PGOC's counter/hairline attenuation safeguards (`serif auth = 130`, `thin auth = 68`, `cjk auth = 62`), whereas at 2× those counters open up and the `32..56 ppem` size taper has not started yet — so frozen Unified Auto runs at near-full Stage 2 polish authority across `20–32 ppem`!

---

## 3. Detailed 2× Retina (`20–32 ppem`) Breakdown by Typeface

| Typeface (20–32 ppem mean) | $w_x$ (px) | Auto `chg%` / `covM` | Phase Peak CV (`S → A`) | Stem FWHM CV (`S → A`) | H/V Contrast Err (`S → A`) | Counter Ink (`GT / S → A`) | Centroid Shift | BoW $L^*$ RMSE (`S → A`) | WoB $L^*$ RMSE (`S → A`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Regular Sans (Inter 400)** | `2.14` | `69.9%` / `1.104×` | `0.02% → 0.00%` | `3.25% → 2.85%` | `6.7% → 8.6%` | `0.000 / 0.000 → 0.000` | `0.034 px` | `0.0938 → 0.1467` | `0.0924 → 0.0432` |
| **High-Contrast Serif (Source Serif 4)** | `1.99` | `76.8%` / `1.129×` | `0.01% → 0.00%` | `5.68% → 5.04%` | `18.6% → 22.2%` | `0.005 / 0.000 → 0.000` | `0.044 px` | `0.0959 → 0.1528` | `0.0949 → 0.0436` |
| **Monospace (Noto Sans Mono)** | `2.14` | `71.2%` / `1.108×` | `0.00% → 0.00%` | `4.98% → 4.56%` | `11.5% → 13.3%` | `0.027 / 0.017 → 0.026` | `0.035 px` | `0.0944 → 0.1475` | `0.0897 → 0.0410` |
| **Thin Weight (Inter 200)** | **`1.11`** | `95.2%` / `1.202×` | **`3.50% → 1.93%`** | **`14.09% → 10.68%`** | `13.7% → 23.7%` | `0.044 / 0.000 → 0.000` | `0.034 px` | `0.0981 → 0.1546` | **`0.0957 → 0.0427`** |
| **Bold Weight (Inter 700)** | `3.34` | `51.9%` / `1.046×` | `0.00% → 0.00%` | `2.30% → 2.15%` | `7.1% → 7.8%` | `0.003 / 0.002 → 0.002` | `0.022 px` | `0.0890 → 0.1230` | `0.0875 → 0.0553` |
| **Dense CJK (Noto Sans CJK)** | `2.86` | `81.4%` / `1.089×` | `0.00% → 0.00%` | `21.60% → 30.86%` | `27.0% → 48.4%` | `0.015 / 0.008 → 0.009` | `0.038 px` | `0.1195 → 0.1635` | `0.1134 → 0.0757` |

### Identical Logical Font Size (`12 px`) Across `1×`, `2×`, and `3×`

| Typeface (`12 px` logical) | 1× (`12 ppem`) $w_x$ / Peak CV (`S→A`) | 2× (`24 ppem`) $w_x$ / Peak CV (`S→A`) | 3× (`36 ppem`) $w_x$ / Peak CV (`S→A`) | 2× BoW $L^*$ (`S→A`) | 2× WoB $L^*$ (`S→A`) |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Regular Sans (Inter 400)** | `0.98 px` · `5.53% → 2.91%` | `1.98 px` · `0.00% → 0.00%` | `2.96 px` · `0.00% → 0.00%` | `0.0970 → 0.1520` | `0.0935 → 0.0421` |
| **High-Contrast Serif** | `0.92 px` · `6.73% → 4.71%` | `1.84 px` · `0.00% → 0.00%` | `2.76 px` · `0.00% → 0.00%` | `0.0999 → 0.1604` | `0.0959 → 0.0416` |
| **Monospace (Noto Mono)** | `0.99 px` · `5.40% → 2.62%` | `1.98 px` · `0.00% → 0.00%` | `2.97 px` · `0.00% → 0.00%` | `0.0993 → 0.1567` | `0.0894 → 0.0382` |
| **Thin Weight (Inter 200)** | `0.51 px` · `11.62% → 11.21%` | **`1.03 px` · `4.42% → 2.29%`** | `1.54 px` · `0.48% → 0.17%` | `0.1023 → 0.1582` | **`0.0990 → 0.0469`** |
| **Bold Weight (Inter 700)** | `1.53 px` · `0.06% → 0.00%` | `3.08 px` · `0.00% → 0.00%` | `4.62 px` · `0.00% → 0.00%` | `0.0905 → 0.1274` | `0.0901 → 0.0548` |
| **Dense CJK (Noto CJK)** | `1.32 px` · `3.66% → 2.40%` | `2.64 px` · `0.00% → 0.00%` | `3.96 px` · `0.00% → 0.00%` | `0.1197 → 0.1638` | `0.1163 → 0.0777` |

### Per-PPEM Breakdown for Thin Weight (`Inter 200`) at 2× Retina (`20–32 ppem`)

This is the single clearest counterexample to the claim that integer 2× scaling makes font smoothing obsolete:

| PPEM (`2×`) | Logical Size | Stem $w_x$ | Phase Peak CV (`Stock → Auto`) | Phase Mass CV (`Stock → Auto`) | BoW $L^*$ RMSE (`S → A`) | WoB $L^*$ RMSE (`S → A`) |
| :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `20 ppem` | `10 px` | `0.86 px` | `7.25% → 4.98%` (`-31%`) | `0.94% → 1.23%` | `0.1039 → 0.1541` | `0.1014 → 0.0562` |
| `22 ppem` | `11 px` | `0.94 px` | `6.03% → 3.36%` (`-44%`) | `1.06% → 1.18%` | `0.0985 → 0.1479` | `0.0934 → 0.0482` |
| `24 ppem` | `12 px` | `1.03 px` | `4.42% → 2.29%` (`-48%`) | `0.91% → 0.97%` | `0.1023 → 0.1582` | `0.0990 → 0.0469` |
| `26 ppem` | `13 px` | `1.11 px` | `3.00% → 1.38%` (`-54%`) | `0.81% → 0.61%` | `0.0988 → 0.1569` | `0.0964 → 0.0404` |
| `28 ppem` | `14 px` | `1.20 px` | `1.69% → 0.71%` (`-58%`) | `0.72% → 0.47%` | `0.0987 → 0.1601` | `0.0944 → 0.0372` |
| `30 ppem` | `15 px` | `1.28 px` | `1.16% → 0.46%` (`-60%`) | `0.56% → 0.28%` | `0.0916 → 0.1520` | `0.0931 → 0.0353` |
| `32 ppem` | `16 px` | `1.37 px` | `0.94% → 0.34%` (`-64%`) | `0.42% → 0.26%` | `0.0927 → 0.1533` | `0.0921 → 0.0349` |

Even at 3× (`30–36 ppem`), Thin 200 still has `w_x = 1.28–1.54 px` (`1.16% → 0.46%` at 30 ppem; `0.48% → 0.17%` at 36 ppem) before finally crossing into zero phase shimmer at `39 ppem` (`w_x = 1.67 px`, `0.05% → 0.00%`).

---

## 4. Separating Sampling Corrections from Aesthetic Emboldening

| Observed Effect at 2× Retina (`20–32 ppem`) | Classification | Evidence |
| :--- | :--- | :--- |
| **Thin 200 phase stability (`20–32 ppem`)** | **Real sampling correction** | Stock has genuine subpixel Nyquist ripple (`0.94%–7.25%` peak CV, `14.1%` stem CV). Auto cuts phase ripple by `31%–64%` and stem CV to `10.7%`. |
| **Dark-mode (WoB) sRGB thinning (`20–32 ppem`)** | **Real compositing-gamma correction** *(better solved by linear-light blending where available)* | Stock loses `18.1%` physical linear luminance (`WoB/GT = 0.819`). Auto cuts WoB CIE $L^*$ RMSE by `47.4%` (`0.0956 → 0.0503`) across all 6 typefaces. |
| **Regular / Mono / Serif / CJK on Light (BoW) at `20–32 ppem`** | **Aesthetic emboldening** *(not a sampling fix)* | Stock already has `0.00%–0.02%` peak phase CV, clean edges (`Edge/GT = 1.02–1.09`), and zero counter collapse. Auto adds `+7%..+16%` coverage mass, increasing BoW $L^*$ RMSE by `+45%..+60%` and H/V contrast error (`+1.8..+21.4 pp`). |
| **Bold 700 (`20–32 ppem`) & all non-Thin faces at 3× (`30–48 ppem`)** | **Unnecessary modification** | $w_x = 2.57\text{–}5.00\text{ px}$; Stock peak CV is `0.00%`, edge gradient is `0.99–1.02×` GT, yet frozen Auto still modifies `35%–62%` of non-zero pixels. |
| **Centroid stability & counter preservation** | **Safeguards hold cleanly** | Mean centroid shift is `0.034 px` (phase jitter unchanged `0.333 → 0.335 px`); mean counter clog is `+0.0014` (slight darkening only in Noto Mono `20–22 ppem`: `0.043 → 0.065` / `0.063 → 0.088`). |

---

## 5. Regimes Where the Correct Automatic Decision Is to Leave Retina Text Unchanged

When designing a future Retina-aware gating policy (while keeping v2 Unified Auto frozen for current evaluation), the data points cleanly to an **optical-error-only pass-through boundary**:

| Regime | Recommended Automatic Behavior | Rationale |
| :--- | :--- | :--- |
| **Linear-light / HDR compositor (`Linear_HDR_Unified`) with $w_x \ge 1.65\text{ px}$** | **Leave unchanged (`dx = 0`, `polish = 0`)** | Linear-light blending already eliminates WoB/BoW gamma asymmetry, and above $w_x \ge 1.65\text{ px}$ geometric phase ripple is `0.00%`. |
| **Light-mode (BoW) sRGB with $w_x \ge 1.80\text{ px}$** *(all Bold at 2×; Regular Sans/Mono/Serif at $\ge 22\text{–}24\text{ ppem}$; CJK at $\ge 20\text{ ppem}$; all non-Thin at 3×)* | **Leave unchanged by default** *(opt-in "Rich / CoreText" aesthetic preset only)* | sRGB BoW already over-darkens edges (`1.10–1.22×` GT). Further emboldening degrades BoW $L^*$ fidelity and serif H/V stroke contrast without fixing any subpixel sampling defect. |
| **High-contrast serifs on Light (BoW) at $\ge 22\text{ ppem}$** | **Leave unchanged** | Preserves delicate hairline-to-stem contrast (`18.6%` vs `22.2%` error) and exact serif terminals. |
| **Thin / ExtraLight weights ($w_x < 1.60\text{ px}$)** *(e.g. Inter 200 at `20–32 ppem`)* | **Keep smoothing active** | Genuine subpixel Nyquist phase shimmer (`1.0%–7.3%` peak CV) persists even at native 2× Retina and is halved by PGOC + polish. |
| **Dark-mode (WoB) sRGB compositing (`20–32 ppem`)** *(when compositor cannot blend in linear light)* | **Keep foreground-aware coverage conditioning active** *(prefer lighter/zero outline expansion above $w_x \ge 1.8\text{ px}$)* | Cuts WoB $L^*$ error roughly in half (`0.0956 → 0.0503`) by offsetting sRGB edge gamma thinning. |

---

## 6. Native-Resolution 2× Retina Visual Evidence & Blinded A/B Study

To separate objective physical fidelity from human visual preference on actual HiDPI monitors, this study ships native-resolution (`1:1` physical pixel, zero resampling) visual artifacts:

- **Native 2× Retina Blinded A/B Study (18 trials, self-contained HTML):**
  - [`retina_2x_blind_study.html`](./retina_2x_blind_study.html) (also integrated directly into the interactive WebGPU lab's **Blind A/B → Native 2× Retina Study (18)** tab).
  - Covers all 6 typefaces across `20, 24, 28, 32 ppem` in both Light (BoW) and Dark (WoB) polarities, cryptographically randomized A/B side assignment, sealed labels until completion, and a viewing scale switcher (`1:1 Physical (dpr)`, `50% Logical (2× Retina)`, `100% Enlarged`).
  - **Viewing note:** On a native 2× Retina display (`devicePixelRatio === 2`), select **`1:1 Physical (dpr)`** (`50% CSS width`) so each stimulus pixel maps to exactly one hardware display pixel with zero browser resampling.
- **Unblinded Side-by-Side Contact Sheets (Left = Stock, Right = Frozen Auto):**
  - [`sheet_retina_2x_24ppem_light.png`](./sheet_retina_2x_24ppem_light.png) — `12 px @ 2× (24 ppem)` Light (BoW)
  - [`sheet_retina_2x_24ppem_dark.png`](./sheet_retina_2x_24ppem_dark.png) — `12 px @ 2× (24 ppem)` Dark (WoB)
  - [`sheet_retina_2x_28ppem_light.png`](./sheet_retina_2x_28ppem_light.png) — `14 px @ 2× (28 ppem)` Light (BoW)
- **Raw 126-Cell Dataset:** [`metrics.csv`](./metrics.csv)
- **Raw Lossless Pair Stimuli (36 PNGs + Manifest):** [`stimuli/`](./stimuli/) and [`stimuli_manifest.json`](./stimuli_manifest.json)
