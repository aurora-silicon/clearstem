# Linear-Light & HDR Optical Compensation Architecture (Experimental)

> **Status:** Separate experimental research & Rust/WGSL implementation (`rust/clearstem/src/linear_hdr.rs`, `rust/clearstem/src/wgsl.rs`, evaluated in `experiments/pgoc/src/pgoc_linear_hdr_eval.c`). Does **not** alter Clearstem's frozen sRGB `auto` mode (`0005`) or shipping presets.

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

1. **Stage 1 — 5-Bucket Foreground-Luminance-Modulated PGOC Outline:**
   - Quantizes $L_p$ to 5 cacheable buckets (`{0.00, 0.25, 0.50, 0.75, 1.00}`, bounded `<= 5×` cache).
   - Dark ink ($L_p = 0$) receives PGOC geometry-guarded outline compensation (`s_dark_geom = 1.45 × 0.60`), preserving hairline, counter, pixel-grid, and `>= 56 ppem` bypass protections.
   - Bright SDR white and HDR super-white ($L_p = 1.0$) receive **`0.0` outline dilation** (zero bright-on-dark outline bloom).
2. **Stage 2 — Valley- & Core-Guarded Linear Coverage Conditioning (`0 px` Padding):**
   - Strictly support-preserving (`0 → 0`, `255 → 255`) and **zero at perceptual mid-gray ($L_p = 0.50$)**.
   - Because pure saturated Red (`#FF0000`) has linear luminance $Y = 0.2126 \implies L_p = 0.498 \approx 0.50$, saturated **Red-on-Green** stays at **exact physical linear light (`0.000 ΔE` vs `22.10 ΔE` in sRGB)**!
   - Dark ink ($L_p < 0.50$) applies valley-guarded coverage lift (`gamma_dark = 0.56`, `beta_dark = 0.50`); bright/HDR ink ($L_p > 0.50$) applies core-support-guarded anti-bloom trimming (`gamma_light = 1.55`, `beta_light = 0.48`) so isolated 1-px bright strokes are never eroded.
   - Because Stage 1 and Stage 2 never inspect destination pixels, linear premultiplied rendering into transparent offscreen FBOs maintains **exact `0.0000 ΔE` associativity**.

---

## 3. Unseen 24-Face Quantitative Evaluation (`10–32 ppem`)

Full CSV: [`results/linear_hdr_evaluation.csv`](results/linear_hdr_evaluation.csv). Visual contact sheet: [`results/snapshots/linear_hdr_comparison.png`](results/snapshots/linear_hdr_comparison.png).

| Pipeline | `BoW/GT` | `WoB/GT` | `WoB/BoW` (→ `1.0`) | `PhCV%` (↓) | `E_BoW` / `E_WoB` | `GeomD%` (↓) | `OptBrk%` (↓) | `Red/Green ΔE` (↓) | `Blue/White ΔE` (↓) | `Tr FBO ΔE` (↓) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `Stock_sRGB` | `0.994` | `0.994` | `1.000` | `0.03%` | `0.740 / 0.740` | `0.00%` | `0.00%` | `22.10` | `31.40` | `0.000` |
| `Unified_Auto_sRGB` | `1.130` | `1.130` | `1.000` | `0.27%` | `0.770 / 0.770` | `0.53%` | `0.00%` | `22.10` | `31.40` | `0.000` |
| `Stock_Linear` | `0.719` | `1.323` | `1.839` | `1.91%` | `0.643 / 0.800` | `0.00%` | `50.91%` | `0.00` | `0.00` | `0.000` |
| `Unified_Auto_Linear` | `0.835` | `1.457` | `1.744` | `1.58%` | `0.677 / 0.822` | `0.53%` | `39.08%` | `0.00` | `0.00` | `0.000` |
| `Linear_FG_GeomOnly` | `0.801` | `1.323` | `1.652` | `1.84%` | `0.675 / 0.800` | `0.53%` | `45.58%` | `0.00` | `0.00` | `0.000` |
| **`Linear_HDR_Unified`** | **`1.049`** | **`1.095`** | **`1.044`** | **`1.09%`** | **`0.727 / 0.777`** | **`1.17%`** | **`23.00%`** | **`0.000`** | **`10.95`** | **`0.000`** |

![Linear-Light & HDR Visual Comparison](results/snapshots/linear_hdr_comparison.png)

### Candid Trade-Offs
- **Chromatic trade-off on dark saturated colors:** Pure saturated Blue (`#0000FF`) has low linear luminance ($Y = 0.0722 \implies L_p = 0.30 < 0.50$), so Stage 2 modestly lifts blue-on-white edges (`Blue/White ΔE = 10.95` vs `0.00` stock linear, still `~3×` cleaner than sRGB's `31.40`).
- **Cache footprint:** Requires up to 5 foreground-lightness buckets (unlike sRGB `auto`'s `1×` cache), matching standard `SkMaskGamma` bucketed atlas economics.
- **Rust & WGSL availability:** Implemented in [`rust/clearstem/src/linear_hdr.rs`](../../rust/clearstem/src/linear_hdr.rs) and `clearstem_condition_linear_hdr_alpha` in [`rust/clearstem/src/wgsl.rs`](../../rust/clearstem/src/wgsl.rs) for `wgpu` / Vello / HDR renderers.
