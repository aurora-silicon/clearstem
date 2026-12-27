# Phase 3: Reference Renderer & Principled Candidate Algorithms

> **Deliverables 3 & 4:** Design of the standalone 3-stage reference renderer ([`harness/ref_renderer.c`](harness/ref_renderer.c)) and full mathematical derivation of our candidate algorithms — an expensive constrained Local-Feature-Size (LFS) reference optimization (`G3`), its fast $O(N)$ analytical approximation (`G4` — **PGOC**), smooth continuous Y-alignment (`H2`), foreground-aware `1×`-cache compositing (`C2`), and explicit user-strength parameterization (`Off / Light / Standard / Strong`).

---

## 1. Standalone 3-Stage Reference Renderer (`harness/ref_renderer.c`)

To ensure zero contamination from host-patched FreeType libraries and clean separation of mechanisms, the reference renderer loads pure font-unit outlines via `FT_LOAD_NO_SCALE` (scaled directly by `ppem * 64 / units_per_EM`) and passes them through three strictly decoupled interfaces:

```text
Pure Outline (FT_LOAD_NO_SCALE × ppem/upem)
   │
   ▼  Stage 1: Grid-Fitting Policy (H0 None | H1 Slight | H2 Continuous-Y)
   │           Invariants: horizontal advance error = 0.000000 px, pixel-aligned auto-bypass
   ▼  Stage 2: Geometry Compensation (G0 Identity | G1 Legacy CT | G2 PR#13 | G3 Ref LFS-Opt | G4 PGOC)
   │           Invariants: foreground-independent (1x cache for G0/G1/G3/G4), exact CBox (0% clip)
   ▼  Stage 3: Analytic Rasterizer (ftgrays) + Compositor (C0 sRGB | C1 Linear | C2 Fg-Aware | C3 Cov-Only | C4 OLED)
               Invariants: foreground-luminance polarity handling in compositor (0 extra glyph atlas bytes)
```

Every stage allocates zero steady-state heap memory inside the inner glyph loop (reusing a single `GeomScratch` workspace struct).

---

## 2. Mathematical Formulation of Candidate Algorithms

### 2.1 Shared First-Principles Optical Compensation Law $\delta_{\text{opt}}(w, s)$

Consider a stroke of scaled local width $w$ (in physical raster pixels) sampled by a unit-pixel box filter. Contrast loss and fractional-phase peak-contrast shimmer scale inversely with $(w / w_0)^2$ around the Nyquist transition scale $w_0 \approx 1.80\text{ px}$ (above $w \ge 2.0\text{ px}$, a stroke always covers at least one full pixel column at every fractional phase $\phi \in [0, 1)$, so peak contrast reaches `1.000` with `0.00%` shimmer!).

At the opposite extreme ($w \ll 1\text{ px}$, e.g. `wght=200` Thin or high-contrast serif hairlines), adding a large constant offset distorts relative stroke weights. Combining both physical bounds yields a **$C^\infty$-smooth, zero-breakpoint** per-edge offset law parameterized by a single user strength $s \in \{0.0, 0.5, 1.0, 1.5\}$:

$$\delta_{\text{raw}}(w, s) = s \cdot \frac{\delta_{\max}}{1 + (w / w_0)^2} \cdot \left(1 - e^{-(w / w_{\min})^2}\right)$$

$$\delta_{\text{opt}}(w, s) = \delta_{\text{rel}} \cdot \tanh\!\left(\frac{\delta_{\text{raw}}(w, s)}{\delta_{\text{rel}}}\right), \qquad \delta_{\text{rel}} = s \cdot \rho \cdot w$$

with physically anchored constants:
- $\delta_{\max} = 0.16\text{ px}$ per edge (`0.32 px` asymptotic total expansion ceiling),
- $w_0 = 1.80\text{ px}$ (Nyquist transition width — remains gently active through `20–28 ppem` Retina Regular text where $w \approx 1.5\text{–}2.1\text{ px}$, then smoothly approaches zero at display sizes with **zero cliffs**),
- $w_{\min} = 0.55\text{ px}$ and $\rho = 0.14$ (proportional thin-stem guard ensuring a `wght=200` Thin stem is never fattened by more than `~28%` total relative to itself, preserving the `Thin → Regular → Bold` weight hierarchy).

### 2.2 Candidate A — Reference Constrained Optimization (`G3`: Per-Vertex LFS Ray-Cast)

`G3` serves as our **gold-standard geometric reference** (prioritizing fidelity over speed) to measure how much accuracy is lost by a fast analytical approximation:

1. Flatten all quadratic/cubic Bézier segments to `0.04 px` flatness into oriented contours.
2. At every vertex $p_i$ with unit outward normal $\mathbf{n}_i$:
   - Cast an **interior ray** along $-\mathbf{n}_i$ against opposing-normal segments ($\mathbf{n}_{\text{seg}} \cdot \mathbf{n}_i < -0.35$) to measure exact local stroke thickness $w_{\text{local}}(p_i)$.
   - Cast an **exterior ray** along $+\mathbf{n}_i$ against opposing-normal segments to measure exact local counter/aperture clearance $c_{\text{local}}(p_i)$.
3. Solve the per-vertex constrained displacement:
   $$\delta_i = g_{\text{pixel}} \cdot (\beta c_{\text{local}}(p_i)) \cdot \tanh\!\left(\frac{\delta_{\text{opt}}(w_{\text{local}}(p_i), s)}{\beta c_{\text{local}}(p_i)}\right), \qquad \beta = 0.16$$
   with an additional hairline contrast cap $\delta_i \le 0.14\,w_{\text{local}}$ wherever $w_{\text{local}} < 0.75\,w_x$.
4. Apply 3 passes of arc-neighbor Laplacian smoothing ($\delta_i \leftarrow 0.25\delta_{i-1} + 0.50\delta_i + 0.25\delta_{i+1}$) for $C^1$ contour smoothness, then displace $p_i' = p_i + \delta_i \mathbf{n}_i$.

**Trade-off:** Exact per-vertex adaptivity (e.g. thick stems and thin hairlines inside the same glyph receive distinct local offsets, and only the interior walls facing a tight counter throttle down), at a cost of **`95.11 µs/glyph`** ($O(N^2)$ ray-casts) — too slow for a default real-time rasterizer, ideal as an optimization oracle.

### 2.3 Candidate B — Fast Analytical Approximation (`G4`: **PGOC** — Principled Geometry-Aware Optical Compensation)

`G4` approximates `G3` in **$O(N)$ time and `0` heap allocations** (`2.56 µs/glyph` held-out — **`37×` faster than `G3`**, only **`+1.1 µs/glyph`** over unmodified identity rasterization!):

1. **Automatic Pixel-Aligned Bypass ($g_{\text{pixel}}$):** On coarse-flattened contours (`0.15 px` tolerance, exact on line segments), compute the fraction $f_{\text{grid}}$ of H/V segments ($\text{len} \ge 0.40\text{ px}$) whose coordinate lies within `1/32 px` of an integer pixel line. Gate all geometry modification by:
   $$g_{\text{pixel}} = 1 - \operatorname{smoothstep}(0.82, 0.94, f_{\text{grid}})$$
   When $f_{\text{grid}} \ge 0.94$ (e.g. `Unbroken-Regular` at `10` and `20 ppem`, or synthetic pixel-grid fonts), $g_{\text{pixel}} = 0$ identically — **doing nothing** and also signaling the compositor to bypass contrast warping for bit-exact `0.00%` pixel modification!
2. **Geometry-Derived Anisotropic Stroke Width ($w_x, w_y$):** Collect up to 64 vertical and 64 horizontal segments; match overlapping opposite-direction pairs whose interior normals face one another ($O(K^2)$ with $K \le 64 \Rightarrow O(1)$ bounded), taking the median vertical-stem width $w_x$ and median horizontal-stem width $w_y$. Fall back smoothly to the exact hydraulic width $w_{\text{hyd}} = 2|A|/P$ (computed via Shoelace signed area $A$ and perimeter $P$) on purely curved or diagonal glyphs (e.g., Arabic Nastaliq, cursive italic `o/s`). **Zero reliance on `OS/2 usWeightClass`!**
3. **High-Contrast Serif Protection:** Cap raw vertical dilation $\delta_{y,\text{raw}}$ proportionally when $w_y \ll w_x$:
   $$\delta_{y,\text{raw}} \leftarrow \min\!\left(\delta_{y,\text{raw}},\; \max(\delta_{x,\text{raw}}, \delta_{\text{opt}}(w_{\text{dom}}, s)) \cdot \operatorname{clamp}(w_y / w_x,\, 0.35,\, 1.15)\right)$$
4. **Smooth Counter & Inter-Stroke Clearance Bound ($c_{\text{eff}}$):** For every interior hole contour (opposite signed-area polarity to the dominant outer contour), compute $c_{\text{hole}} = \min(\text{bbox\_w}, \text{bbox\_h}, 4|A_{\text{hole}}|/P_{\text{hole}})$. For multi-stroke glyphs with $\ge 3$ contours (dense CJK, Devanagari), also compute the mean inter-stroke white channel $c_{\text{fill}}$ from bounding-box whitespace. Set $c_{\text{eff}} = \min(c_{\text{hole}}, c_{\text{fill}})$ and smoothly bound both axes:
   $$\Delta x = 2\,g_{\text{pixel}}\,(\beta c_{\text{eff}})\tanh\!\left(\frac{\delta_{x,\text{raw}}}{\beta c_{\text{eff}}}\right), \qquad \Delta y = 2\,g_{\text{pixel}}\,(\beta c_{\text{eff}})\tanh\!\left(\frac{\delta_{y,\text{raw}}}{\beta c_{\text{eff}}}\right), \qquad \beta = 0.16$$
5. **Center-Preserving Outline Offset:** Apply `FT_Outline_EmboldenXY(outline, Δx, Δy)` followed by `FT_Outline_Translate(outline, -Δx/2, -Δy/2)`. Advances are untouched (`0.000000 px` error) and the post-offset CBox guarantees `0.00%` bitmap clipping.

### 2.4 Candidate C — `G4 + H2` (`A7_pgoc_cont_y`: PGOC + Smooth Continuous Y-Alignment)

Pairs `G4` with **Stage 1 `H2`**, which smoothly blends vertical vertex coordinates toward the FreeType autofitter's Y-only outline (`FT_LOAD_TARGET_LIGHT`) below `22 ppem` while leaving every X coordinate and horizontal advance 100% untouched:

$$\lambda_y(\text{ppem}) = \operatorname{smoothstep}(22, 13, \text{ppem}), \qquad x_i' = x_{i,\text{unhinted}}, \qquad y_i' = (1 - \lambda_y) y_{i,\text{unhinted}} + \lambda_y y_{i,\text{Y-hinted}}$$

- Above `22 ppem` (Retina UI & display sizes): $\lambda_y = 0 \Rightarrow$ **identical to pure unhinted `G4`**.
- At `10–16 ppem` (100–150 PPI displays): smooth Y alignment raises horizontal stroke sharpness by `+12.4%` (`0.501 → 0.563` dev; `0.503 → 0.553` held-out) and reduces fractional-phase shimmer by `-16%` (`3.41% → 2.87%` dev; `2.45% → 2.02%` held-out) with **`0.000000 px`** horizontal layout distortion.
- On pixel-aligned outlines ($f_{\text{grid}} \ge 0.90$): `H2` automatically bypasses hinting as well (`0.00%` pixels altered on native grids).

### 2.5 Stage 3 Compositor — Foreground-Aware Perceptual Blending (`C2`, `1×` Glyph Cache)

To solve the BoW/WoB polarity asymmetry (`2.529×` in pure linear light) **without** PR #13's `5×` foreground-bucketed glyph atlas, Stage 3 keeps a single foreground-independent A8 mask (`1×` cache) and applies a continuous foreground-luminance-coupled blend in the compositor:

$$\gamma_{\text{eff}}(L_{\text{fg}}) = 1.55 - 0.45\,L_{\text{fg}}, \qquad c_{\text{eff}}(L_{\text{fg}}) = 0.20\,(1 - L_{\text{fg}})$$

$$\alpha' = \frac{\alpha (1 + c_{\text{eff}})}{1 + c_{\text{eff}}\,\alpha}, \qquad Y_{\text{out}} = \left(\alpha' Y_{\text{fg}}^{\gamma_{\text{eff}}} + (1 - \alpha') Y_{\text{bg}}^{\gamma_{\text{eff}}}\right)^{1/\gamma_{\text{eff}}}$$

For pixel-aligned outlines (`bypass_contrast_lut = 1`), Stage 3 falls back cleanly to exact `γ = 1.0, c = 0.0` so neither stems nor antialiased curved bowls are altered.

---

## 3. How Close Is Fast `G4` (`2.56 µs`) to Reference `G3` (`95.11 µs`)?

Direct comparison on the strictly disjoint **25-face held-out corpus (`10–32 ppem`)**:

| Metric (Held-Out 25 Faces) | `A8_g3_ref_opt` (Oracle) | `A6_pgoc_principled` (Fast $O(N)$) | Difference (`G4 − G3`) |
|---|---:|---:|---:|
| Geometry runtime (`µs/glyph`) | `95.11 µs` | **`2.56 µs`** | **`37.2×` faster** |
| Mean geometry expansion `Δx` | `0.127 px` | `0.138 px` | `+0.011 px` |
| Fractional-phase shimmer `PhCV` ↓ | `1.29%` | **`1.24%`** | `-0.05 pp` |
| BoW perceptual ink / GT (`1.0` ideal) | `0.959` | **`0.962`** | `+0.003` |
| `WoB / BoW` symmetry (`1.0` ideal) | `1.200` | **`1.198`** | `-0.002` |
| Horizontal edge sharpness `ShH` | `0.538` | `0.538` | `0.000` |
| Counter openness (mean BoW lum) | `0.974` | `0.973` | `-0.001` |
| Counter plugging rate (`%`) | `0.43%` | `0.43%` | `0.00 pp` |

**Takeaway:** `G4 (PGOC)` reproduces the per-vertex ray-cast reference `G3` within **`0.003`** on perceptual ink fidelity, **`0.001`** on counter openness, and **`0.000`** on edge sharpness — at **`37×` lower CPU cost**. Where `G3` retains a slight advantage is extreme single-glyph stroke contrast (e.g., our synthetic `3.33:1` Didone `H` fixture: `G3` achieves ratio `3.893` vs `G4` `4.246`, both far better than pure linear light's `5.718` and PR #13's `4.591`).

---

## 4. User-Facing Strength Parameterization (`Off / Light / Standard / Strong`)

All algorithmic complexity collapses to **one** user-facing preference (`s ∈ {0.0, 0.5, 1.0, 1.5}`), tested on the 25-face held-out corpus:

| Setting (`s`) | Mean `Δx` (`10–16` / `20–28` / `32` ppem) | `PhCV` (`10–16` ppem) ↓ | BoW `Ink/GT` (`10–16` / `20–28` / `32`) | `WoB/BoW` | Counter Open | Intended Role |
|---|---:|---:|---:|---:|---:|---|
| **`Off` (`0.0`)** | `0.000 / 0.000 / 0.000 px` | `3.67%` | `0.829 / 0.902 / 0.928` | `1.220` | `0.981` | Zero outline modification (compositor blending only) |
| **`Light` (`0.5`)** | `0.083 / 0.060 / 0.044 px` | `3.05%` | `0.895 / 0.929 / 0.941` | `1.208` | `0.977` | Minimal intervention for crisp/airy preference |
| **`Standard` (`1.0`, Default)** | `0.164 / 0.119 / 0.088 px` | `2.45%` | **`0.964 / 0.959 / 0.958`** | **`1.198`** | `0.973` | Near-unit (`0.96`) perceptual ink across all sizes |
| **`Strong` (`1.5`)** | `0.242 / 0.178 / 0.131 px` | `1.91%` | `1.032 / 0.989 / 0.974` | `1.189` | `0.969` | Higher visual weight (closer to classic macOS heaviness) |

Notice how **`Standard` (`s = 1.0`)** holds perceptual BoW ink mass remarkably flat across the entire size range: **`0.964` at `10–16 ppem`**, **`0.959` at `20–28 ppem`**, and **`0.958` at `32 ppem`** — confirming that the single analytical law is genuinely resolution-aware without a single display-hardware parameter.

---

## 5. When "Doing Nothing" (`Δ = 0`) Is Optimal

A principled algorithm must know when *not* to intervene. Under PGOC (`G4` and `G4+H2`), intervention automatically vanishes in four explicit regimes:
1. **Pixel-aligned outlines on native integer grids** ($f_{\text{grid}} \ge 0.94$): returns exact `Δ = 0` and bypasses contrast LUT (`0.00%` modified pixels on `Unbroken-Regular` at `10` & `20 ppem` and on the synthetic `1.00 px` fixture).
2. **Embedded bitmap strikes & monochrome targets:** untouched by design (`FT_GLYPH_FORMAT_BITMAP` / `FT_LOAD_TARGET_MONO`).
3. **Large display & heavy strokes ($w_{\text{px}} \gg w_0$):** $(1 + (w/w_0)^2)^{-1} \to 0$ smoothly (e.g., Heavy/Black display faces at `32+ ppem` receive `< 0.04 px` per edge).
4. **Explicit per-font opt-out (`opticalcompensation=none`):** overrides all heuristics deterministically when a user or font author requests exact unmodified rendering (essential for hybrid off-grid pixel fonts like `Unbroken-Bold` or `Unbroken-Regular` at non-integer sizes such as `12–16 ppem`).
