# RFC: Optional Adaptive Optical Stem Compensation for Unhinted Outlines in Skrifa & Skia

- **Status:** Draft / Experimental Prototype
- **Target Projects:** `googlefonts/fontations` (`skrifa`), `google/skia` (`SkTypeface_fontations`)
- **Related Upstream Issues:**
  - `googlefonts/fontations#1407` — Support stem darkening
  - `googlefonts/fontations#1493` — CFF stem darkening (`darken_y` hardcoded to `Fixed::ZERO` in `skrifa/src/outline/cff/hint.rs`)
  - `skia:388445690` — Hint-reliant ("tricky") font handling in `SkTypeface_fontations`
  - `skia:396360753` — `kGenA8FromLCD_Flag` / A8 mask filtering in `SkTypeface_Fontations::onFilterRec()`

---

## 1. Problem Statement

On Linux, Chromium and Electron have completed the migration from FreeType to **Fontations / Skrifa** for both system and web fonts (Chromium HEAD `0334f091`, `skrifa 0.50.0`). Empirical evaluation across a SHA-256-pinned **69-face, 13-writing-system corpus** (`FreeType 2.15.0`, `HarfBuzz 15.2.0`, `skrifa 0.50.0`) establishes three objective facts:

1. **Hinting introduces abrupt normalized weight discontinuities across sizes:** Under `HintingMode::Smooth` (used by `SkFontationsScalerContext` for slight/normal hinting), **`35 / 69` faces** exhibit single-ppem normalized ink jumps `≥ 10%` across `8–32 ppem` (`663` individual-glyph jumps; e.g., `IBM Plex Sans Regular 1.3.6` jumps `+20.8%` average / `+39.4%` worst glyph at `22 → 23 ppem` while dropping `28.6%` of multi-hole counters at `12 ppem`).
2. **Hintless rendering eliminates those cliffs and cuts rasterization cost, but leaves two optical gaps:**
   - Pre-rasterization hintless outlines from Skrifa and FreeType match to **`0.00000 px`** across TrueType and CFF (`scaler_vs_rasterizer.csv`), achieving `0 / 69` cliffs, `0.13%` linear advance drift, and `1.22 µs/glyph` uncached speed (`4.7×` faster than hinted Smooth).
   - However, without stem compensation: (a) linear-light compositing (`SkMaskGamma(gamma=1.8, contrast=0.0)`) reduces perceived Black-on-White ink by **`-23.9%` to `-28.8%`** (mean `-25.8%`), and (b) thin `~1 px` unhinted vertical stems exhibit **`8.01%` median fractional-positioning contrast-energy swing** (`E = sum(α²)/sum(α)` across `dx ∈ {0, 0.25, 0.50, 0.75 px}` at `14 ppem`).
3. **Skrifa currently implements zero stem darkening** across `glyf`, `CFF`, `CFF2`, and `autohint` (`cff/hint.rs` hardcodes `darken_y = Fixed::ZERO`). As a result, Skia on Linux cannot pair hintless Fontations outlines with true linear-light `SkMaskGamma` without visibly washing out dark-on-light text.

---

## 2. Proposed Architecture (Architecture C: Skrifa Outline Compensation + Skia `SkMaskGamma`)

We evaluated three candidate architectures:
- **Architecture A (Skrifa-only):** Cleanest table access (`fvar`, `avar`, `OS/2`, `COLR`, `is_hint_reliant`) and benefits every Rust/Fontations consumer (`Parley`, `Vello`, `cosmic-text`, `Servo`, `Skia`), but outline compensation alone without linear-light compositing over-darkens naive sRGB output (`+18%–21%` ink).
- **Architecture B (Skia-only):** Duplicates font-table inspection over the cxx FFI bridge, lacks clean winding-agnostic miter-clamped offsetting in `SkPath` (`SkPaint::kStrokeAndFill` bloats acute corners), and provides no benefit outside Skia.
- **Architecture C (Recommended):** Expose **optional, opt-in adaptive stem compensation in `skrifa::outline::DrawSettings`** (Architecture A) and pair it in **Skia** with linear-light `SkMaskGamma` when a platform or caller enables unhinted stem-compensated rendering.

### 2.1 Proposed Skrifa API Surface (`no_std`, `#![forbid(unsafe_code)]`, Zero New Dependencies)

```rust
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct StemDarkening {
    /// Piecewise-linear (stem_width_mpx, darken_amount_mpx) curve matching FreeType conventions.
    pub params: [(i32, i32); 4],
    /// Global scale multiplier (default 1.0).
    pub scale: f32,
    /// Optional inner-counter negative-space clamp for heavy weights (weight >= 500).
    pub counter_safeguard: bool,
}

impl<'a> DrawSettings<'a> {
    pub fn with_stem_darkening(self, darkening: Option<StemDarkening>) -> Self { ... }
}
```

### 2.2 Non-Negotiable Safety & Correctness Invariants

1. **Opt-in, zero-overhead default (`None`):** Existing callers see identical outlines, metrics, and runtime cost.
2. **Tricky fonts untouched:** Checks `is_hint_reliant(font)` (`OutlineGlyphCollection::require_interpreter()`) and never disables or alters bytecode hinting on hint-reliant fonts (e.g., MingLiU, PMingLiU, DFKai-SB).
3. **Color and bitmap glyphs untouched:** Checks `ColorGlyphCollection::get(gid)` so `COLR` glyphs with fallback `glyf` outlines (verified on `NotoZnamennyMusicalNotation-Regular.ttf`) and `CBDT`/`sbix` strikes (`NotoColorEmoji.ttf`) receive `0.0000 px` modification.
4. **Accurate `avar`-aware variable-font weight:** Resolves effective weight via `OS/2 usWeightClass` and `fvar` `wght` with piecewise-linear `avar` table inversion (`invert_avar_coord`), preventing weight drift on `avar`-equipped variable fonts (`Inter Variable`, `IBM Plex Sans Var`, `Source Serif 4 Var` CFF2).
5. **Preserved linear advances & exact ink metrics:** `AdjustedMetrics::advance_width` remains unmodified (zero text reflow), while `AdjustedMetrics::lsb` and outline CBox reflect the darkened geometry (`0` bearing/dimension CBox clips verified across `69` faces × `25` sizes).
6. **Memory safety & sandbox safety:** Pure safe Rust inside `skrifa` (`#![forbid(unsafe_code)]`, verified in both `std` and `no_std + libm`), requiring zero `LD_PRELOAD` hooks, zero `mprotect`, and zero sandbox exceptions.

---

## 3. Empirical Evidence (Prototype Patch Evaluation)

Implemented in [`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch) (`src/outline/darken.rs` + `src/outline/mod.rs`, 702 lines) and benchmarked across the 69-face, 13-script corpus:

| Metric (`69` faces, `8–32 ppem`) | `skrifa_hinted_smooth` (Skia def.) | `skrifa_hintless` | `skrifa_clearstem` | `skrifa_clearstem_safe` (Negative-Space Clamp) |
| :--- | :---: | :---: | :---: | :---: |
| Faces w/ `≥10%` avg ink cliff | `35 / 69` | `0 / 69` | **`0 / 69`** | **`0 / 69`** |
| Total individual-glyph `≥10%` cliffs | `663` | `0` | **`0`** | `2`* |
| Multi-hole counters @ `10 / 12 / 14 ppem` | `88.5 / 94.1 / 92.6%` | `100 / 100 / 100%` | `97.8 / 98.8 / 99.6%` | **`99.9 / 99.8 / 100.0%`** |
| Max linear advance drift (`10–24 ppem`) | `8.45%` | `0.13%` | **`0.13%`** | **`0.13%`** |
| Exact bearing/dimension CBox clips | `0` | `0` | **`0`** | **`0`** |
| Subpixel contrast-energy swing (`14 ppem`) | `7.88%` | `8.01%` | **`4.94%`** (`-37.3%`) | **`5.09%`** (`-35.4%`) |
| Uncached speed (`14 ppem`, all / TT only) | `5.71 / 6.93 µs` | `1.22 / 0.89 µs` | **`2.63 / 2.14 µs`** (`3.2×` faster TT) | `2.83 µs` |

*\*Both single-glyph steps in `skrifa_clearstem_safe` occurred at `8–9 ppem` on Light/Thin faces where the inner-counter ramp activated on tiny counters; gating the negative-space clamp to `weight ≥ 500` avoids them.*

Under **Architecture C** (`skrifa_clearstem` + `SkMaskGamma(1.8, 0.25)`), the `-25.8%` Black-on-White linear-light washout is compensated to within **`±1.1%`** across Latin Sans, CFF Serif, and Arabic (`-3.8%` on dense CJK to preserve interior negative space).

---

## 4. Open Questions & Validation Plan Before Upstream Submission

1. **Held-out validation corpus:** The 69-face dataset was used to evaluate and identify heavy-weight counter-closure edge cases (`Noto Sans Arabic Bold`, `Noto Sans Black`, `Noto Sans CJK JP Black`). Before finalizing curve coefficients or negative-space clamp constants, a disjoint held-out corpus (distinct foundries, display/UI/CJK/Indic/Arabic families) must be evaluated to rule out overfitting.
2. **Scratch-buffer reuse in `skrifa`:** The prototype allocates temporary `Vec` contour storage per glyph (`4.00 µs/gl` on dense CJK CFF vs. `2.0 µs` hintless); moving contour buffers into a reusable `DrawContext` / `HintingInstance`-style scratch struct will eliminate per-glyph heap allocation.
3. **Skia `SkMaskGamma` alignment on Linux:** `SkTypeface_Fontations::onFilterRec()` currently applies `SkMaskGamma(1.2, 0.2)` to Linux A8 direct masks (unlike historical `SkTypeface_FreeType`) while GPU SDF A8 text skips it. Skia maintainers should decide whether A8 gamma application on Linux should be unified and gated alongside opt-in stem darkening.
4. **Cross-platform CoreText reference:** Compare identical SHA-256-pinned binaries against macOS CoreText (`../macos-parity/`) to quantify how closely Architecture C tracks Apple's optical dilation vs. compositing gamma.
