# Linear-Light & HDR Optical Compensation Architecture (Experimental)

> **Status:** Separate experimental research & Rust/WGSL implementation ([`rust/clearstem/src/linear_hdr.rs`](../../rust/clearstem/src/linear_hdr.rs), [`rust/clearstem/src/wgsl.rs`](../../rust/clearstem/src/wgsl.rs), evaluated in [`experiments/pgoc/src/pgoc_linear_hdr_eval.c`](src/pgoc_linear_hdr_eval.c)). Does **not** alter Clearstem's frozen sRGB `auto` mode (`0005`) or shipping presets.

---

## 1. Why sRGB-Tuned Optical Compensation Fails in Linear-Light / HDR Pipelines

In genuinely linear-light compositors (`GL_FRAMEBUFFER_SRGB`, linear Vello/wgpu, scRGB, and ITU-R BT.2408 PQ HDR pipelines), alpha blending computes $L_{\text{out}} = c \cdot L_{\text{fg}} + (1 - c) \cdot L_{\text{bg}}$ in physical light. Because human lightness perception is nonlinear ($V \approx L^{1/2.2}$), a `50%` coverage pixel sits at perceived lightness `0.73`:

- **Black-on-White (`BoW`)** loses almost half its fringe ink (`BoW/GT = 0.719`), looking ghostly and breaking 1-px stroke walls (`OptWallBrk = 50.91%`).
- **White-on-Black (`WoB`)** gains perceptual ink (`WoB/GT = 1.323`), creating a **`1.839×`** polarity asymmetry (`WoB/BoW`).
- Naively running our foreground-agnostic sRGB `auto` mode in linear light **worsens dark-mode bloom (`WoB/GT = 1.457`)** while leaving light mode thin (`BoW/GT = 0.835`).

---

## 2. Two-Stage Foreground-Luminance-Only Architecture (`Linear_HDR_Unified`)

Unlike `C2_TRUE` (which required destination background readback and broke transparent offscreen FBOs by `14.5–17.2 ΔE`), our Linear-Light / HDR pipeline depends **strictly on glyph geometry and normalized foreground luminance**:

$$Y_{\text{rel}} = \operatorname{clamp}\!\left(\frac{Y_{\text{fg,lin}}}{Y_{\text{sdr\_white}}},\; 0,\; 1\right), \qquad L_p = \operatorname{srgb\_from\_linear}(Y_{\text{rel}})$$

where $Y_{\text{sdr\_white}} = 1.0$ in scRGB/linear sRGB or $203\text{ nits}$ per ITU-R BT.2408 in PQ HDR. Super-white HDR UI highlights (`2×–4×` SDR white, `406–812 nits`) clamp cleanly to $Y_{\text{rel}} = 1.0$.

1. **Stage 1 — 5-Bucket Foreground-Luminance-Modulated PGOC v2 Outline:**
   - Quantizes $L_p$ to 5 cacheable buckets (`{0.00, 0.25, 0.50, 0.75, 1.00}`).
   - Explicitly selects **PGOC v2** (`PgocMode::Auto` in Rust / `FT_OPTCOMP_AUTO` in FreeType `0005`, with `coverage_beta = 0.0` so Stage 2 linear/HDR conditioning replaces sRGB polish). This guarantees all PGOC v2 geometry safeguards remain active:
     - **Open-aperture clearance** (`min_gap_x` / `min_gap_y` cap),
     - **Per-contour detached-dot / diacritic attenuation** (`c_scale`),
     - **Single-contour notch guard** (`w < 0.55 * w_hyd`),
     - **Pixel-grid exemption**, and
     - **Continuous `32→56 ppem` smoothstep taper + exact `>= 56 ppem` bypass** (verified on InterVariable `H`: `14 ppem` ink ratio `1.1578`, `44 ppem` tapered to `1.0083`, `56 ppem` exact `0` changed pixels / `1.0000`).
   - Bright SDR white and HDR super-white ($L_p = 1.0$, bucket `4`) receive **`0.0` outline dilation** (zero bright-on-dark outline bloom).

2. **Stage 2 — Valley- & Core-Guarded Linear Coverage Conditioning (`0 px` Padding):**
   - Strictly support-preserving (`0 → 0`, `255 → 255`) and zero at perceptual mid-gray ($L_p = 0.50$).
   - Dark ink ($L_p < 0.50$) applies valley-guarded coverage lift (`gamma_dark = 0.56`, `beta_dark = 0.50`); bright/HDR ink ($L_p > 0.50$) applies core-support-guarded anti-bloom trimming (`gamma_light = 1.55`, `beta_light = 0.48`) so isolated 1-px bright strokes are never eroded.
   - Because neither stage inspects destination pixels, linear premultiplied rendering into transparent offscreen FBOs maintains **exact `0.0000 ΔE` associativity**.

---

## 3. Caching Architecture: 5-Bucket Geometry vs. Stage 2 Conditioning

Because Stage 1 depends on quantized 5-bucket lightness while Stage 2 can evaluate continuous foreground luminance, `rust/clearstem/src/linear_hdr.rs` explicitly defines two cache modes (`LinearHdrCacheMode`), both strictly bounded to **`<= 5×` total A8 atlas entries** (zero per-color atlas explosion):

| Mode | Stage 1 Atlas | Stage 2 Execution | Total Mask Variants | Continuous Color / Gradient Fidelity |
|---|---|---|---:|---|
| **`DrawTimeShader`** *(Recommended for GPU / `wgpu` / Vello / Skia Ganesh)* | 5-bucket A8 glyph atlas (`bucket ∈ 0..4`) | Runs at **draw time** in the fragment shader (`clearstem_condition_linear_hdr_alpha` in `wgsl.rs`), sampling 4 cardinal neighbors `(L, R, T, B)` from the cached A8 atlas using continuous `fg_lin` and `y_sdr_white` | **`<= 5×`** (0 extra masks for Stage 2) | Exact continuous foreground luminance (no bucket stepping on animations/gradients) |
| **`Cached5Bucket`** *(For CPU atlas renderers without custom fragment shaders)* | 5-bucket A8 glyph atlas | Pre-baked at rasterization time using the **same 5 quantized buckets** (`q_Lp = bucket * 0.25`) | **`<= 5×`** (0 extra masks for Stage 2) | Bounded mid-bucket quantization drift (measured below) |

### Quantified Mid-Bucket Drift (`DrawTimeShader` vs. `Cached5Bucket`)
Measured on rendered 14 ppem `InterVariable` text (`"Hamburgefonstiv 012345"`) at worst-case mid-bucket foreground lightness values (`Lp` halfway between bucket centers):

| Foreground `Lp` | Quantized Bucket (`q_Lp`) | Mean CIE76 `ΔE` (active px) | Max CIE76 `ΔE` |
|---:|---:|---:|---:|
| `0.124` (near-black on white) | `0` (`0.00`) | `4.412` | `9.856` |
| `0.374` (dark-gray on white) | `1` (`0.25`) | `2.116` | `4.428` |
| `0.626` (light-gray on black) | `3` (`0.75`) | `2.608` | `7.131` |
| `0.876` (near-white on black) | `4` (`1.00`) | `3.776` | `18.186` |

At canonical black (`Lp = 0.00`) and white (`Lp = 1.00`), `DrawTimeShader` and `Cached5Bucket` are bit-identical (`0.000 ΔE`). For arbitrary foreground colors or smoothly animating text opacity/luminance, `DrawTimeShader` avoids the `2.1–4.4 mean ΔE` bucket-boundary steps without adding any cached mask variants.

---

## 4. Unseen 24-Face Quantitative Evaluation (`10–32 ppem`, PGOC v2 Stage 1)

Full CSV: [`results/linear_hdr_evaluation.csv`](results/linear_hdr_evaluation.csv). Visual contact sheet: [`results/snapshots/linear_hdr_comparison.png`](results/snapshots/linear_hdr_comparison.png).

| Pipeline | `BoW/GT` | `WoB/GT` | `WoB/BoW` (→ `1.0`) | `PhCV%` (↓) | `E_BoW` / `E_WoB` | `GeomD%` (↓) | `OptBrk%` (↓) | `Tr FBO ΔE` (↓) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `Stock_sRGB` | `0.994` | `0.994` | `1.000` | `0.03%` | `0.740 / 0.740` | `0.00%` | `0.00%` | `0.0000` |
| `Unified_Auto_sRGB` | `1.130` | `1.130` | `1.000` | `0.27%` | `0.770 / 0.770` | `0.53%` | `0.00%` | `0.0000` |
| `Stock_Linear` | `0.719` | `1.323` | `1.839` | `1.91%` | `0.643 / 0.800` | `0.00%` | `50.91%` | `0.0000` |
| `Unified_Auto_Linear` | `0.835` | `1.457` | `1.744` | `1.58%` | `0.677 / 0.822` | `0.53%` | `39.08%` | `0.0000` |
| `Linear_FG_GeomOnly` | `0.826` | `1.323` | `1.602` | `1.79%` | `0.682 / 0.800` | `0.85%` | `42.60%` | `0.0000` |
| **`Linear_HDR_Unified`** | **`1.079`** | **`1.095`** | **`1.016`** | **`1.05%`** | **`0.732 / 0.777`** | **`1.38%`** | **`19.49%`** | **`0.0000`** |
| `Linear_HDR_5Bucket` | `1.079` | `1.095` | `1.016` | `1.05%` | `0.732 / 0.777` | `1.38%` | `19.49%` | `0.0000` |

---

## 5. End-to-End Multi-Glyph Chromatic Accuracy (Including Modified Geometry)

Unlike a 1D alpha-ramp test on unmodified coverage, the table below evaluates **full end-to-end rendered multi-glyph text** (`"Hamburgefonstiv 012345"` at 14 & 20 ppem across `InterVariable` and `SourceSerif4-Regular`, including Stage 1 modified PGOC v2 outlines + Stage 2 coverage conditioning + compositing) against **4× supersampled true physical linear-light ground truth** (mean / 95th-percentile CIE76 `ΔE` over all active glyph pixels):

| Pipeline | `Red on Green` (Mean / P95 `ΔE`) | `Blue on White` (Mean / P95 `ΔE`) | `Cyan on Red` (Mean / P95 `ΔE`) | `Yellow on Blue` (Mean / P95 `ΔE`) | `MidGray on White` (Mean / P95 `ΔE`) |
|---|---:|---:|---:|---:|---:|
| `Stock_sRGB` | `17.20 / 35.24` | `23.97 / 51.24` | `16.64 / 33.10` | `20.57 / 42.24` | `2.53 / 5.69` |
| `Unified_Auto_sRGB` | `26.28 / 59.15` | `35.89 / 72.88` | `14.22 / 29.18` | `21.70 / 47.16` | `6.38 / 12.81` |
| **`Stock_Linear`** *(spatial floor)* | **`2.21 / 7.21`** | **`1.93 / 6.75`** | **`2.19 / 7.66`** | **`3.20 / 10.52`** | **`0.60 / 2.00`** |
| `Unified_Auto_Linear` | `14.55 / 30.57` | `12.52 / 28.98` | `13.47 / 29.87` | `19.98 / 39.42` | `3.96 / 8.42` |
| `Linear_FG_GeomOnly` | `6.76 / 15.59` | `7.93 / 21.69` | `2.19 / 7.66` | `3.20 / 10.52` | `1.84 / 4.38` |
| **`Linear_HDR_Unified`** | **`6.76 / 15.59`** | **`15.17 / 31.13`** | **`19.12 / 44.39`** | **`30.56 / 68.96`** | **`1.84 / 4.38`** |
| `Linear_HDR_5Bucket` | `6.76 / 15.59` | `17.19 / 34.35` | `23.45 / 56.58` | `32.36 / 74.19` | `1.84 / 4.38` |

![Linear-Light & HDR Visual Comparison](results/snapshots/linear_hdr_comparison.png)

### Honest Chromatic & Architectural Trade-Offs
- **No optical compensation is "0.00 ΔE" end-to-end:** Any intentional outline expansion (Stage 1) or edge coverage modification (Stage 2) intentionally shifts edge pixels relative to unmodified 4× linear ground truth (`Stock_Linear` sets the 1× spatial-sampling floor at `1.9–3.2 mean ΔE`).
- **`Red on Green` & `Blue on White`:** `Linear_HDR_Unified` cuts `Red on Green` error by **2.5×** vs `Stock_sRGB` (`6.76` vs `17.20`) and **3.9×** vs `Unified_Auto_sRGB` (`26.28`), and cuts `Blue on White` error vs `Stock_sRGB` (`15.17` vs `23.97`). However, `Red on Green` is **`6.76 mean ΔE`** (not `0.00`) because Stage 1 still applies bucket-2 outline dilation at $L_p = 0.50$.
- **High-luminance saturated pairs (`Cyan on Red`, `Yellow on Blue`):** Because Cyan ($L_p = 0.90$) and Yellow ($L_p = 0.97$) have high foreground luminance, Stage 2's bright-ink anti-bloom trims their edge alpha — which intentionally suppresses bright-on-dark bloom (`WoB/GT: 1.323 → 1.095`) but increases CIE76 `ΔE` vs unmodified linear coverage (`19.12` on `Cyan/Red`, `30.56` on `Yellow/Blue`). Applications requiring unmodified physical chromatic accuracy on saturated bright foregrounds should use `Stock_Linear` (or `Linear_FG_GeomOnly` for dark-only outline lift without bright-ink trimming).
- **Cache footprint & HDR safety:** Both `DrawTimeShader` and `Cached5Bucket` stay bounded at `<= 5×` atlas variants, preserve exact `0.0000 ΔE` transparent offscreen FBO associativity, and clamp HDR super-white text (`2×–4×` SDR paper white = `406–812 nits`) cleanly to the zero-dilation anti-bloom branch.
