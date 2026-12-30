# RFC: Optional Safeguarded Stem Darkening with Reusable Scratch Buffers for `skrifa`

- **Status:** Ready for Upstream Discussion (Independent `googlefonts/fontations` Proposal)
- **Scope:** Standalone, self-contained proposal for `googlefonts/fontations` (`skrifa`). **Not bundled with FreeType, Cairo, or GTK4 changes.** Downstream compositor/gamma integration (e.g., Skia `SkMaskGamma`) is documented separately as consumer guidance.
- **Target Upstream Issues:**
  - [`googlefonts/fontations#1407`](https://github.com/googlefonts/fontations/issues/1407) — Support stem darkening
  - [`googlefonts/fontations#1493`](https://github.com/googlefonts/fontations/issues/1493) — CFF stem darkening (`darken_y` currently dead/hardcoded to `Fixed::ZERO` in `skrifa/src/outline/cff/hint.rs:103,749`)
- **Related Downstream Tracking (Separate Scope):**
  - `skia:388445690` — Hint-reliant ("tricky") font handling in `SkTypeface_fontations`
  - `skia:396360753` — `kGenA8FromLCD_Flag` / A8 mask filtering in `SkTypeface_Fontations::onFilterRec()`

---

## 1. Problem Statement

On Linux, Chromium and Electron now route both system fonts and web fonts unconditionally through **Fontations / `skrifa`** (Chromium HEAD `0334f091`, `skrifa 0.50.0`), and native Rust text stacks (`Parley`, `Vello`, `cosmic-text`, `Servo`) consume `skrifa` directly. Empirical evaluation across a SHA-256-pinned **69-face, 13-writing-system corpus** (`FreeType 2.15.0`, `HarfBuzz 15.2.0`, `skrifa 0.50.0`) establishes three facts:

1. **Hinting creates abrupt normalized weight cliffs across sizes:** Under `HintingMode::Smooth`, **`35 / 69` faces** exhibit single-ppem normalized ink jumps `≥ 10%` across `8–32 ppem` (`663` individual-glyph jumps; e.g., `IBM Plex Sans Regular 1.3.6` jumps `+20.8%` average / `+39.4%` worst glyph at `22 → 23 ppem` while collapsing `28.6%` of multi-hole counters at `12 ppem`).
2. **Unhinted outlines eliminate those cliffs and cut rasterization cost, but lack stem darkening:**
   - Pre-rasterization unhinted outlines from `skrifa` and FreeType match to **`0.00000 px`** across TrueType, variable TTF, CFF, CFF2, Arabic, and CJK ([`results/scaler_vs_rasterizer.csv`](results/scaler_vs_rasterizer.csv)), yielding `0 / 69` cliffs, `0.13%` max advance drift, and `1.21 µs/glyph` uncached speed (`4.8×` faster than `HintingMode::Smooth`).
   - Without stem darkening, linear-light compositing (`SkMaskGamma(1.8, 0.0)`) reduces perceived Black-on-White ink by **`-23.9%` to `-28.8%`** (mean `-25.8%`), and thin `~1 px` unhinted vertical stems exhibit **`8.01%` mean fractional-positioning contrast-energy swing** (`E = sum(α²)/sum(α)` across `dx ∈ {0.00, 0.25, 0.50, 0.75 px}` at `14 ppem`).
3. **`skrifa 0.50.0` currently implements zero active stem darkening** across `glyf`, `CFF`, `CFF2`, and `autohint` (issues **#1407** and **#1493**).

---

## 2. Proposed `skrifa` Architecture (Safeguarded, Reusable-Scratch, `no_std + alloc`, Safe Rust)

Rather than duplicating font-table inspection in every downstream consumer (Skia, Vello, Parley, cosmic-text) or reviving FreeType/Cairo hooks, we propose exposing **optional, opt-in safeguarded stem darkening directly in `skrifa::outline::DrawSettings`** paired with a reusable **`DarkenScratch`** buffer.

### 2.1 Public API Surface (`no_std + alloc`, `#![forbid(unsafe_code)]`, Zero New Dependencies)

Implemented in [`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch) (`src/outline/darken.rs` + `src/outline/mod.rs`, verified with both `cargo check` and `cargo check --no-default-features --features libm`):

```rust
/// Configuration for optional size-, weight-, and contour-adaptive stem darkening
/// on unhinted outline draws.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct StemDarkening {
    /// Adobe / FreeType 4-point piecewise-linear curve `[x1, y1, x2, y2, x3, y3, x4, y4]`
    /// (scaled stem width in 1/1000 px -> darkening amount in 1/1000 px, `0..=500`).
    pub params: [i32; 8],
    /// Smooth heavy-weight (`weight > 600`) + inner-counter negative-space safeguard.
    /// Enabled by default (`true`) in `StemDarkening::DEFAULT` and `StemDarkening::new`.
    pub counter_safeguard: bool,
}

/// Reusable flat structure-of-arrays scratch buffer (`tags`, `points`, `contours`, `shifted`).
/// Reusing one `DarkenScratch` across glyphs performs zero per-glyph heap allocations after warm-up.
#[derive(Clone, Debug, Default)]
pub struct DarkenScratch { /* ... */ }

impl DarkenScratch {
    pub fn new() -> Self { ... }
    pub fn with_capacity(cmds: usize, points: usize, contours: usize) -> Self { ... }
    pub fn clear(&mut self) { ... }
}

impl<'a> DrawSettings<'a> {
    /// Disabled (`None`) by default with zero runtime overhead.
    pub fn with_stem_darkening(self, stem_darkening: Option<StemDarkening>) -> Self { ... }
    /// Optional reusable scratch buffer to eliminate per-glyph heap allocations.
    pub fn with_darken_scratch(self, scratch: Option<&'a mut DarkenScratch>) -> Self { ... }
}
```

### 2.2 Safeguarded Design as the Primary Implementation

Unconstrained outline emboldening can collapse small inner counters on heavy (`Bold`/`Black`) faces at `10–12 ppem`. Because every contour's signed area is already needed once to determine winding orientation (`TrueType` CW outer vs `CFF`/`CFF2` CCW outer), inner counter contours (`area_i * total_area < 0`) are detected in the same linear pass with zero extra allocations:

1. **Heavy-weight smooth attenuation:** For effective weight `> 600`, smoothly tapers darkening (`w_scale = 1.0 - 0.65 * clamp((weight - 600) / 300, 0, 1)`).
2. **Inner-counter negative-space clamp:** Measures minimum inner counter span `(min_cw, min_ch)` and smoothly caps `(sx, sy)` via `ramp = clamp((min(min_cw, min_ch) - 1.0) / 2.0, 0, 1)` and `max_sx = 0.15 * min_cw * ramp`, `max_sy = 0.15 * min_ch * ramp`. Because counter spans scale linearly with `ppem` in unhinted outlines, clamping stays continuous across sizes.
3. **Zero per-glyph heap allocations (`DarkenScratch`):** Stores all contours in four flat reusable `Vec`s (`tags: Vec<CmdTag>`, `points: Vec<(f32, f32)>`, `contours: Vec<ContourSpan>`, `shifted: Vec<(f32, f32)>`). Calling `DarkeningPen::new(...)` unconditionally invokes `scratch.clear()` on entry (preserving capacities, zeroing lengths), guaranteeing zero stale state across empty glyphs, degenerate contours, variable axes, and safeguarded/unsafeguarded toggles.

### 2.3 Non-Negotiable Safety, Correctness & Cache Invariants

1. **Opt-in, zero-overhead default (`None`):** Existing callers see identical outlines, metrics, and runtime cost.
2. **Tricky fonts untouched:** Checks `read_fonts::tables::glyf::is_hint_reliant(font)` and never disables or alters bytecode hinting on hint-reliant fonts.
3. **Color & bitmap glyphs untouched:** Checks `ColorGlyphCollection::get(gid)` (`COLR` v0/v1, verified on `NotoZnamennyMusicalNotation-Regular.ttf` even when fallback `glyf` outlines exist) and `CBDT`/`sbix` strikes (`NotoColorEmoji.ttf`).
4. **Accurate `avar`-aware variable-font weight:** Resolves effective weight via `fvar` `wght` with piecewise-linear `avar` inversion (`invert_avar_coord`), falling back to `OS/2 usWeightClass`.
5. **Preserved linear advances & exact ink bounds:** `AdjustedMetrics::advance_width` is never modified (zero text reflow), while `AdjustedMetrics::lsb` reflects the darkened left edge (`0` exact bearing/dimension CBox clips across all `69` corpus faces and all `25` held-out faces).
6. **Downstream glyph-cache keying contract:** Any renderer caching darkened glyphs MUST key by `(font_id, glyph_id, size_bits, var_coords_hash, phase_x, phase_y, optical_comp_enabled, safeguard_enabled, darkening_params)` so toggling optical compensation, changing subpixel phase (`0.00, 0.25, 0.50, 0.75`), or honoring per-font pixel-aligned opt-out never serves stale bitmaps.
7. **Memory & sandbox safety:** Pure `#![forbid(unsafe_code)]`, `no_std + alloc` compatible (`--no-default-features --features libm` verified), zero external dependencies, zero `LD_PRELOAD`/`mprotect` hacks.

---

## 3. Empirical Validation

### 3.1 69-Face, 13-Script Corpus Quality Metrics (`8–32 ppem`)

Evaluated on the SHA-256-pinned 69-face corpus with shared HarfBuzz glyph IDs ([`results/combined_comparison.csv`](results/combined_comparison.csv), [`results/skrifa_safeguard_summary.csv`](results/skrifa_safeguard_summary.csv)):

| Metric (`n = 69`, `8–32 ppem`) | `skrifa_hinted_smooth` (Skia def.) | `skrifa_hintless` | `skrifa_clearstem` (unsafeguarded) | **`skrifa_clearstem_safe` (primary)** |
| :--- | :---: | :---: | :---: | :---: |
| Faces w/ `≥ 10%` avg ink cliff | `35 / 69` | `0 / 69` | `0 / 69` | **`0 / 69`** |
| Individual-glyph `≥ 10%` cliffs | `663` | `0` | `0` | `2` *(8–9 ppem Light/Thin)* |
| Multi-hole counters @ `10 / 12 / 14 ppem` | `88.5 / 94.1 / 92.6%` | `100 / 100 / 100%` | `97.8 / 98.8 / 99.6%` | **`99.9 / 99.8 / 100.0%`** |
| Max linear advance drift (`10–24 ppem`) | `8.45%` | `0.13%` | `0.13%` | **`0.13%`** |
| Exact bearing/dimension CBox clips | `0` | `0` | `0` | **`0`** |
| Subpixel contrast-energy swing (`14 ppem`) | `7.88%` | `8.01%` | `4.94%` (`-37.3%`) | **`5.09%` (`-35.4%`)** |

### 3.2 Reusable Scratch Buffer Speedup & Bit-Exact Verification (`n = 69`, `14 ppem`, `200` iters)

Head-to-head uncached rasterization benchmark ([`results/skrifa_scratch_bench.csv`](results/skrifa_scratch_bench.csv)):

| Mode (`n = 69`, uncached @ `14 ppem`) | All Faces Mean (`µs/gl`) | All Faces Median (`µs/gl`) | TrueType (`n = 51`) | CFF / CFF2 (`n = 18`) | Darkening Overhead vs Hintless |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `skrifa_hinted_smooth` | `5.806` | `4.363` | `7.060` | `2.251` | — |
| `skrifa_hintless` | `1.210` | `1.045` | `0.921` | `2.029` | `0.000 µs` |
| `skrifa_clearstem_safeguarded_alloc` | `2.808` | `2.513` | `2.362` | `4.072` | `+1.598 µs` |
| **`skrifa_clearstem_safeguarded_scratch`** | **`2.034`** | **`1.823`** | **`1.689`** | **`3.012`** | **`+0.824 µs` (`-48.4%`)** |

- **Speedup:** Reusable `ClearstemScratch` / `DarkenScratch` cuts total uncached latency by **`1.38×`** vs per-glyph allocation (`1.40×` on TrueType, `1.35×` on CFF/CFF2), eliminating **`48.4%`** of darkening overhead and running **`2.85×` faster than `skrifa_hinted_smooth`** overall (**`4.18×` faster on TrueType**).
- **Bit-exact equivalence:** **`18,900` glyph × size × subpixel-phase renders** (`69` faces × sample + counter glyphs × `{8, 10, 12, 14, 24}` ppem × `{0.00, 0.25, 0.50, 0.75}` phase) verified **`0` diff pixels** and exact `f32` outline command identity between allocating and scratch-reusing paths.
- **Zero reallocations:** **`0`** scratch buffer reallocations across the entire steady-state 69-face timing sweep.

### 3.3 Held-Out Unseen Font Validation (`n = 25`, 100% Disjoint)

To rule out overfitting to the 69-face corpus, we evaluated **25 genuinely unseen font files** (`0` path overlap and `0` SHA-256 overlap with [`../font-corpus/results/manifest.tsv`](../font-corpus/results/manifest.tsv)) spanning serif, sans, monospace, condensed, display/heavy, variable (TTF + CFF2 italic), 7 non-Latin scripts (Cyrillic, Greek, Hebrew, Arabic/Nastaliq, Devanagari, Thai, CJK Serif Bold), and pixel-aligned (`Unbroken-Regular.ttf`) ([`results/heldout_validation.csv`](results/heldout_validation.csv)):

| Held-Out Validation Metric (`24` unseen scalable faces + `1` pixel-aligned) | Measured Result |
| :--- | :--- |
| **Subpixel contrast-energy swing (`14 ppem`)** | `6.39%` (hintless) → **`4.53%`** (safeguarded), **`-1.87 pp` (`-29.2%` relative)** |
| **Counter preservation @ `10 / 12 / 14 ppem`** | **`100.0% / 98.9% / 99.5%`** (`100%` across all unseen Display/Black/CJK-Bold faces) |
| **Size-ramp `≥ 10%` cliffs (avg / indiv) & CBox clips** | **`0 / 0 / 0`** across `8–32 ppem` |
| **Uncached speed @ `14 ppem` (hintless / alloc / scratch)** | `1.26` / `2.82` / **`2.06 µs/gl`** (**`1.37×`** speedup vs alloc) |
| **Alloc vs scratch bit-exact diff pixels (`8–32 ppem`)** | **`0` diff pixels** across all 25 faces |
| **Pixel-aligned opt-out (`Unbroken-Regular.ttf` @ `10 / 20 ppem`)** | **`0 / 0` diff pixels** vs hintless when opted out *(vs `333 / 751` diff pixels if forced darkened)* |

*(Transparency note: on a few already-bold faces near integer stem widths such as `URW Bookman Demi`, `Nimbus Sans Narrow Bold`, and `Noto Serif CJK JP Bold`, small `+0.9–1.3 pp` subpixel swing increases occur as stems cross integer pixel boundaries, and 3 single-hole counter closures occurred across the 24-face matrix: `Adwaita Sans Var Italic wght=700` @ 12 ppem `90.9%`, `Noto Serif Devanagari Bold` @ 12 ppem `83.3%`, and `Noto Serif Thai Bold` @ 14 ppem `88.9%`.)*

### 3.4 Automated Glyph-Cache, Subpixel-Phase & Scratch Correctness Tests

`cargo test` in [`harness/`](harness/) executes **9 automated safe-Rust tests (`9/9` pass, `0` warnings)** verifying:
- `GlyphCacheKey` distinguishes all 9 dimensions: `(font_id, glyph_id, size_bits, var_coords_hash, phase_x, phase_y, optical_comp_enabled, safeguard_enabled, darkening_params)` including canonical `-0.0 == +0.0`, full `4 × 4` 2D subpixel phase grids (`{0.00, 0.25, 0.50, 0.75}²`), fractional sizes (`12.0, 12.25, 12.5, 14.0`), variable `wght` coordinates, and per-font pixel-aligned opt-out (`Unbroken-Regular.ttf` @ `10 / 20 ppem`).
- Repeated lookups with identical keys hit 100% and return bit-exact `GlyphBitmap` data.
- Reusing a single `ClearstemScratch` across hostile interleaved sequences (24 ppem complex CJK `'鬱'`, empty space `' '`, synthetic single-point / double-close / collinear / unclosed degenerate contours, variable axes, safeguarded vs unsafeguarded) leaves zero stale state and matches both fresh scratch and allocating `SafeEmboldenPen` bit-for-bit.
- Steady-state loop of `660` darkened glyph draws across 66 glyphs × 10 sizes confirms **zero backing pointer moves and zero capacity growth** after warm-up.
- Independent smoke test against the patched `skrifa 0.50.0` crate confirms `no_std + libm` compilation, TTF/CFF2 variable darkening, COLR bypass, empty glyph handling, and bit-exact `DarkenScratch` parity.

---

## 4. Downstream Consumer Guidance (Separate From This `skrifa` RFC)

This RFC intentionally stops at `skrifa::outline` so `googlefonts/fontations` can evaluate issues **#1407** and **#1493** on their own merits without coupling to Skia, FreeType, Cairo, or GTK4:
- **Linear-light compositing pairing (e.g., Skia `SkMaskGamma`):** Without linear-light compositing, outline darkening on naive sRGB increases ink by `+18%–21%`. Under linear-light compositing (`SkMaskGamma(1.8, 0.25)`), `skrifa` safeguarded darkening restores Black-on-White optical weight to within **`±1.1%`** across Latin Sans, CFF Serif, and Arabic (`-3.8%` on dense CJK by design; [`results/scaler_vs_rasterizer.csv`](results/scaler_vs_rasterizer.csv)).
- **Pixel-aligned / bitmap-style outline opt-out:** Downstream consumers (or fontconfig/typeface policy) should disable `with_stem_darkening` on deliberately pixel-aligned outline fonts (such as `Unbroken-Regular.ttf` at `10 / 20 ppem`), preserving `0` diff pixels.

---

## 5. Readiness Matrix: Ready for Upstream Discussion vs. Pending Follow-Up

| Area | Status | Evidence / Remaining Work |
| :--- | :--- | :--- |
| **`skrifa` safeguarded + reusable-scratch API & patch (#1407 / #1493)** | **Ready for upstream discussion** | Clean `no_std + alloc`, `#![forbid(unsafe_code)]`, zero-dep patch against `skrifa 0.50.0` ([`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch)); verified `std` + `no_std+libm` builds & smoke tests. |
| **Performance & zero-allocation proof** | **Ready for upstream discussion** | `1.38×` faster (`2.81 → 2.03 µs/gl`), `48.4%` darkening overhead removed, `0` reallocs, `18,900` renders w/ `0` diff pixels ([`results/skrifa_scratch_bench.csv`](results/skrifa_scratch_bench.csv)). |
| **Held-out generalization & cache-key safety** | **Ready for upstream discussion** | `25` disjoint unseen faces validated ([`results/heldout_validation.csv`](results/heldout_validation.csv)); `9/9` automated cache & scratch tests pass. |
| **Real macOS CoreText side-by-side comparison** | **Awaiting macOS capture** | Requires real macOS CoreText raster captures on identical SHA-256-pinned binaries (`../macos-parity/`) to calibrate exact optical dilation vs compositing gamma parity. |
| **Independent reproduction & human visual evaluation** | **Awaiting external reproduction** | All current measurements were run on a single Linux `x86_64` host (`skrifa 0.50.0`, `zeno 0.2.11`, `FreeType 2.15.0`); contrast-energy swing is an objective proxy, not a substitute for blinded human visual/readability testing or multi-architecture (`aarch64`) profiling. |
| **Skia `SkMaskGamma` Linux A8 alignment** | **Separate downstream discussion** | `SkTypeface_Fontations::onFilterRec()` Linux A8 direct-mask vs GPU SDF divergence should be discussed separately with Skia maintainers once `skrifa` #1407/#1493 direction is settled. |
