//! Clearstem for the Rust / Linebender text stack (`parley`, `skrifa`, `swash`, `vello`, `wgpu`).
//!
//! **Parley** handles layout and shaping, producing positioned [`GlyphRun`](https://docs.rs/parley)s
//! without touching outline emboldening or pixel blending. This crate implements Clearstem's two
//! rendering layers cleanly downstream of Parley:
//!
//! 1. **Size-, weight-, and outline-adaptive stem darkening** ([`darken`]):
//!    - Same piecewise-linear Adobe/FreeType darkening curve (`500,325,1000,250,1667,200,2333,0`)
//!      with `OS/2 usWeightClass` / variable `wght` axis scaling and dense multi-contour attenuation.
//!    - Pure-Rust contour emboldening (`EmboldenPen` with feature `skrifa`, plus `swash` strength
//!      helpers and direct `parley::Run` integration with feature `parley`).
//! 2. **Linear-light & perceptual coverage compositing** ([`mode`], [`wgsl`]):
//!    - Four canonical modes matching Clearstem v2.1 (`Stock`, `Accurate`, `CoreText`, `Oled`),
//!      strictly opt-in (`Mode::Stock` when unset).
//!    - Both Skia-style foreground-aware 16-bucket LUT (`CoverageLut`, for atlas/mask pipelines)
//!      and **true per-channel IEC 61966-2-1 linear-light compositing** (`blend_srgb_true_linear`)
//!      for renderers that have the real destination pixel (Vello, `tiny-skia`, `wgpu`).

#![forbid(unsafe_code)]

pub mod darken;
pub mod linear_hdr;
pub mod mode;
pub mod pgoc;
pub mod wgsl;

#[cfg(feature = "skrifa")]
pub mod fontations_bridge;

#[cfg(feature = "skrifa")]
pub mod skrifa_ext;

#[cfg(feature = "parley")]
pub mod parley_ext;

#[cfg(feature = "swash")]
pub mod swash_ext;

pub use darken::{DarkeningParams, StemDarkening, compute_darkening};
pub use mode::{
    CoverageLut, LUMA_BUCKETS, Mode, blend_srgb_true_linear, blend_srgb_with_mode,
    srgb_from_linear, srgb_luma_rec709, srgb_to_linear,
};
pub use pgoc::{
    PGOC_WEAK_SRGB_CANDIDATE_STRENGTH, PgocError, PgocMode, PgocParams, PgocResult, PgocScratch,
    compensate_contours, compute_pgoc_result,
};
