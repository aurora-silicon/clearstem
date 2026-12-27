//! `skrifa` integration: drop-in [`EmboldenPen`] for `OutlinePen` pipelines (Vello, Kurbo, tiny-skia)
//! and font weight extraction (`wght` axis + `OS/2 usWeightClass`).

use skrifa::instance::NormalizedCoord;
use skrifa::outline::OutlinePen;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider, Tag};

use crate::darken::{
    ContourCmd, DarkeningParams, StemDarkening, compute_darkening, embolden_contours,
};

/// Resolve effective typographic weight (`100.0..=900.0`) from a [`FontRef`] and optional
/// variable-font normalized coordinates (`wght` axis takes precedence over `OS/2 usWeightClass`).
#[must_use]
pub fn weight_from_font(font: &FontRef<'_>, normalized_coords: &[NormalizedCoord]) -> f32 {
    let wght_tag = Tag::new(b"wght");
    let axes = font.axes();
    for (idx, axis) in axes.iter().enumerate() {
        if axis.tag() == wght_tag {
            let def = axis.default_value();
            if let Some(&coord) = normalized_coords.get(idx) {
                let c = coord.to_f32();
                let val = if c < 0.0 {
                    def + c * (def - axis.min_value())
                } else {
                    def + c * (axis.max_value() - def)
                };
                return val.clamp(100.0, 900.0);
            }
            return def.clamp(100.0, 900.0);
        }
    }

    if let Ok(os2) = font.os2() {
        let w = f32::from(os2.us_weight_class());
        if w > 0.0 {
            return w.clamp(100.0, 900.0);
        }
    }

    400.0
}

/// Drop-in [`OutlinePen`] adapter that buffers a glyph's contours, computes Clearstem adaptive
/// stem darkening (including contour-count attenuation), emboldens the contours outward, and
/// replays them into an inner [`OutlinePen`] (e.g. `kurbo::BezPath`, `vello::Scene`, or `tiny-skia`).
///
/// Call [`EmboldenPen::finish`] after `OutlineGlyph::draw(...)` to emit the emboldened outline.
#[derive(Debug)]
pub struct EmboldenPen<P: OutlinePen> {
    inner: P,
    params: DarkeningParams,
    ppem: f32,
    weight_class: f32,
    contours: Vec<Vec<ContourCmd>>,
    current: Vec<ContourCmd>,
}

impl<P: OutlinePen> EmboldenPen<P> {
    /// Create a new [`EmboldenPen`] wrapping `inner`.
    #[must_use]
    pub fn new(inner: P, params: DarkeningParams, ppem: f32, weight_class: f32) -> Self {
        Self {
            inner,
            params,
            ppem,
            weight_class,
            contours: Vec::new(),
            current: Vec::new(),
        }
    }

    /// Apply Clearstem stem darkening based on the collected contour count and replay the
    /// emboldened outline into the inner pen, returning `(inner_pen, applied_darkening)`.
    #[must_use]
    pub fn finish(self) -> (P, StemDarkening) {
        self.replay(None)
    }

    /// Apply the experimental stage instead of the legacy darkening curve.
    /// Supply already scaled outlines and use the same physical size in the settings.
    pub fn finish_macos(self, settings: crate::macos::Smoothing) -> (P, StemDarkening) {
        self.replay(Some(settings))
    }

    fn replay(mut self, settings: Option<crate::macos::Smoothing>) -> (P, StemDarkening) {
        if !self.current.is_empty() {
            self.contours.push(core::mem::take(&mut self.current));
        }

        let darkening = match settings {
            Some(s) => s.for_contours(&self.contours),
            None => compute_darkening(
                &self.params,
                self.ppem,
                self.weight_class,
                self.contours.len(),
            ),
        };
        let emboldened = embolden_contours(&self.contours, darkening);

        for contour in emboldened {
            for cmd in contour {
                match cmd {
                    ContourCmd::MoveTo(x, y) => self.inner.move_to(x, y),
                    ContourCmd::LineTo(x, y) => self.inner.line_to(x, y),
                    ContourCmd::QuadTo(cx, cy, x, y) => self.inner.quad_to(cx, cy, x, y),
                    ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                        self.inner.curve_to(c1x, c1y, c2x, c2y, x, y);
                    }
                    ContourCmd::Close => self.inner.close(),
                }
            }
        }

        (self.inner, darkening)
    }
}

impl<P: OutlinePen> OutlinePen for EmboldenPen<P> {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.current.is_empty() {
            self.contours.push(core::mem::take(&mut self.current));
        }
        self.current.push(ContourCmd::MoveTo(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current.push(ContourCmd::LineTo(x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.current.push(ContourCmd::QuadTo(cx0, cy0, x, y));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.current
            .push(ContourCmd::CurveTo(cx0, cy0, cx1, cy1, x, y));
    }

    fn close(&mut self) {
        self.current.push(ContourCmd::Close);
        if !self.current.is_empty() {
            self.contours.push(core::mem::take(&mut self.current));
        }
    }
}
