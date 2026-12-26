# `clearstem` (Rust crate for Parley, Skrifa, Swash, Vello & `wgpu`)

Pure-Rust (`#![forbid(unsafe_code)]`) implementation of **Clearstem** for the [Linebender](https://linebender.org) text ecosystem.

**Parley** performs layout and shaping (analogous to Pango + HarfBuzz + Fontconfig), producing positioned `GlyphRun`s without rasterizing or blending pixels. This crate plugs in cleanly right downstream of Parley:

- **Stem darkening (`darken`, `skrifa_ext`, `parley_ext`)**:
  - Same piecewise-linear Adobe/FreeType curve (`500,325, 1000,250, 1667,200, 2333,0`), variable-font `wght` / `OS/2 usWeightClass` estimation, and complex multi-contour attenuation.
  - `skrifa_ext::EmboldenPen`: drop-in `skrifa::outline::OutlinePen` wrapper that expands contours outward for Vello, Kurbo, or `tiny-skia`.
  - `parley_ext::darkening_for_glyph_run`: computes adaptive `(sx, sy)` and `swash_strength()` directly from a `parley::GlyphRun`.
- **Coverage compositing (`mode`, `wgsl`)**:
  - Four canonical Clearstem modes (`Stock`, `Accurate`, `CoreText`, `Oled`), strictly opt-in (`Mode::Stock` by default).
  - `CoverageLut`: 16-bucket, zero-`pow()` Rec. 709 luminance LUT matching Clearstem's Cairo & GTK4 patches.
  - `blend_srgb_true_linear`: exact per-channel IEC 61966-2-1 linear-light compositing for renderers that have the real destination pixel (`vello`, `tiny-skia`, `wgpu`).
  - `wgsl::WGSL_SNIPPET`: ready-to-drop-in WGSL shader functions for `wgpu` / Vello pipelines.

## Quick Usage (Parley + Skrifa / Swash)

```rust
use clearstem::{CoverageLut, DarkeningParams, Mode, blend_srgb_with_mode};
use clearstem::parley_ext::darkening_for_glyph_run;

let mode = Mode::CoreText; // or Mode::from_env() (opt-in Stock if unset)
let lut = CoverageLut::new(mode);
let params = DarkeningParams::DEFAULT;

// Inside your Parley layout render loop:
// let dark = darkening_for_glyph_run(&params, &glyph_run, 0);
// Swash:  Render::new(&[Source::Outline]).embolden(dark.swash_strength())
// Skrifa: EmboldenPen::new(my_pen, params, run.font_size(), weight)
```

## Run Tests & Example

```bash
cargo test --all-features
cargo run --example parley_modes --all-features
```
