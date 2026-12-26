//! `swash` integration: helper to apply Clearstem [`StemDarkening`] to `swash::scale::Render`.

use swash::scale::Render;

use crate::darken::StemDarkening;

/// Configure a [`swash::scale::Render`] with Clearstem's adaptive embolden strength
/// (no-op if `darkening` is zero).
pub fn apply_darkening<'a, 'b>(
    render: &'b mut Render<'a>,
    darkening: StemDarkening,
) -> &'b mut Render<'a> {
    if !darkening.is_zero() {
        render.embolden(darkening.swash_strength());
    }
    render
}
