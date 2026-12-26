//! Size-, weight-, and outline-complexity-adaptive stem darkening.
//!
//! Uses the same piecewise-linear darkening parameter curve as FreeType's CFF / autofitter /
//! Clearstem TrueType driver (`[x1, y1, x2, y2, x3, y3, x4, y4]`), plus pure-Rust contour
//! normal-offset emboldening matching `FT_Outline_EmboldenXY` semantics.

/// Adobe / FreeType 4-point piecewise-linear stem-darkening curve.
///
/// Each pair `(x_i, y_i)` maps a scaled stem width `x_i` (in 1/1000ths of a pixel, `x1 <= x2 <= x3 <= x4`)
/// to a darkening amount `y_i` (in 1/1000ths of an em, `0..=500`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DarkeningParams {
    /// Piecewise-linear curve `[x1, y1, x2, y2, x3, y3, x4, y4]`.
    pub params: [i32; 8],
}

impl DarkeningParams {
    /// Default Clearstem curve (`500,325, 1000,250, 1667,200, 2333,0`).
    pub const DEFAULT: Self = Self {
        params: [500, 325, 1000, 250, 1667, 200, 2333, 0],
    };

    /// Upstream FreeType CFF default curve (`500,400, 1000,275, 1667,275, 2333,0`).
    pub const FREETYPE_CFF: Self = Self {
        params: [500, 400, 1000, 275, 1667, 275, 2333, 0],
    };

    /// Lighter curve tuned for 2x integer Retina displays (`500,250, 1000,175, 1667,125, 2333,0`).
    pub const RETINA: Self = Self {
        params: [500, 250, 1000, 175, 1667, 125, 2333, 0],
    };

    /// Validate parameters using the same monotonicity and range checks as FreeType's `ttdriver.c` / `afmodule.c`.
    #[must_use]
    pub const fn new(params: [i32; 8]) -> Option<Self> {
        let [x1, y1, x2, y2, x3, y3, x4, y4] = params;
        if x1 < 0 || x2 < 0 || x3 < 0 || x4 < 0 {
            return None;
        }
        if y1 < 0 || y2 < 0 || y3 < 0 || y4 < 0 {
            return None;
        }
        if x1 > x2 || x2 > x3 || x3 > x4 {
            return None;
        }
        if y1 > 500 || y2 > 500 || y3 > 500 || y4 > 500 {
            return None;
        }
        Some(Self { params })
    }
}

impl Default for DarkeningParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Computed stem darkening shift in pixels (`sx` horizontal, `sy` vertical).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct StemDarkening {
    /// Horizontal outline expansion in pixels.
    pub sx: f32,
    /// Vertical outline expansion in pixels (`2/3 * sx`, matching Clearstem FreeType).
    pub sy: f32,
}

impl StemDarkening {
    /// Zero darkening (no-op).
    pub const ZERO: Self = Self { sx: 0.0, sy: 0.0 };

    /// Returns `true` if darkening is effectively zero.
    #[must_use]
    pub fn is_zero(self) -> bool {
        self.sx <= 1e-4 && self.sy <= 1e-4
    }

    /// Scalar embolden strength for rasterizers that take a single `f32` strength (e.g. `swash::scale::Render::embolden`).
    ///
    /// Note: Swash applies emboldening symmetrically on both axes, so we return the geometric-ish
    /// average `(sx + sy) * 0.5` (~`0.833 * sx`) to avoid over-thickening horizontal strokes.
    #[must_use]
    pub fn swash_strength(self) -> f32 {
        0.5 * (self.sx + self.sy)
    }
}

/// Estimate nominal stem width in 1/1000ths of an em from `OS/2 usWeightClass` or variable `wght` (`100..=900`).
#[must_use]
pub fn estimate_stem_per_1000(weight_class: f32) -> f32 {
    let w = weight_class.clamp(100.0, 900.0);
    if w <= 400.0 {
        48.0 + (w - 100.0) * 27.0 / 300.0
    } else if w <= 700.0 {
        75.0 + (w - 400.0) * 26.0 / 300.0
    } else {
        101.0 + (w - 700.0) * 17.0 / 200.0
    }
}

/// Compute adaptive stem darkening `(sx, sy)` in pixels for a glyph at `ppem` pixels-per-em,
/// `weight_class` (`100..=900`, e.g. `400.0` for Regular), and `n_contours` (pass `0` if unknown).
#[must_use]
pub fn compute_darkening(
    params: &DarkeningParams,
    ppem: f32,
    weight_class: f32,
    n_contours: usize,
) -> StemDarkening {
    if !ppem.is_finite() || ppem < 4.0 {
        return StemDarkening::ZERO;
    }

    let [x1, y1, x2, y2, x3, y3, x4, y4] = params.params.map(|v| v as f32);
    let stem_per_1000 = estimate_stem_per_1000(weight_class);
    // Scaled stem width in 1/1000ths of a pixel (matches FreeType `scaled_stem = stem * ppem`).
    let scaled_stem = stem_per_1000 * ppem;

    let y_mpx = if scaled_stem < x1 {
        y1
    } else if scaled_stem < x2 {
        let dx = (x2 - x1).max(1.0);
        y1 + (y2 - y1) * (scaled_stem - x1) / dx
    } else if scaled_stem < x3 {
        let dx = (x3 - x2).max(1.0);
        y2 + (y3 - y2) * (scaled_stem - x2) / dx
    } else if scaled_stem < x4 {
        let dx = (x4 - x3).max(1.0);
        y3 + (y4 - y3) * (scaled_stem - x3) / dx
    } else {
        y4
    };

    if y_mpx <= 0.0 {
        return StemDarkening::ZERO;
    }

    // `y_mpx` is in 1/1000ths of a pixel (matching FreeType's `tt_compute_darkening_26_6`),
    // capped at 1.0 px total expansion.
    let mut sx = (y_mpx / 1000.0).min(1.0);

    // Dense multi-contour attenuation (reduces counter fill-in on complex CJK/Indic glyphs)
    if n_contours > 6 {
        sx *= 6.0 / n_contours as f32;
    }

    let sy = sx * (2.0 / 3.0);
    StemDarkening { sx, sy }
}

/// A single drawing command in a closed glyph contour (used by the pure-Rust emboldener).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContourCmd {
    /// Start contour at `(x, y)`.
    MoveTo(f32, f32),
    /// Line segment to `(x, y)`.
    LineTo(f32, f32),
    /// Quadratic Bezier with control `(cx, cy)` and end `(x, y)`.
    QuadTo(f32, f32, f32, f32),
    /// Cubic Bezier with controls `(c1x, c1y)`, `(c2x, c2y)` and end `(x, y)`.
    CurveTo(f32, f32, f32, f32, f32, f32),
    /// Close current contour.
    Close,
}

/// Compute signed shoelace area of a polyline (used to detect glyph winding orientation).
#[must_use]
pub fn signed_area(pts: &[(f32, f32)]) -> f32 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut area2 = 0.0f32;
    for i in 0..pts.len() {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % pts.len()];
        area2 += x0 * y1 - x1 * y0;
    }
    0.5 * area2
}

#[inline]
fn normalize(dx: f32, dy: f32) -> Option<(f32, f32)> {
    let len = dx.hypot(dy);
    if len > 1e-6 {
        Some((dx / len, dy / len))
    } else {
        None
    }
}

/// Offset a glyph's closed contours outward by `(sx, sy)` pixels using clamped miter bisectors
/// (pure-Rust equivalent of `FT_Outline_EmboldenXY` for `skrifa::outline::OutlinePen` / `kurbo`).
///
/// Automatically detects the glyph's overall winding orientation from total signed area so both
/// TrueType (CW outer) and CFF/PostScript (CCW outer) outlines expand outward (and inner counters
/// shrink cleanly without inverting).
#[must_use]
pub fn embolden_contours(contours: &[Vec<ContourCmd>], darkening: StemDarkening) -> Vec<Vec<ContourCmd>> {
    if darkening.is_zero() || contours.is_empty() {
        return contours.to_vec();
    }

    // Half-shift on each side of a stem expands total stroke width by `(sx, sy)`
    let hx = 0.5 * darkening.sx;
    let hy = 0.5 * darkening.sy;

    // Determine global glyph winding from sum of signed areas across all contours
    let mut total_area = 0.0f32;
    let mut flat_contours: Vec<Vec<(f32, f32)>> = Vec::with_capacity(contours.len());
    for c in contours {
        let mut pts = Vec::new();
        for &cmd in c {
            match cmd {
                ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => pts.push((x, y)),
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    pts.push((cx, cy));
                    pts.push((x, y));
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    pts.push((c1x, c1y));
                    pts.push((c2x, c2y));
                    pts.push((x, y));
                }
                ContourCmd::Close => {}
            }
        }
        total_area += signed_area(&pts);
        flat_contours.push(pts);
    }

    if total_area.abs() < 1e-5 {
        return contours.to_vec();
    }
    // If total_area > 0 (CCW outer in Y-up, CW in Y-down), outward normal for segment (dx, dy) is (dy, -dx).
    // If total_area < 0, outward normal is (-dy, dx).
    let sign = if total_area > 0.0 { 1.0f32 } else { -1.0f32 };

    let mut out = Vec::with_capacity(contours.len());
    for (ci, cmds) in contours.iter().enumerate() {
        let pts = &flat_contours[ci];
        let n = pts.len();
        if n < 2 {
            out.push(cmds.clone());
            continue;
        }

        // Compute outward offset vector at each control/on-curve point in the flattened sequence
        let mut shifted = Vec::with_capacity(n);
        for i in 0..n {
            let cur = pts[i];
            // Find previous distinct point
            let mut prev = cur;
            for step in 1..n {
                let p = pts[(i + n - step) % n];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    prev = p;
                    break;
                }
            }
            // Find next distinct point
            let mut next = cur;
            for step in 1..n {
                let p = pts[(i + step) % n];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    next = p;
                    break;
                }
            }

            let in_dir = normalize(cur.0 - prev.0, cur.1 - prev.1);
            let out_dir = normalize(next.0 - cur.0, next.1 - cur.1);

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
                        // Miter scale = 1 / dot(u, n1), clamped to 1.5 to avoid spikes on sharp corners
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
            shifted.push((cur.0 + ox, cur.1 + oy));
        }

        // Replay commands with shifted coordinates
        let mut idx = 0usize;
        let mut new_cmds = Vec::with_capacity(cmds.len());
        for &cmd in cmds {
            match cmd {
                ContourCmd::MoveTo(_, _) => {
                    let (x, y) = shifted[idx];
                    idx += 1;
                    new_cmds.push(ContourCmd::MoveTo(x, y));
                }
                ContourCmd::LineTo(_, _) => {
                    let (x, y) = shifted[idx];
                    idx += 1;
                    new_cmds.push(ContourCmd::LineTo(x, y));
                }
                ContourCmd::QuadTo(_, _, _, _) => {
                    let (cx, cy) = shifted[idx];
                    let (x, y) = shifted[idx + 1];
                    idx += 2;
                    new_cmds.push(ContourCmd::QuadTo(cx, cy, x, y));
                }
                ContourCmd::CurveTo(_, _, _, _, _, _) => {
                    let (c1x, c1y) = shifted[idx];
                    let (c2x, c2y) = shifted[idx + 1];
                    let (x, y) = shifted[idx + 2];
                    idx += 3;
                    new_cmds.push(ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y));
                }
                ContourCmd::Close => new_cmds.push(ContourCmd::Close),
            }
        }
        out.push(new_cmds);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darkening_tapers_with_size_and_weight_and_contours() {
        let p = DarkeningParams::DEFAULT;
        let d14_light = compute_darkening(&p, 14.0, 200.0, 2);
        let d14_reg = compute_darkening(&p, 14.0, 400.0, 2);
        let d14_bold = compute_darkening(&p, 14.0, 800.0, 2);
        let d48_reg = compute_darkening(&p, 48.0, 400.0, 2);
        let d14_cjk = compute_darkening(&p, 14.0, 400.0, 14);

        assert!(d14_reg.sx > 0.15 && d14_reg.sx <= 0.5);
        assert!(d14_light.sx >= d14_reg.sx && d14_reg.sx > d14_bold.sx);
        assert!(d48_reg.is_zero(), "48ppem should taper to zero, got {d48_reg:?}");
        assert!(d14_cjk.sx < d14_reg.sx, "complex contour glyph should attenuate");
    }

    #[test]
    fn params_validation_matches_freetype() {
        assert!(DarkeningParams::new(DarkeningParams::DEFAULT.params).is_some());
        assert!(DarkeningParams::new([1000, 300, 500, 200, 1500, 100, 2000, 0]).is_none());
        assert!(DarkeningParams::new([500, 600, 1000, 200, 1500, 100, 2000, 0]).is_none());
    }

    #[test]
    fn embolden_expands_square_outward_for_both_windings() {
        let sq_ccw = vec![vec![
            ContourCmd::MoveTo(0.0, 0.0),
            ContourCmd::LineTo(10.0, 0.0),
            ContourCmd::LineTo(10.0, 10.0),
            ContourCmd::LineTo(0.0, 10.0),
            ContourCmd::Close,
        ]];
        let emb = embolden_contours(&sq_ccw, StemDarkening { sx: 0.4, sy: 0.2 });
        if let ContourCmd::MoveTo(x0, y0) = emb[0][0] {
            assert!((x0 - (-0.2)).abs() < 1e-4, "x0={x0}");
            assert!((y0 - (-0.1)).abs() < 1e-4, "y0={y0}");
        } else {
            panic!("expected MoveTo");
        }

        // Reversed (CW) winding should still expand outward!
        let sq_cw = vec![vec![
            ContourCmd::MoveTo(0.0, 0.0),
            ContourCmd::LineTo(0.0, 10.0),
            ContourCmd::LineTo(10.0, 10.0),
            ContourCmd::LineTo(10.0, 0.0),
            ContourCmd::Close,
        ]];
        let emb_cw = embolden_contours(&sq_cw, StemDarkening { sx: 0.4, sy: 0.2 });
        if let ContourCmd::MoveTo(x0, y0) = emb_cw[0][0] {
            assert!((x0 - (-0.2)).abs() < 1e-4, "CW x0={x0}");
            assert!((y0 - (-0.1)).abs() < 1e-4, "CW y0={y0}");
        } else {
            panic!("expected MoveTo");
        }
    }
}
