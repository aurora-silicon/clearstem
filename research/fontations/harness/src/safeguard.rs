//! Safeguarded Clearstem Stem Darkening with Zero-Allocation Reusable Scratch Buffers.
//!
//! Pure safe Rust (`no_std + alloc` compatible types only — zero `unsafe`, zero `std`-only types).
//!
//! Provides:
//! - [`ClearstemScratch`]: Reusable flat structure-of-arrays buffer holding command tags,
//!   coordinates, contour spans/bounds, and per-contour shifted displacements. Reusing a single
//!   [`ClearstemScratch`] across glyphs performs **zero heap allocations per glyph** after warm-up.
//! - [`SafeEmboldenScratchPen`]: Primary safeguarded `OutlinePen` wrapper borrowing
//!   `&mut ClearstemScratch`, applying:
//!   1. Heavy-weight smooth attenuation (`weight > 600` smoothly tapers darkening), and
//!   2. Inner-counter negative-space clamping (`sx <= 0.15 * min_counter_w * ramp`,
//!      `sy <= 0.15 * min_counter_h * ramp` for sub-3px counters),
//!   producing **bit-exact identical** outlines to [`SafeEmboldenPen`] without per-glyph allocations.
//! - [`SafeEmboldenPen`]: Per-glyph allocating baseline retained for A/B latency benchmarking
//!   and bit-exact output equivalence verification.

extern crate alloc;

use alloc::vec::Vec;
use clearstem::darken::{
    ContourCmd, DarkeningParams, StemDarkening, compute_darkening, embolden_contours, signed_area,
};
use skrifa::outline::OutlinePen;

/// Compact command tag stored in a flat buffer inside [`ClearstemScratch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdTag {
    MoveTo,
    LineTo,
    QuadTo,
    CurveTo,
    Close,
}

/// Slice bounds and geometric summary for a single contour inside [`ClearstemScratch`].
#[derive(Clone, Copy, Debug, Default)]
struct ContourSpan {
    cmd_start: usize,
    cmd_end: usize,
    pt_start: usize,
    pt_end: usize,
    area: f32,
    width: f32,
    height: f32,
}

/// Reusable scratch buffers for zero-allocation safeguarded stem darkening.
///
/// After warm-up on a typical glyph (or initialization via [`ClearstemScratch::with_capacity`]),
/// repeated draws through [`SafeEmboldenScratchPen`] reuse all internal `Vec` allocations
/// with zero heap allocations per glyph and zero stale state between calls.
#[derive(Clone, Debug, Default)]
pub struct ClearstemScratch {
    tags: Vec<CmdTag>,
    points: Vec<(f32, f32)>,
    contours: Vec<ContourSpan>,
    shifted: Vec<(f32, f32)>,
    cur_cmd_start: usize,
    cur_pt_start: usize,
}

impl ClearstemScratch {
    /// Creates an empty scratch buffer (allocates on first use, then reuses capacity).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a pre-sized scratch buffer capable of holding typical glyphs with zero
    /// allocations from the very first glyph.
    #[must_use]
    pub fn with_capacity(cmds: usize, points: usize, contours: usize) -> Self {
        Self {
            tags: Vec::with_capacity(cmds),
            points: Vec::with_capacity(points),
            contours: Vec::with_capacity(contours),
            shifted: Vec::with_capacity(points),
            cur_cmd_start: 0,
            cur_pt_start: 0,
        }
    }

    /// Resets logical lengths to zero while preserving all allocated backing capacities.
    #[inline]
    pub fn clear(&mut self) {
        self.tags.clear();
        self.points.clear();
        self.contours.clear();
        self.shifted.clear();
        self.cur_cmd_start = 0;
        self.cur_pt_start = 0;
    }

    /// Returns `(tags_cap, points_cap, contours_cap, shifted_cap)` for diagnostics & tests.
    #[must_use]
    pub fn capacities(&self) -> (usize, usize, usize, usize) {
        (
            self.tags.capacity(),
            self.points.capacity(),
            self.contours.capacity(),
            self.shifted.capacity(),
        )
    }

    /// Returns backing buffer addresses `(tags_ptr, points_ptr, contours_ptr, shifted_ptr)`
    /// for verifying zero reallocations across glyph loops without `unsafe`.
    #[must_use]
    pub fn buffer_ptrs(&self) -> (usize, usize, usize, usize) {
        (
            self.tags.as_ptr() as usize,
            self.points.as_ptr() as usize,
            self.contours.as_ptr() as usize,
            self.shifted.as_ptr() as usize,
        )
    }

    #[inline]
    fn flush_open_contour(&mut self) {
        if self.tags.len() > self.cur_cmd_start {
            self.contours.push(ContourSpan {
                cmd_start: self.cur_cmd_start,
                cmd_end: self.tags.len(),
                pt_start: self.cur_pt_start,
                pt_end: self.points.len(),
                area: 0.0,
                width: 0.0,
                height: 0.0,
            });
            self.cur_cmd_start = self.tags.len();
            self.cur_pt_start = self.points.len();
        }
    }
}

#[inline]
fn normalize_dir(dx: f32, dy: f32) -> Option<(f32, f32)> {
    let len = dx.hypot(dy);
    if len > 1e-6 {
        Some((dx / len, dy / len))
    } else {
        None
    }
}

/// Primary zero-allocation safeguarded Clearstem `OutlinePen` using a reusable [`ClearstemScratch`].
pub struct SafeEmboldenScratchPen<'s, P: OutlinePen> {
    inner: P,
    scratch: &'s mut ClearstemScratch,
    params: DarkeningParams,
    ppem: f32,
    weight_class: f32,
    counter_safeguard: bool,
}

impl<'s, P: OutlinePen> SafeEmboldenScratchPen<'s, P> {
    /// Creates a safeguarded darkening pen reusing `scratch` (automatically cleared on entry).
    #[must_use]
    pub fn new(
        inner: P,
        scratch: &'s mut ClearstemScratch,
        params: DarkeningParams,
        ppem: f32,
        weight_class: f32,
    ) -> Self {
        Self::with_safeguard(inner, scratch, params, ppem, weight_class, true)
    }

    /// Creates a darkening pen reusing `scratch` with explicit `counter_safeguard` toggle.
    #[must_use]
    pub fn with_safeguard(
        inner: P,
        scratch: &'s mut ClearstemScratch,
        params: DarkeningParams,
        ppem: f32,
        weight_class: f32,
        counter_safeguard: bool,
    ) -> Self {
        scratch.clear();
        Self {
            inner,
            scratch,
            params,
            ppem,
            weight_class,
            counter_safeguard,
        }
    }

    /// Finalizes the collected contours, applies safeguarded adaptive darkening using only
    /// `self.scratch`, replays the resulting outline into `inner`, and returns `(inner, darkening)`.
    #[must_use]
    pub fn finish(mut self) -> (P, StemDarkening) {
        self.scratch.flush_open_contour();

        let n_contours = self.scratch.contours.len();
        let mut darkening = compute_darkening(
            &self.params,
            self.ppem,
            self.weight_class,
            n_contours,
        );

        if n_contours == 0 {
            return (self.inner, darkening);
        }

        // Single pass over contours: compute signed area (and bbox dimensions for safeguard).
        let mut total_area = 0.0f32;
        for ci in 0..n_contours {
            let span = self.scratch.contours[ci];
            let pts = &self.scratch.points[span.pt_start..span.pt_end];
            let area = signed_area(pts);
            total_area += area;

            let (cw, ch) = if pts.is_empty() {
                (0.0, 0.0)
            } else {
                let mut min_x = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for &(x, y) in pts {
                    if x < min_x {
                        min_x = x;
                    }
                    if x > max_x {
                        max_x = x;
                    }
                    if y < min_y {
                        min_y = y;
                    }
                    if y > max_y {
                        max_y = y;
                    }
                }
                ((max_x - min_x).max(0.0), (max_y - min_y).max(0.0))
            };

            self.scratch.contours[ci].area = area;
            self.scratch.contours[ci].width = cw;
            self.scratch.contours[ci].height = ch;
        }

        if self.counter_safeguard && !darkening.is_zero() {
            // 1. Heavy-weight smooth taper: Bold (>=700) and Black (900) already have strong stems.
            if self.weight_class > 600.0 {
                let t = ((self.weight_class - 600.0) / 300.0).clamp(0.0, 1.0);
                let w_scale = 1.0 - 0.65 * t;
                darkening.sx *= w_scale;
                darkening.sy *= w_scale;
            }

            // 2. Inner-counter negative-space clamp (continuous with ppem, zero step cliffs)
            if total_area.abs() > 1e-5 {
                let mut min_counter_w = f32::INFINITY;
                let mut min_counter_h = f32::INFINITY;
                let mut has_counter = false;

                for ci in 0..n_contours {
                    let span = self.scratch.contours[ci];
                    if span.area * total_area < -1e-4 && span.width > 0.1 && span.height > 0.1 {
                        has_counter = true;
                        if span.width < min_counter_w {
                            min_counter_w = span.width;
                        }
                        if span.height < min_counter_h {
                            min_counter_h = span.height;
                        }
                    }
                }

                if has_counter {
                    let min_dim = min_counter_w.min(min_counter_h);
                    let ramp = ((min_dim - 1.0) / 2.0).clamp(0.0, 1.0);
                    let max_sx = (0.15 * min_counter_w) * ramp;
                    let max_sy = (0.15 * min_counter_h) * ramp;
                    darkening.sx = darkening.sx.min(max_sx);
                    darkening.sy = darkening.sy.min(max_sy);
                }
            }
        }

        let no_op = darkening.is_zero() || total_area.abs() < 1e-5;
        let hx = 0.5 * darkening.sx;
        let hy = 0.5 * darkening.sy;
        let sign = if total_area > 0.0 { 1.0f32 } else { -1.0f32 };

        for ci in 0..n_contours {
            let span = self.scratch.contours[ci];
            let pt_len = span.pt_end - span.pt_start;

            if no_op || pt_len < 2 {
                let mut pidx = span.pt_start;
                for tidx in span.cmd_start..span.cmd_end {
                    match self.scratch.tags[tidx] {
                        CmdTag::MoveTo => {
                            let (x, y) = self.scratch.points[pidx];
                            pidx += 1;
                            self.inner.move_to(x, y);
                        }
                        CmdTag::LineTo => {
                            let (x, y) = self.scratch.points[pidx];
                            pidx += 1;
                            self.inner.line_to(x, y);
                        }
                        CmdTag::QuadTo => {
                            let (cx, cy) = self.scratch.points[pidx];
                            let (x, y) = self.scratch.points[pidx + 1];
                            pidx += 2;
                            self.inner.quad_to(cx, cy, x, y);
                        }
                        CmdTag::CurveTo => {
                            let (c1x, c1y) = self.scratch.points[pidx];
                            let (c2x, c2y) = self.scratch.points[pidx + 1];
                            let (x, y) = self.scratch.points[pidx + 2];
                            pidx += 3;
                            self.inner.curve_to(c1x, c1y, c2x, c2y, x, y);
                        }
                        CmdTag::Close => self.inner.close(),
                    }
                }
                continue;
            }

            // Compute clamped-miter outward displacements into reusable `scratch.shifted`
            self.scratch.shifted.clear();
            let pts = &self.scratch.points[span.pt_start..span.pt_end];
            let n = pts.len();
            for i in 0..n {
                let cur = pts[i];

                let mut prev = cur;
                for step in 1..n {
                    let p = pts[(i + n - step) % n];
                    let dx = p.0 - cur.0;
                    let dy = p.1 - cur.1;
                    if dx * dx + dy * dy > 1e-10 {
                        prev = p;
                        break;
                    }
                }

                let mut next = cur;
                for step in 1..n {
                    let p = pts[(i + step) % n];
                    let dx = p.0 - cur.0;
                    let dy = p.1 - cur.1;
                    if dx * dx + dy * dy > 1e-10 {
                        next = p;
                        break;
                    }
                }

                let in_dir = normalize_dir(cur.0 - prev.0, cur.1 - prev.1);
                let out_dir = normalize_dir(next.0 - cur.0, next.1 - cur.1);

                let (ox, oy) = match (in_dir, out_dir) {
                    (Some((ix, iy)), Some((ox_d, oy_d))) => {
                        let n1 = (sign * iy, -sign * ix);
                        let n2 = (sign * oy_d, -sign * ox_d);
                        let bx = n1.0 + n2.0;
                        let by = n1.1 + n2.1;
                        let blen = bx.hypot(by);
                        if blen > 1e-4 {
                            let ux = bx / blen;
                            let uy = by / blen;
                            let cos_half = (ux * n1.0 + uy * n1.1).max(1.0 / 1.5);
                            let miter = 1.0 / cos_half;
                            (ux * miter * hx, uy * miter * hy)
                        } else {
                            (n1.0 * hx, n1.1 * hy)
                        }
                    }
                    (Some((ix, iy)), None) => (sign * iy * hx, -sign * ix * hy),
                    (None, Some((ox_d, oy_d))) => (sign * oy_d * hx, -sign * ox_d * hy),
                    (None, None) => (0.0, 0.0),
                };

                self.scratch.shifted.push((cur.0 + ox, cur.1 + oy));
            }

            let mut pidx = 0usize;
            for tidx in span.cmd_start..span.cmd_end {
                match self.scratch.tags[tidx] {
                    CmdTag::MoveTo => {
                        let (x, y) = self.scratch.shifted[pidx];
                        pidx += 1;
                        self.inner.move_to(x, y);
                    }
                    CmdTag::LineTo => {
                        let (x, y) = self.scratch.shifted[pidx];
                        pidx += 1;
                        self.inner.line_to(x, y);
                    }
                    CmdTag::QuadTo => {
                        let (cx, cy) = self.scratch.shifted[pidx];
                        let (x, y) = self.scratch.shifted[pidx + 1];
                        pidx += 2;
                        self.inner.quad_to(cx, cy, x, y);
                    }
                    CmdTag::CurveTo => {
                        let (c1x, c1y) = self.scratch.shifted[pidx];
                        let (c2x, c2y) = self.scratch.shifted[pidx + 1];
                        let (x, y) = self.scratch.shifted[pidx + 2];
                        pidx += 3;
                        self.inner.curve_to(c1x, c1y, c2x, c2y, x, y);
                    }
                    CmdTag::Close => self.inner.close(),
                }
            }
        }

        (self.inner, darkening)
    }
}

impl<P: OutlinePen> OutlinePen for SafeEmboldenScratchPen<'_, P> {
    #[inline]
    fn move_to(&mut self, x: f32, y: f32) {
        self.scratch.flush_open_contour();
        self.scratch.tags.push(CmdTag::MoveTo);
        self.scratch.points.push((x, y));
    }

    #[inline]
    fn line_to(&mut self, x: f32, y: f32) {
        self.scratch.tags.push(CmdTag::LineTo);
        self.scratch.points.push((x, y));
    }

    #[inline]
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.scratch.tags.push(CmdTag::QuadTo);
        self.scratch.points.push((cx0, cy0));
        self.scratch.points.push((x, y));
    }

    #[inline]
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.scratch.tags.push(CmdTag::CurveTo);
        self.scratch.points.push((cx0, cy0));
        self.scratch.points.push((cx1, cy1));
        self.scratch.points.push((x, y));
    }

    #[inline]
    fn close(&mut self) {
        self.scratch.tags.push(CmdTag::Close);
        self.scratch.flush_open_contour();
    }
}

/// Per-glyph allocating safeguarded baseline (retained for A/B latency comparison and
/// bit-exact output verification against [`SafeEmboldenScratchPen`]).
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
                    if x < min_x {
                        min_x = x;
                    }
                    if x > max_x {
                        max_x = x;
                    }
                    if y < min_y {
                        min_y = y;
                    }
                    if y > max_y {
                        max_y = y;
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[derive(Default, Debug, PartialEq)]
    struct RecordingPen {
        cmds: Vec<ContourCmd>,
    }

    impl OutlinePen for RecordingPen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.cmds.push(ContourCmd::MoveTo(x, y));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.cmds.push(ContourCmd::LineTo(x, y));
        }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.cmds.push(ContourCmd::QuadTo(cx0, cy0, x, y));
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.cmds.push(ContourCmd::CurveTo(cx0, cy0, cx1, cy1, x, y));
        }
        fn close(&mut self) {
            self.cmds.push(ContourCmd::Close);
        }
    }

    fn draw_ring_with_curves(pen: &mut impl OutlinePen) {
        // Outer CCW contour with quad + cubic segments
        pen.move_to(0.0, 0.0);
        pen.line_to(10.0, 0.0);
        pen.quad_to(12.0, 5.0, 10.0, 10.0);
        pen.curve_to(7.0, 12.0, 3.0, 12.0, 0.0, 10.0);
        pen.close();
        // Inner CW counter (opposite winding, 2x2 px box)
        pen.move_to(4.0, 4.0);
        pen.line_to(4.0, 6.0);
        pen.line_to(6.0, 6.0);
        pen.line_to(6.0, 4.0);
        pen.close();
    }

    #[test]
    fn scratch_matches_alloc_bit_exact_on_mixed_curves_and_counters() {
        let params = DarkeningParams::DEFAULT;
        let mut scratch = ClearstemScratch::with_capacity(64, 128, 8);
        let caps0 = scratch.capacities();
        let ptrs0 = scratch.buffer_ptrs();

        for &ppem in &[10.0f32, 12.0, 14.0, 18.0, 36.0] {
            for &weight in &[200.0f32, 400.0, 700.0, 900.0] {
                let mut alloc_pen = SafeEmboldenPen::new(RecordingPen::default(), params, ppem, weight);
                draw_ring_with_curves(&mut alloc_pen);
                let (rec_alloc, d_alloc) = alloc_pen.finish();

                let mut scratch_pen =
                    SafeEmboldenScratchPen::new(RecordingPen::default(), &mut scratch, params, ppem, weight);
                draw_ring_with_curves(&mut scratch_pen);
                let (rec_scratch, d_scratch) = scratch_pen.finish();

                assert_eq!(d_alloc, d_scratch);
                assert_eq!(rec_alloc.cmds, rec_scratch.cmds);
            }
        }

        // Pre-sized scratch must never reallocate from the very first glyph
        assert_eq!(scratch.capacities(), caps0);
        assert_eq!(scratch.buffer_ptrs(), ptrs0);
    }

    #[test]
    fn empty_glyph_leaves_zero_stale_state_in_scratch() {
        let params = DarkeningParams::DEFAULT;
        let mut scratch = ClearstemScratch::new();

        // Populate scratch with a non-empty glyph first
        let mut p1 = SafeEmboldenScratchPen::new(RecordingPen::default(), &mut scratch, params, 14.0, 400.0);
        draw_ring_with_curves(&mut p1);
        let (rec1, _) = p1.finish();
        assert!(!rec1.cmds.is_empty());

        // Immediately draw an empty glyph (no OutlinePen calls at all)
        let p2 = SafeEmboldenScratchPen::new(RecordingPen::default(), &mut scratch, params, 14.0, 400.0);
        let (rec2, _) = p2.finish();
        assert_eq!(rec2.cmds, vec![]);
    }
}
