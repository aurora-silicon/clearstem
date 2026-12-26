# Upstream Response Draft: `googlefonts/fontations` #1407 & #1493

> **Target issues:** [`googlefonts/fontations#1407`](https://github.com/googlefonts/fontations/issues/1407) (Stem darkening) and [`googlefonts/fontations#1493`](https://github.com/googlefonts/fontations/issues/1493) (CFF stem darkening)  
> **Status:** Ready for human review before posting; **not yet posted to GitHub.**

---

## Summary for Maintainers

Following up on #1407 and #1493: we built and benchmarked a self-contained, `#![forbid(unsafe_code)]`, `no_std + alloc` stem-darkening prototype against `skrifa 0.50.0` (zero new dependencies) that operates on `OutlinePen` output for both `glyf` and `cff`/`cff2` outlines, along with a **94-face dataset** (**69** development faces across 13 scripts + **25** strictly disjoint held-out unseen faces).

Key engineering properties:
1. **Unified, opt-in API with zero default overhead:** Off by default (`StemDarkening::NONE`); when enabled via `DrawSettings`, accepts FreeType-compatible `darkening-parameters`, weight-adaptive scaling (`OS/2.usWeightClass` / variable `wght`), and optional counter-preserving safeguards.
2. **Zero steady-state heap allocations via reusable scratch (`DarkenScratch`):** Reusing caller-owned scratch buffers cuts uncached latency from **`2.81 µs/gl` → `2.03 µs/gl`** (**`1.38×`** speedup, eliminating **`48.4%`** of darkening overhead), remains **`2.85×`** faster than `skrifa` smooth hinting (`5.81 µs/gl`, and `4.18×` faster on TrueType), and produces **`0` diff pixels** across `18,900` glyph × size × phase renders with `0` reallocations after warm-up.
3. **Generalizes to unseen fonts (25-face held-out validation):** Tested on 25 strictly disjoint font files (`0` path and `0` SHA-256 overlap with the 69-face development corpus, spanning serif/sans/mono/condensed/display/heavy/variable TTF+CFF2, 7 non-Latin scripts, and pixel-aligned `Unbroken-Regular.ttf`).

---

## Quantitative Results

### 1. Development Corpus (`n = 69` faces, `13` scripts, `14 ppem` unless noted)

| Mode (`skrifa 0.50.0` + `zeno`) | Avg `≥10%` Cliffs (`8–32 ppem`) | Multi-Hole Counters @ `10 / 12 / 14 ppem` | Exact CBox Clips | Subpixel Contrast Variation (`14 ppem`)* | Uncached Speed (`µs/gl`) |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `hinted_smooth` *(Skia default)* | `35 / 69` | `88.5% / 94.1% / 92.6%` | `0` | `7.88%` | `5.81` |
| `hintless` | `0 / 69` | `100.0% / 100.0% / 100.0%` | `0` | `8.01%` | `1.21` |
| `safeguarded_alloc` | `0 / 69` | `99.9% / 99.8% / 100.0%` | `0` | `5.09%` | `2.81` |
| **`safeguarded_scratch`** | **`0 / 69`** | **`99.9% / 99.8% / 100.0%`** | **`0`** | **`5.09%`** | **`2.03`** |

### 2. Held-Out Unseen Validation (`n = 25` strictly disjoint faces)

| Metric | Stock `hintless` | Safeguarded Prototype (`DarkenScratch`) |
| :--- | :---: | :---: |
| Subpixel contrast variation (`14 ppem`, 24 scalable faces)* | `6.39%` | **`4.53%` (`-29.2%`)** |
| Multi-hole counter preservation (`10 / 12 / 14 ppem`) | `100.0% / 100.0% / 100.0%` | **`100.0% / 98.9% / 99.5%`** |
| Ink-density cliffs (`8–32 ppem`) / exact CBox clips | `0` / `0` | **`0` / `0`** |
| Uncached rasterization speed (`14 ppem`) | `1.26 µs/gl` | **`2.06 µs/gl`** (`1.37×` vs `2.82 µs/gl` alloc) |
| Pixel-aligned opt-out (`Unbroken-Regular.ttf` @ `10 / 20 ppem`) | baseline | **`0 / 0` diff pixels** when opted out (`333 / 751` px if darkened unguarded) |

*\*Note: Subpixel contrast variation (`E = Σ(α²)/Σ(α)` swing across quarter-pixel phases) is an objective coverage-domain signal metric, not a direct human readability measurement. All measurements are from a single Linux `x86_64` host and await independent reproduction.*

### 3. Glyph-Cache & Subpixel-Phase Correctness (`9/9` unit tests)
- Verified full cache-key discrimination across `(font_id, glyph_id, size_bits, var_coords_hash, phase_x, phase_y, optical_comp_enabled, safeguard_enabled, darkening_params)`, `4 × 4` 2D subpixel phase grids, canonical `-0.0 == +0.0`, per-font opt-out, and zero stale state across reused `DarkenScratch` invocations.

---

## Prototype Architecture & Patch Scope

- **Patch:** [`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch) (`961` lines against `skrifa 0.50.0`, compiles clean under both `no_std --features libm` and `std`).
- **Mechanism:** Post-outline geometric edge-normal dilation (matching FreeType's `FT_Outline_EmboldenXY` semantics rather than CFF-only stem-hint manipulation), with:
  - Orientation normalization (`winding` check so clockwise TrueType and counter-clockwise CFF/CFF2 outlines both expand outward).
  - Weight-adaptive taper (`OS/2.usWeightClass` + variable `wght` coordinate) and dense multi-contour attenuation (`n_contours > 6`).
  - Optional negative-space counter safeguard (clamping local dilation where opposing contour edges approach interior counter collapse, lifting 10 ppem counter preservation from `97.8% → 99.9%` on dev and `100.0%` on held-out).
  - Caller-supplied `&mut DarkenScratch` so Skia / Vello / Parley can store scratch buffers per worker thread or `SkScalerContext` with zero per-glyph allocation.
- **Explicit non-goals for `skrifa`:** Compositing gamma (`SkMaskGamma`) and Fontconfig policy belong in Skia / desktop toolkits, not in `skrifa`. *(Note: during this work we also documented an A8 `SkMaskGamma` inconsistency in Skia where `SkTypeface_Fontations::onFilterRec()` lacks the `SK_GAMMA_APPLY_TO_A8` guard present in `SkTypeface_FreeType`, causing Linux direct-mask A8 glyphs and GPU SDF A8 glyphs to diverge — tracked separately for Skia.)*

---

## Questions for Fontations Maintainers

1. **CFF-native (#1493) vs. format-agnostic `OutlinePen` stage (#1407):** Would you prefer (a) completing the existing `cff::hint` `darken_y` path first for strict FreeType CFF parity and layering a format-agnostic `glyf` + `cff` outline-dilation option separately, or (b) a single unified `OutlinePen` wrapper with an optional `DarkenScratch` buffer?
2. **`DrawSettings` API shape:** Should stem darkening live as a builder method on `DrawSettings` (taking a `StemDarkening` config + optional `&mut DarkenScratch`), or as a composable `OutlinePen` adapter in `skrifa::outline` so callers (`SkScalerContext_Fontations`, `vello`, `parley`) can apply it without enlarging `DrawSettings`?
3. **Pixel-aligned / bitmap-style fonts:** Since OpenType has no standard table flag to opt out of optical stem darkening, is keeping darkening strictly opt-in at the caller (`DrawSettings`) sufficient for `skrifa`, leaving per-font opt-out policy to Fontconfig / Skia / browser layers?
4. **Tricky fonts:** Should `skrifa` automatically suppress darkening when `OutlineGlyphCollection::require_interpreter()` is true (matching how Skia forces `HintingMode::Strong`), or leave that decision to the caller?

Full RFC, benchmark harness, CSV datasets, and patch are available in [`research/fontations/`](README.md) (and [`RFC-skrifa-skia-optical-stem-compensation.md`](RFC-skrifa-skia-optical-stem-compensation.md)). Happy to split or reshape the prototype around whichever API direction best fits `skrifa`.
