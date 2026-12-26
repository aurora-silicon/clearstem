//! Bonus Phase 4 Prototype: Negative-Space & Heavy-Weight Safeguard for Stem Darkening.
//!
//! Motivation: On the hardened 69-face corpus, unconstrained Clearstem darkening at 10-14 ppem
//! loses a minority of small counters on heavy/bold faces (`Noto Sans Arabic Bold`: 60/80/83%,
//! `Noto Sans Black`: 75/90/100%). Because every contour's signed area is already computed
//! during winding detection, inner counter contours (`area_i * total_area < 0`) are known for
//! free. Clamping `(sx, sy)` smoothly by BOTH:
//!   1. Heavy-weight attenuation (`weight > 600` smoothly tapers darkening), AND
//!   2. Inner-counter negative-space ratio (`sx <= 0.16 * min_counter_w`, `sy <= 0.16 * min_counter_h`,
//!      plus smooth ramp for sub-2px counters)
//! preserves small counters without introducing any discrete ppem step cliffs (since counter
//! dimensions scale linearly and continuously with `ppem` in hintless mode).

use clearstem::darken::{
    ContourCmd, DarkeningParams, StemDarkening, compute_darkening, embolden_contours, signed_area,
};
use skrifa::outline::OutlinePen;

pub struct SafeEmboldenPen<P: OutlinePen> {
    inner: P,
    params: DarkeningParams,
    ppem: f32,
    weight_class: f32,
    contours: Vec<Vec<ContourCmd>>,
    current: Vec<ContourCmd>,
}

impl<P: OutlinePen> SafeEmboldenPen<P> {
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

    pub fn finish(mut self) -> (P, StemDarkening) {
        if !self.current.is_empty() {
            self.contours.push(core::mem::take(&mut self.current));
        }

        let mut darkening = compute_darkening(
            &self.params,
            self.ppem,
            self.weight_class,
            self.contours.len(),
        );

        if !darkening.is_zero() && !self.contours.is_empty() {
            // 1. Heavy-weight smooth taper: Bold (>=700) and Black (900) already have strong stems.
            if self.weight_class > 600.0 {
                let t = ((self.weight_class - 600.0) / 300.0).clamp(0.0, 1.0);
                let w_scale = 1.0 - 0.65 * t; // 600 -> 1.0, 700 -> 0.783, 800 -> 0.567, 900 -> 0.35
                darkening.sx *= w_scale;
                darkening.sy *= w_scale;
            }

            // 2. Inner-counter negative-space clamp (continuous with ppem, zero step cliffs)
            let mut total_area = 0.0f32;
            let mut contour_stats: Vec<(f32, f32, f32)> = Vec::with_capacity(self.contours.len());
            for c in &self.contours {
                let mut pts = Vec::new();
                let mut min_x = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                let mut push_pt = |x: f32, y: f32| {
                    pts.push((x, y));
                    if x < min_x { min_x = x; }
                    if x > max_x { max_x = x; }
                    if y < min_y { min_y = y; }
                    if y > max_y { max_y = y; }
                };
                for &cmd in c {
                    match cmd {
                        ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => push_pt(x, y),
                        ContourCmd::QuadTo(cx, cy, x, y) => {
                            push_pt(cx, cy);
                            push_pt(x, y);
                        }
                        ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                            push_pt(c1x, c1y);
                            push_pt(c2x, c2y);
                            push_pt(x, y);
                        }
                        ContourCmd::Close => {}
                    }
                }
                let area = signed_area(&pts);
                total_area += area;
                let cw = (max_x - min_x).max(0.0);
                let ch = (max_y - min_y).max(0.0);
                contour_stats.push((area, cw, ch));
            }

            if total_area.abs() > 1e-5 {
                let mut min_counter_w = f32::INFINITY;
                let mut min_counter_h = f32::INFINITY;
                let mut has_counter = false;

                for &(area, cw, ch) in &contour_stats {
                    // Inner counter has opposite winding to overall glyph area
                    if area * total_area < -1e-4 && cw > 0.1 && ch > 0.1 {
                        has_counter = true;
                        if cw < min_counter_w {
                            min_counter_w = cw;
                        }
                        if ch < min_counter_h {
                            min_counter_h = ch;
                        }
                    }
                }

                if has_counter {
                    let min_dim = min_counter_w.min(min_counter_h);
                    // Smooth ramp down when smallest counter approaches 1-2 px,
                    // plus hard ratio cap so darkening never consumes >15% of a counter span.
                    let ramp = ((min_dim - 1.0) / 2.0).clamp(0.0, 1.0);
                    let max_sx = (0.15 * min_counter_w) * ramp;
                    let max_sy = (0.15 * min_counter_h) * ramp;
                    darkening.sx = darkening.sx.min(max_sx);
                    darkening.sy = darkening.sy.min(max_sy);
                }
            }
        }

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

impl<P: OutlinePen> OutlinePen for SafeEmboldenPen<P> {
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
