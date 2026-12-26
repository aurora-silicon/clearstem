//! `parley` integration: compute Clearstem stem darkening directly from a [`parley::Run`] or
//! [`parley::GlyphRun`].

use parley::style::Brush;
use parley::{GlyphRun, Run};

use crate::darken::{DarkeningParams, StemDarkening, compute_darkening};

/// Compute Clearstem stem darkening for a [`parley::Run`].
///
/// Uses `run.font_size()` as `ppem`, and resolves effective font weight from the variable `wght`
/// axis (when feature `skrifa` is enabled) or `run.font_attrs().weight.value()`.
/// Pass `n_contours = 0` when contour count is not known ahead of time (or pass the glyph's
/// contour count for complex CJK/Indic attenuation).
#[must_use]
pub fn darkening_for_run<B: Brush>(
    params: &DarkeningParams,
    run: &Run<'_, B>,
    n_contours: usize,
) -> StemDarkening {
    let ppem = run.font_size();
    let weight = effective_weight_for_run(run);
    compute_darkening(params, ppem, weight, n_contours)
}

/// Convenience wrapper for [`parley::GlyphRun`].
#[must_use]
pub fn darkening_for_glyph_run<B: Brush>(
    params: &DarkeningParams,
    glyph_run: &GlyphRun<'_, B>,
    n_contours: usize,
) -> StemDarkening {
    darkening_for_run(params, glyph_run.run(), n_contours)
}

/// Resolve the effective weight class (`100..=900`) for a [`parley::Run`].
#[must_use]
pub fn effective_weight_for_run<B: Brush>(run: &Run<'_, B>) -> f32 {
    #[cfg(feature = "skrifa")]
    {
        let font_data = run.font();
        if let Ok(font_ref) =
            skrifa::FontRef::from_index(font_data.data.as_ref(), font_data.index)
        {
            let coords: Vec<skrifa::instance::NormalizedCoord> = run
                .normalized_coords()
                .iter()
                .map(|&c| skrifa::instance::NormalizedCoord::from_bits(c.to_bits()))
                .collect();
            return crate::skrifa_ext::weight_from_font(&font_ref, &coords);
        }
    }

    run.font_attrs().weight.value().clamp(100.0, 900.0)
}
