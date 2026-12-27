# Phase 1: Fundamentals of Principled, Display-Agnostic Font Rendering

> **Scope:** Source-grounded synthesis of typeface design intent, 2D sampling & antialiasing theory, hinting vs continuous grid-fitting, optical stem compensation & local feature size geometry, and color science / perceptual compositing — establishing the mathematical foundations for Clearstem's display-agnostic rendering policy.

---

## 1. Typeface Design and Designer Intent

A digital typeface is not an arbitrary polygon soup; it is an optical system encoded in outline coordinates, metrics, hinting programs, and OpenType variation/table metadata. Any rendering intervention that ignores these contracts risks violating the designer's intent.

### 1.1 Outline Hinting and Optical Metadata Contracts
- **TrueType instructions (`fpgm`, `prep`, `cvt `, `glyf` bytecode):** Turing-complete stack-machine programs authored to preserve stem-weight regularity, alignment zones, diagonal stroke survival, and counter openness at coarse pixel grids (historically 9–18 ppem on 96 DPI CRTs). Modern ClearType-mode bytecode (Microsoft *ClearType Font Collection*, Stamm 1998–2009; FreeType `TT_INTERPRETER_VERSION_40`) suppresses horizontal grid-fitting ("Y-direction only" / subpixel ClearType) to preserve fractional horizontal rhythm while snapping vertical cap-height, x-height, baseline, and horizontal bar stems.
- **CFF / CFF2 stem hints and Blue Zones (`Private` dict `BlueValues`, `OtherBlues`, `StdHW`, `StdVW`, `StemSnapH/V`):** Declarative rather than imperative. Blue zones encode optical overshoots (typically 10–18 FUnits on a 1000-UPEM grid) so round bowls (`o, c, e, s`) and pointed apexes (`A, V`) align optically with flat baselines and x-heights at small sizes without visibly shrinking, while allowing the overshoot to emerge above `BlueScale` (Adobe *CFF Engine* / Dave Arnold, FreeType `cf2hints.c`).
- **OpenType design axes & tables:**
  - `wght` (Weight) and `wdth` (Width): Encode deliberate typographic hierarchy (e.g., `wght=200` vs `400` vs `700`). A renderer that adds a uniform absolute dilation regardless of stroke thickness compresses the `Thin → Regular → Bold` contrast ladder.
  - `opsz` (Optical Size, OpenType 1.8+): Encodes the *designer's own* optical compensation — wider tracking, taller x-height, more open counters, lower stroke contrast, and heavier hairlines at small sizes (e.g., 6–12 pt) versus tighter, higher-contrast display cuts (36–72 pt). Applying aggressive renderer-side stem fattening on top of a small-`opsz` optical master double-compensates if the algorithm does not read actual scaled outline stroke widths.
  - `GRAD` (Grade): Adjusts perceived ink weight *without* changing glyph advance widths or line breaks — specifically designed for polarity compensation (dark mode vs light mode) and print-substrate compensation. Where a font exposes `GRAD`, designer-authored grade is strictly superior to uniform geometric dilation.
  - `gasp` (Grid-fitting and Scan-conversion Procedure): Declares per-ppem-range designer intent for grid-fitting (`GASP_GRIDFIT`), grayscale antialiasing (`GASP_DOGRAY`), symmetric vertical smoothing (`GASP_SYMMETRIC_GRIDFIT`), and symmetric smoothing (`GASP_SYMMETRIC_SMOOTHING`).
  - **Embedded bitmap strikes (`EBDT`/`EBLC`, `CBDT`/`CBLC`, `sbix`) and pixel-aligned vector outlines:** Represent explicit pixel-grid contracts. As documented in Clearstem's prior study of Erik's `Unbroken-Regular.ttf` (`upem=1000`, `100 FUnits/px` on `10/20/30 ppem`), pixel-aligned vector fonts place 100% of H/V stem edges on exact integer pixel boundaries while pairing them with smooth quadratic-Bézier curved bowls. Any unguarded geometry dilation or compositor contrast LUT violates that contract.

### 1.2 Geometric Fidelity vs Perceived Fidelity
- **Geometric fidelity** preserves the exact 2D outline boundary and horizontal/vertical proportions (unrounded linear advance widths, exact curvature, unshifted vertex coordinates).
- **Perceived fidelity** preserves the *visual appearance* intended by the designer under finite pixel sampling and human visual perception: relative stroke weight across `Thin..Black`, vertical-to-horizontal contrast in serifs (`Didone`, `Transitional`, `Garalde`), open interior counters (`e, a, g, o, 8`, Arabic `ه/م`, dense CJK `鬱/龍`), crisp separation of diacritics (`ä, é, ă`, Devanagari matras, Thai tone marks), and uniform typographic gray ("color") across a paragraph.
- **Crucial insight:** At high resolution (`w_stem >= 3.0 px`), geometric fidelity and perceived fidelity converge — **the optimal intervention is zero**. At small physical pixel sizes (`w_stem <= 2.0 px`), pure geometric area coverage filtered through a nonlinear electro-optical transfer function (sRGB) and finite square-pixel sampling diverges sharply from perceived fidelity.

---

## 2. Sampling Theory and Antialiasing

### 2.1 Analytic Area Coverage as Box-Filter Prefiltering
FreeType's `ftgrays` and Fontations/Skrifa's `zeno` compute exact analytic polygon coverage over each unit pixel cell $[i, i+1) \times [j, j+1)$. Mathematically, this equals convolving the continuous indicator function of the glyph outline $I(x, y) \in \{0, 1\}$ with a 2D separable box filter $h_{\text{box}}(x, y) = \operatorname{rect}(x)\operatorname{rect}(y)$ and sampling on the integer lattice $\mathbb{Z}^2$:

$$\alpha_{i,j} = (I * h_{\text{box}})(i + \tfrac{1}{2}, j + \tfrac{1}{2})$$

The continuous Fourier transform of the box filter is $\hat{h}_{\text{box}}(\omega_x, \omega_y) = \operatorname{sinc}(\omega_x / 2\pi)\operatorname{sinc}(\omega_y / 2\pi)$. Because $\operatorname{sinc}$ has non-zero sidelobes above the Nyquist frequency $f_N = 0.5\text{ cycles/px}$ and attenuates high frequencies below $f_N$ (falling to $2/\pi \approx 0.637$ at Nyquist), three concrete artifacts arise on thin stems of width $w$:

1. **Sub-pixel contrast attenuation:** A vertical stem of width $w < 1.0\text{ px}$ can achieve at most peak coverage $\alpha_{\max} = w$ when centered on a pixel, and as low as $\alpha_{\min} = w/2$ when straddling a pixel boundary.
2. **Fractional-phase contrast shimmer ("beating"):** As a stem of width $w \in (0, 2)$ translates across fractional subpixel phases $\phi \in [0, 1)$, its peak pixel coverage oscillates between $\min(1, w)$ and $\min(1, \frac{w}{2})$ (for $w \le 1$) or between $1.0$ and $w/2$ (for $1 < w < 2$). For $w = 1.0\text{ px}$ in linear light (`A2_stock_linear`), our synthetic 16-phase benchmark measures a peak-contrast coefficient of variation (`PhCV`) of **40.78%** and mean peak contrast of only **0.478** — meaning a `1.00 px` black stem looks visibly mid-gray and shimmers between crisp black and faint gray from letter to letter.
3. **Why box-filtered analytic AA still dominates higher-order filters for UI text:** Lanczos/Mitchell-Netravali filters contain negative lobes that produce visible ringing halos around high-contrast black-on-white strokes (Betrisey et al., *SIGGRAPH 2000*; Platt, *Optimal Filtering for Patterned Displays*, 2000). Oversampled/analytic box coverage guarantees monotonicity ($\alpha \in [0, 1]$, zero ringing), leaving contrast loss as the sole residual sampling defect to compensate.

### 2.2 Fractional Positioning & Subpixel Quantization
- **Horizontal fractional positioning** eliminates uneven word/letter rhythm ("kerning jitter") caused by integer-rounding advances. However, without fractional-phase glyph caching (typically 3–4 horizontal subpixel buckets at `10–16 ppem`, 2 buckets at `18–32 ppem`, as empirically measured on macOS 15.8.3 CoreGraphics in Clearstem PR #10), snapping the glyph origin to integer pixels re-introduces $\pm 0.5\text{ px}$ spacing jitter.
- **Horizontal vs Vertical asymmetry:** Reading flows horizontally along baselines; horizontal spacing errors immediately disturb word shapes and kerning pairs, whereas horizontal bars (baselines, x-heights, cap-heights) are aligned across an entire line of text. A slight fractional Y-shift makes an entire line's baseline or x-height blur uniformly across two scanlines.

---

## 3. Hinting vs Hintless vs Continuous Grid-Fitting

| Strategy | Horizontal Advance Error | Horizontal Stroke Sharpness (`10–16 ppem`) | Character Shape Fidelity | Continuous Across Sizes? |
|---|---:|---:|---|---|
| **Full Hinting (`hintfull`)** | Large ($\pm 0.5\text{ px}$/glyph, breaks line-break invariance) | High | Distorts proportions & rhythm | No (discrete ppem snaps) |
| **Unhinted (`hintnone`)** | **0.000000 px** | Lower (`0.533` sRGB / `0.421` linear in dev corpus) | Exact vector outline | Yes |
| **Y-Only Autofitting (`hintslight`)** | **0.000000 px** (uses `linearHoriAdvance`) | Higher (`+6.3%` in low-DPI study, `+10–12%` vs linear) | Preserves horizontal width & rhythm; snaps Y stems | Step-like drop if toggled abruptly |
| **Continuous Y-Alignment (`H2`, $\lambda_y(\text{ppem})$)** | **0.000000 px** | **`0.563` dev / `0.553` held-out (`+12.4%` over `A6` at 10–16 ppem)** | Exact above 22 ppem; smoothly Y-aligned at 10–16 ppem | **Yes ($C^1$ smoothstep)** |

**Key empirical insight from Clearstem's prior low-DPI study (PR #8) and this study:**
- Abandoning vertical grid-fitting completely (`hintnone`) is *not* universally optimal at `10–16 ppem` (common on 100–150 PPI displays). Most of the horizontal edge sharpness gain observed on `hintslight` comes from Y-axis stem alignment itself, while horizontal advances remain bit-exact (`0.000000 px` error) because `FT_LOAD_TARGET_LIGHT` leaves X coordinates unhinted.
- **Continuous Y-alignment (`H2`)** replaces the binary "hint vs no-hint" cliff with a smooth interpolation $\mathbf{y}' = (1 - \lambda_y)\mathbf{y}_{\text{unhinted}} + \lambda_y \mathbf{y}_{\text{Y-hinted}}$ where $\lambda_y(\text{ppem}) = \operatorname{smoothstep}(22, 13, \text{ppem})$ and $\mathbf{x}' = \mathbf{x}_{\text{unhinted}}$. Above `22 ppem` (Retina UI & display sizes), $\lambda_y = 0$ identically; at `10–13 ppem`, horizontal strokes cleanly align to scanlines without touching horizontal layout or introducing any size transition jump.

---

## 4. Optical Compensation and Local Geometry

### 4.1 Why Gamma-Correct Rendering Looks Thin Without Compensation
In CIE 1976 $L^*$ perceptual lightness space, $L^*(Y) \propto Y^{1/3}$ (approximately $sRGB^{0.80}$). When a black stem of coverage $\alpha = 0.5$ is composited onto a white background ($Y = 1.0$) in **linear light** ($Y_{\text{out}} = 0.5$), its perceived lightness is $L^*(0.5) \approx 76.1$ out of 100 — only **23.9%** dark rather than 50% dark! Conversely, a white stem of coverage $\alpha = 0.5$ on a black background yields $Y_{\text{out}} = 0.5 \Rightarrow L^* = 76.1$ — **76.1%** bright!

Thus, pure linear-light blending (`A2_stock_linear`) introduces a massive, physically real perceptual polarity asymmetry on thin antialiased strokes:
- On our 1.00 px synthetic stem across 16 phases: linear light shrinks perceived black-on-white width to **`0.580 px`** (`-42.0%` thinning!) while bloating perceived white-on-black width to **`1.466 px`** (`+46.6%` blooming!) — a **`2.529×` WoB/BoW perceptual asymmetry**!
- Across our 69-face dev corpus (`10–16 ppem`), pure linear light washes out BoW perceptual ink to **`0.620×`** ground truth (`-38%`) while pushing `WoB/BoW = 2.391×`!

This explains why Adobe's 2013 CFF darkening engine (Dave Arnold, FreeType `cf2ft.c`), Microsoft's DirectWrite (`DWRITE_RENDERING_MODE_NATURAL` + ClearType gamma/enhanced contrast), Apple's CoreGraphics (`CGFontSmoothing`), and Skia's `SkMaskGamma` all reject naive linear-light compositing without compensation.

### 4.2 Local Feature Size (LFS) and the Counter-Collapse Constraint
A uniform outward normal offset $\delta$ applied blindly to every contour (as in `FT_Outline_EmboldenXY`) violates two geometric invariants:
1. **Stroke-weight hierarchy:** Adding $+0.25\text{ px}$ to a `0.70 px` Light stem increases its width by `+35.7%`, whereas adding $+0.25\text{ px}$ to a `2.40 px` Bold stem increases it by only `+10.4%`.
2. **Counter/aperture preservation:** For an interior hole (counter) or narrow inter-stroke gap of clearance $c$, offsetting both opposing boundary walls outward by $\delta_{\text{edge}}$ reduces the gap to $c' = c - 2\delta_{\text{edge}}$. Whenever $2\delta_{\text{edge}} \to c$, the medial axis collapses, contours self-intersect, and small counters (`e, a, g, 8`, Arabic loops, CJK enclosures) plug solid.

In computational geometry (Amenta & Bern, 1998), the **Local Feature Size** $\operatorname{LFS}(p)$ at contour point $p$ is the distance from $p$ to the medial axis. Split by orientation, the *interior* medial-axis distance gives half the local stroke width $w_{\text{local}}(p)/2$, and the *exterior* medial-axis distance gives half the local counter/gap clearance $c_{\text{local}}(p)/2$. A geometrically safe offset must therefore satisfy:

$$0 \le \delta_{\text{edge}}(p) \le \beta \cdot c_{\text{local}}(p), \qquad \beta < 0.25$$

guaranteeing that opposing walls never close more than $2\beta$ (e.g., $\le 32\%$ for $\beta = 0.16$) of any counter or inter-stroke channel — completely eliminating self-intersection and counter plugging without arbitrary contour-count step functions.

---

## 5. Color Science, Compositing, and Reference Implementations

### 5.1 Four Historical Engineering Paradigms
1. **Apple CoreGraphics / CoreText (empirically measured on macOS 15.8.3 in Clearstem PR #10):**
   - Keeps outlines unhinted with fractional positioning (`3` buckets at `12–16 ppem`, `2` buckets at `18–32 ppem`).
   - Measured offscreen effective stem expansion scales linearly with `ppem` up to a `0.603 px` cap (`Δw ≈ min(0.01176·ppem, 0.603)` BoW; `2.75×` stronger measured effective expansion on WoB in `CGBitmapContext`), with little variation across `wght 100–900` and no measured attenuation on dense CJK.
   - *Qualification:* Offscreen `CGBitmapContext` measurements do not establish Apple's internal decomposition between outline dilation and coverage/gamma transfer, nor whether physical panel metadata is consulted at display-compositor time.
2. **Microsoft DirectWrite / ClearType (Stamm 1998; DirectWrite docs):**
   - Separates **gamma-correct alpha blending** from **Enhanced Contrast** (per-foreground-luminance contrast boost applied in the pixel shader / compositor) while using Y-only symmetric hinting (`NATURAL_SYMMETRIC`) at small sizes.
3. **Adobe CFF / FreeType (`cf2ft.c`, `afhints.c`, FreeType stem darkening):**
   - Applies foreground-independent outline stem darkening using a 4-point piecewise linear curve over scaled stem width (`(500,325), (1000,250), (1667,200), (2333,0)`), explicitly assuming the downstream compositor performs linear-light (`γ ≈ 1.8–2.2`) blending. Cuts off abruptly to `0` at `2.333 px` scaled stem (~`25–31 ppem` for Regular).
4. **Skia / Chromium / WebRender (`SkMaskGamma`, `SkScalerContext_Fontations`):**
   - Uses a single foreground-independent A8 glyph mask (`1×` cache) paired with a compositor-side `SkMaskGamma(gamma, contrast)` LUT keyed by quantized foreground luminance (typically 8–16 LUT buckets *in the shader/blitter, not in the glyph raster cache*).

### 5.2 Key Architectural Synthesis
The fundamental lesson of Phase 1 is **separation of concerns**:
- **Rasterizer stage (geometry, foreground-independent, `1×` glyph cache):** Fixes *geometric sampling* defects — sub-pixel contrast attenuation, fractional-phase shimmer, and (optionally at `10–20 ppem`) vertical baseline/x-height alignment — driven purely by scaled local outline geometry $(w_x, w_y, c_{\text{eff}}, f_{\text{grid}})$, never by display hardware or foreground color.
- **Compositor stage (coverage/color, foreground-aware, `0` extra glyph cache):** Fixes *perceptual luminance & polarity asymmetry* (`BoW` vs `WoB` CIE $L^*$ mismatch) using foreground-luminance-coupled perceptual blending & contrast shaping directly on the single cached coverage mask.

---

## References
1. Adobe Systems Inc., *The Compact Font Format Specification (Technical Note #5176)* & Dave Arnold, *CFF Stem Darkening in FreeType 2* (`src/psaux/psft.c`, `src/cff/cffobjs.c`).
2. FreeType Documentation, *Glyph Conventions & Stem Darkening* (`https://freetype.org/freetype2/docs/hinting/text-rendering-general.html`).
3. Microsoft DirectWrite Documentation, *Text Rendering & Gamma/Enhanced Contrast* (`IDWriteRenderingParams`, `DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC`).
4. Betrisey, C., Blinn, J. F., Dresevic, B., Hill, B., Hitchcock, G., Keely, B., Mitchell, D. P., Platt, J. C., & Whitted, T., *Displaced Filtering for Patterned Displays*, SID Symposium Digest / Microsoft Research (2000).
5. Stamm, B., *The Raster Tragedy at Low-Resolution Revisited: Opportunities and Challenges beyond "Delta-Hinting"* (1998–2011).
6. Skia Graphics Library, `src/core/SkMaskGamma.h` & `src/ports/SkFontHost_FreeType.cpp` / `SkTypeface_Fontations.cpp`.
7. Amenta, N., & Bern, M., *Surface Reconstruction by Voronoi Filtering*, Discrete & Computational Geometry 22(4), 481–504 (1999) (Local Feature Size formulation).
8. CIE 15:2004 & IEC 61966-2-1:1999 (*sRGB Transfer Function* and *CIE 1976 $L^*a^*b^*$ Lightness*).
9. Clearstem prior empirical studies: PR #8 (`research/low-dpi-preset`), PR #10 (`research/macos-ci-validation`), PR #13 (`experiment/adaptive-macos-smoothing`), and `research/pixel-aligned-fonts` (Erik's `Unbroken Font`, OFL-1.1).
