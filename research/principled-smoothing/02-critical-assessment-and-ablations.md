# Phase 2: Critical Assessment of Existing Algorithms & 7-Architecture Ablation Study

> **Goal:** Critique Clearstem's own implementations (`coretext` on `main`, PR #13 `experiment/adaptive-macos-smoothing`) just as aggressively as stock FreeType/linear-light/macOS baselines, and isolate the contribution of each rendering mechanism via a controlled 7-architecture ablation across synthetic fixtures, a 69-face dev corpus, and a strictly disjoint 25-face held-out corpus.

---

## 1. Aggressive Critique of Existing Clearstem Implementations

### 1.1 Clearstem `coretext` (`main`, modeled as `A4_legacy_coretext`)
Clearstem's current `coretext` preset works well on many standard UI fonts, which makes it tempting to keep patching around its edges. A first-principles audit reveals **six structural flaws** that limit upstream adoptability:

1. **Metadata proxy instead of actual outline geometry:** `tt_stem_darkening_params` estimates stem width from `OS/2 usWeightClass` via `40 + 35 * (weight / 400)`. This breaks whenever a typeface has atypical stroke-to-weight ratios (condensed faces like `Nimbus Sans Narrow`, high-contrast Display/Didone serifs, `GRAD` axes, or variable fonts where `usWeightClass` reflects the default master rather than the active `wght` coordinate unless explicitly re-queried).
2. **Hard-coded Adobe 2013 piecewise breakpoints & Retina cliff:** The four-point curve `(500,325), (1000,250), (1667,200), (2333,0)` drops to `0.000 px` abruptly around `25–31 ppem` for Regular text (`dx = 0.219 px` at `20–28 ppem` → `0.014 px` at `32 ppem` in dev; `0.000 px` at `32 ppem` in held-out; visible as the sharp purple knee in `charts/size_continuity_curves.png`). Users on 2× Retina displays (where 11–14 pt body/UI text rasterizes at `22–28 ppem`) sit directly on the steepest collapse slope.
3. **Arbitrary `n_contours > 6` step attenuation:** A 6-contour glyph gets `100%` dilation, while a 7-contour glyph abruptly drops to `85.7%`. Worse, 2-contour Latin glyphs with tiny enclosed holes (`e, a, g, o, 8`) get **0%** counter-clearance protection — resulting in the worst interior counter luminance of all 7 architectures on our `0.75 px` counter ring (`0.636` vs `0.678` PGOC / `0.704` G3 / `0.749` sRGB) and the highest counter-plugging rate on dense held-out `Noto Serif CJK Bold` (`1.6%`, and `0.877` mean openness vs `0.898` PGOC).
4. **Corrupts pixel-aligned vector fonts:** On both our synthetic `1.00 px` pixel-grid fixture (`66.67%` pixels corrupted!) and real `Unbroken-Regular.ttf` at its native `10` and `20 ppem` grids (`71.17%` and `58.96%` pixels corrupted!), `A4_legacy_coretext` destroys the pixel-perfect design unless external Fontconfig/toolkit opt-outs exist (which 0/5 stock toolkits currently read).
5. **Large BoW/WoB polarity asymmetry under fixed `γ = 1.8`:** Because `SkMaskGamma(1.8, 0.25)` uses a fixed `γ = 1.8` blend for both polarities, `WoB/BoW = 1.474` on the dev corpus (`1.621` at `10–16 ppem`) and `1.431` on held-out — making white-on-black text noticeably heavier than black-on-white text.
6. **Binary `hintnone` assumption:** Abandoning vertical alignment universally leaves horizontal stroke edge sharpness at `0.496` across `10–16 ppem` (both dev and held-out), trailing continuous Y-alignment (`0.563` dev / `0.553` held-out) by `11–13%`.

### 1.2 PR #13 Adaptive macOS-Fit Prototype (`experiment/adaptive-macos-smoothing`, modeled as `A5_pr13_macos_fit`)
PR #13 attempted to replicate our macOS 15.8.3 CoreGraphics measurements directly by fitting `min(0.603, ppem * (0.01176 + 0.02084 * b/4))` across 5 foreground luminance buckets (`b ∈ 0..4`). Our controlled ablation confirms why **mimicking macOS's offscreen empirical curve directly is an architectural dead end**:

1. **5× glyph-cache blowup:** Keying FreeType/Cairo/GTK4 rasterized glyph masks by foreground luminance bucket multiplies glyph-cache memory up to `5×` (previously measured at `1,142 KiB` vs `657 KiB` on Cairo for 5 shades alone). Upstream FreeType/Cairo/Skia maintainers will rightly reject multiplying the glyph atlas by foreground color when compositor-side blending achieves better symmetry at `1×` cache.
2. **Worst polarity asymmetry of all 7 architectures when paired with linear light (`WoB/BoW = 2.121` dev / `1.999` held-out; `2.738` on 1.00 px stem!):** Dilating WoB *more* geometrically on top of linear-light blending compounds linear light's natural WoB blooming instead of canceling it. (This proves that macOS's measured `2.75×` effective WoB expansion on `CGBitmapContext` reflects CoreGraphics's specific internal transfer pipeline and cannot simply be transplanted onto linear-light alpha compositing.)
3. **Zero weight sensitivity & unnecessary large-size intervention:** Expands `32 ppem` glyphs by a massive `0.376 px` (nearly `4×` PGOC's `0.088 px`) and treats `wght=200` and `wght=700` identically, causing `-14.8%` `w200/w400` and `+8.8%` `w700/w400` weight-ladder distortion on Inter Variable at `14 ppem`!
4. **Higher fractional-phase shimmer at small sizes:** Because `0.01176 * ppem` only delivers `0.14–0.16 px` BoW at `12–14 ppem`, `PhCV` at `10–16 ppem` is `6.20%` (dev) / `4.79%` (held-out) — nearly **double** PGOC (`3.41%` / `2.45%`) and **2.4×** `A7_pgoc_cont_y` (`2.87%` / `2.02%`).

### 1.3 Stock Baselines (`A1_stock_srgb`, `A2_stock_linear`, `A3_coverage_only`)
- **`A1_stock_srgb` (Unhinted + sRGB blend):** Surprisingly strong objective baseline! Because sRGB blending approximates CIE $L^*$ perceptual linearity (`sRGB ≈ L*^1.25`), it achieves near-ideal `WoB/BoW = 1.054` (dev) / `1.047` (held-out), `Ink/GT = 0.971`, and `0.00%` pixel-font corruption. **Why it is still insufficient alone:** Physically incorrect sRGB blending produces dark color fringes on colored text on colored backgrounds (e.g., red on green or saturated UI accents), suffers `22.06%` phase shimmer on `1.00 px` stems (mean peak contrast `0.738`), and lacks sub-pixel vertical bar alignment at `10–16 ppem`.
- **`A2_stock_linear` (Unhinted + exact IEC 61966-2-1 linear light):** Physically exact for chromatic compositing, **catastrophic for uncompensated text** — severe BoW washout (`Ink/GT = 0.620` at `10–16 ppem`, `-38%` ink loss!), worst phase shimmer (`40.78%` on `1.00 px` stem, `7.84%` dev `10–16 ppem`), massive weight-ladder distortion (`w200/w400 = -24.4%`, `w700/w400 = +18.0%`), and severe polarity asymmetry (`WoB/BoW = 2.391` at `10–16 ppem`).
- **`A3_coverage_only` (Zero geometry change + foreground-aware coverage power curve in linear light):** Directly tests the hypothesis *"Can coverage/gamma alone solve sampling without touching outline geometry?"* **Empirical verdict: No.** While coverage shaping recovers part of BoW ink (`0.620 → 0.805` at `10–16 ppem`) and halves linear light's weight distortion, it **cannot** restore lost spatial-frequency contrast: edge sharpness actually *drops* to the lowest of all 7 architectures (`ShH = 0.482` dev / `0.484` held-out; `ShV = 0.498` / `0.516`) because raising $\alpha^p$ ($p < 1$) fattens soft anti-aliased fringes instead of sharpening the stroke core, and `PhCV` remains `4.67%` (held-out `10–16 ppem`) — almost `2×` higher than geometry-compensated `A6`/`A7`.

---

## 2. Controlled 7-Architecture Ablation Results

All 7 architectures were evaluated inside the exact same independent C harness ([`harness/ref_renderer.c`](harness/ref_renderer.c)) using pure `FT_LOAD_NO_SCALE` outlines (zero host-FreeType contamination), HarfBuzz shaping, `ftgrays` analytic coverage, and identical metric code across **69 dev faces × 8 sizes (`10–32 ppem`)** and **25 strictly disjoint held-out faces × 8 sizes (`10–32 ppem`)**.

### 2.1 Overall Dev Corpus Summary (69 Faces, 13 Scripts, `10–32 ppem`)

| Architecture | Stage 1 (Hint) | Stage 2 (Geom) | Stage 3 (Comp) | Max Adv Err | Clip % | Phase CV % ↓ | Peak C ↑ | BoW Ink/GT (1.0) | WoB/BoW (1.0) | Edge ShH ↑ | Counter Open ↑ | Mean Δx (px) | Geom µs/g | Cache |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`A1_stock_srgb`** | None | G0 Identity | C0 sRGB | `0.0000` | `0.00` | `1.52%` | `0.964` | `0.971` | `1.054` | `0.570` | `0.973` | `0.000` | `2.12` | `1×` |
| **`A2_stock_linear`** | None | G0 Identity | C1 Linear | `0.0000` | `0.00` | `4.24%` | `0.901` | `0.701` | `1.992` | `0.502` | `0.986` | `0.000` | `2.07` | `1×` |
| **`A3_coverage_only`** | None | G0 Identity | C3 Cov-Only | `0.0000` | `0.00` | `3.08%` | `0.922` | `0.844` | `1.587` | `0.482` | `0.975` | `0.000` | `2.04` | `1×` |
| **`A4_legacy_coretext`** | None | G1 Legacy CT | C2 γ=1.8,c=.25 | `0.0000` | `0.00` | `1.82%` | `0.968` | `0.975` | `1.474` | `0.536` | `0.968` | `0.209` | `3.18` | `1×` |
| **`A5_pr13_macos_fit`** | None | G2 PR#13 5-bkt | C1 Linear | `0.0000` | `0.00` | `3.23%` | `0.939` | `0.841` | `2.121` | `0.528` | `0.980` | `0.229` | `3.28` | **`5×`** |
| **`A6_pgoc_principled`** | None | **G4 PGOC** | **C2 Fg-Aware** | `0.0000` | `0.00` | `1.81%` | `0.964` | `0.959` | **`1.221`** | `0.541` | `0.972` | `0.143` | `3.29` | **`1×`** |
| **`A7_pgoc_cont_y`** | **H2 Cont-Y** | **G4 PGOC** | **C2 Fg-Aware** | `0.0000` | `0.00` | **`1.54%`** | **`0.969`** | **`0.977`** | **`1.208`** | **`0.572`** | `0.973` | `0.143` | `2.99` | **`1×`** |

### 2.2 Clean Mechanism Attribution (What Actually Causes Each Improvement)

Comparing adjacent pairs in the ablation matrix cleanly separates every effect:

1. **Compositing space (`A1 → A2`):** Switching from sRGB to pure linear light causes **`-27.8%` BoW ink washout**, **`+179%` worse phase shimmer (`1.52% → 4.24%`)**, and **`WoB/BoW` explosion (`1.054 → 1.992`)**.
2. **Coverage-only compensation (`A2 → A3`):** Recovers half the BoW ink (`0.701 → 0.844`) and lowers shimmer (`4.24% → 3.08%`), **but degrades edge sharpness (`0.502 → 0.482`)** and still leaves `WoB/BoW = 1.587` and `-19.5%` BoW washout at `10–16 ppem`.
3. **Geometry compensation + foreground-aware compositor (`A3 → A6`):** Adding `G4 PGOC` (`+1.2 µs/glyph` net over identity) + `C2` foreground-aware gamma restores BoW ink fidelity (`0.959` overall, `0.960` at `10–16 ppem`, `0.958` at `20–28 ppem`), cuts phase shimmer by **41%** (`3.08% → 1.81%`), improves edge sharpness (`0.482 → 0.541`), cuts polarity asymmetry in half vs legacy `coretext` (`1.474 → 1.221`) and by **80%** vs `A5` (`2.121 → 1.221`), preserves `1×` glyph cache, and eliminates `100%` of pixel-aligned corruption on native grids.
4. **Smooth continuous Y-alignment (`A6 → A7`):** Adding `H2` (`λ_y = smoothstep(22, 13, ppem)`, strictly Y-only) keeps horizontal advance error at exact **`0.000000 px`**, raises small-size (`10–16 ppem`) horizontal edge sharpness by **`+12.4%`** (`0.501 → 0.563` dev; `0.503 → 0.553` held-out), reduces `10–16 ppem` phase CV further (`3.41% → 2.87%` dev; `2.45% → 2.02%` held-out), and vanishes identically (`λ_y = 0`) at `≥ 22 ppem` where Retina & display text need zero vertical snapping!

![Size Continuity and Mechanism Separation](charts/size_continuity_curves.png)

---

## 3. Weight-Ladder Fidelity Audit (Inter Variable `wght=200..700` at `14 ppem`)

True vector area ratios at `14 ppem`: `w200 / w400 = 0.527`, `w700 / w400 = 1.524`.

| Architecture | `w200 / w400` (err vs GT) | `w700 / w400` (err vs GT) | Assessment |
|---|---:|---:|---|
| `A1_stock_srgb` | `0.508` (`-3.8%`) | `1.529` (`+0.3%`) | Preserves hierarchy cleanly |
| `A2_stock_linear` | `0.399` (**`-24.4%`**) | `1.798` (**`+18.0%`**) | Severe thin washout exaggerates contrast |
| `A3_coverage_only` | `0.492` (`-6.7%`) | `1.631` (`+7.0%`) | Moderate bold skew |
| `A4_legacy_coretext` | `0.541` (`+2.5%`) | `1.515` (`-0.6%`) | Good on Inter (whose `usWeightClass` matches), fails when metadata disagrees |
| `A5_pr13_macos_fit` | `0.449` (**`-14.8%`**) | `1.658` (`+8.8%`) | Weight-blind dilation fails to protect Thin |
| **`A6_pgoc_principled`** | `0.493` (`-6.5%`) | `1.479` (`-3.0%`) | Balanced hierarchy derived purely from outline geometry |
| **`A7_pgoc_cont_y`** | `0.491` (`-6.9%`) | `1.479` (`-3.0%`) | Identical hierarchy preservation with sharper horizontal bars |

> **Important honest finding:** An early unguarded version of `G4` without a proportional thin-stem cap (`rel_cap = 0.14 * w_px`) over-fattened `wght=200` by `+25.7%` because `1 / (1 + (w/w0)^2)` assigns its largest absolute dilation to the thinnest stems. Adding the proportional thin-stem guard (`rel_cap · tanh(raw / rel_cap)`) reduced `w200/w400` error from `+25.7%` down to `-6.5%` — proving the value of testing against explicit weight-progression invariants rather than guessing curves.
