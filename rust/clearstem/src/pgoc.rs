//! Experimental, foreground-agnostic optical stem compensation (PGOC & Hydraulic).
//!
//! Implements full **PGOC** (Principled Geometry-Aware Optical Compensation) and the
//! simpler **Hydraulic** (`2|A|/P`) comparison mode operating strictly on scaled outline
//! geometry.
//!
//! # Design invariants
//! - **Disabled by default** (`PgocMode::Off`); does not alter shipping Clearstem defaults.
//! - **Foreground-agnostic**: preserves `1x` glyph cache semantics (zero color/compositor coupling).
//! - **Display-agnostic**: depends solely on rasterized glyph geometry, never monitor PPI/EDID/panel type.
//! - **Hinting-orthogonal**: applies identically to unhinted or hinted outlines (`DrawSettings::unhinted`
//!   or `DrawSettings::hinted`).
//! - **Zero steady-state allocations** via caller-reusable [`PgocScratch`].
//! - **Hardened overflow & validation**: explicit parameter bounds, finite-coordinate guards,
//!   safe no-op on point/contour scratch overflow, and graceful hydraulic fallback on segment overflow.

use core::fmt;

use crate::darken::{ContourCmd, StemDarkening, embolden_contours};

/// Maximum flattened vertices held in [`PgocScratch`] before triggering safe no-op.
pub const PGOC_MAX_FLAT_PTS: usize = 4096;
/// Maximum contours held in [`PgocScratch`] before triggering safe no-op.
pub const PGOC_MAX_CONTOURS: usize = 256;
/// Maximum vertical or horizontal segments tracked per glyph before falling back to hydraulic width.
pub const PGOC_MAX_SEGS: usize = 128;
/// Maximum absolute coordinate magnitude (pixels) accepted before rejecting an outline.
pub const PGOC_MAX_COORD_PX: f64 = 8_000_000.0;

/// Promising experimentally selected operating point for stock sRGB compositing.
///
/// Treated explicitly as an experimental candidate, **not** a universally validated optimum.
pub const PGOC_WEAK_SRGB_CANDIDATE_STRENGTH: f64 = 0.35;

/// Optical compensation algorithm selection.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PgocMode {
    /// No outline modification (default).
    #[default]
    Off,
    /// Full PGOC: anisotropic H/V stem pairing + hydraulic fallback + clearance cap.
    Pgoc,
    /// Simpler comparison model: isotropic hydraulic width `2|A|/P` + clearance cap.
    Hydraulic,
}

/// Validation or outline error returned by PGOC entry points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PgocError {
    /// A parameter in [`PgocParams`] was non-finite or out of its valid range.
    InvalidParam(&'static str),
    /// An outline contained non-finite or overflow coordinates.
    InvalidOutline(&'static str),
}

impl fmt::Display for PgocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParam(msg) => write!(f, "invalid PGOC parameter: {msg}"),
            Self::InvalidOutline(msg) => write!(f, "invalid PGOC outline: {msg}"),
        }
    }
}

impl std::error::Error for PgocError {}

/// Tunable parameters for PGOC / Hydraulic optical compensation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PgocParams {
    /// Selected compensation mode (`Off` by default).
    pub mode: PgocMode,
    /// User-adjustable compensation strength in `0.0..=2.0` (recommended UI range `0.0..=1.5`).
    pub strength: f64,
    /// Nyquist decay transition width in pixels (`0.25..=16.0`, default `1.80`).
    pub w0_px: f64,
    /// Per-edge offset ceiling in pixels (`0.0..=1.0`, default `0.16`).
    pub delta_max_px: f64,
    /// Thin-stem ramp scale in pixels (`0.05..=4.0`, default `0.55`).
    pub w_min_px: f64,
    /// Proportional thin-stem cap fraction (`0.0..=0.5`, default `0.14`).
    pub rho_thin: f64,
    /// Counter / inter-stroke clearance cap fraction (`0.0..=0.5`, default `0.16`).
    pub beta_clear: f64,
    /// Explicit per-font or per-strike opt-out.
    pub force_bypass: bool,
    /// Strike-level pixel-grid detection bypass flag.
    pub pixel_grid_bypass: bool,
}

impl Default for PgocParams {
    fn default() -> Self {
        Self::new(PgocMode::Off, 0.0)
    }
}

impl PgocParams {
    /// Construct validated defaults for `mode` and `strength` (non-finite strength clamps to `0.0`).
    #[must_use]
    pub fn new(mode: PgocMode, strength: f64) -> Self {
        let s = if strength.is_finite() {
            strength.clamp(0.0, 2.0)
        } else {
            0.0
        };
        Self {
            mode,
            strength: s,
            w0_px: 1.80,
            delta_max_px: 0.16,
            w_min_px: 0.55,
            rho_thin: 0.14,
            beta_clear: 0.16,
            force_bypass: false,
            pixel_grid_bypass: false,
        }
    }

    /// Experimentally selected weak sRGB candidate (`PgocMode::Pgoc`, `strength = 0.35`).
    ///
    /// Treated as a promising experimentally selected operating point, not a universally
    /// validated optimum.
    #[must_use]
    pub fn weak_srgb_candidate() -> Self {
        Self::new(PgocMode::Pgoc, PGOC_WEAK_SRGB_CANDIDATE_STRENGTH)
    }

    /// Simpler hydraulic-only comparison configuration at the requested strength.
    #[must_use]
    pub fn hydraulic(strength: f64) -> Self {
        Self::new(PgocMode::Hydraulic, strength)
    }

    /// Strictly validate all numeric parameter bounds.
    pub fn validate(&self) -> Result<(), PgocError> {
        if !self.strength.is_finite() || !(0.0..=2.0).contains(&self.strength) {
            return Err(PgocError::InvalidParam("strength must be finite in [0.0, 2.0]"));
        }
        if !self.w0_px.is_finite() || !(0.25..=16.0).contains(&self.w0_px) {
            return Err(PgocError::InvalidParam("w0_px must be finite in [0.25, 16.0]"));
        }
        if !self.delta_max_px.is_finite() || !(0.0..=1.0).contains(&self.delta_max_px) {
            return Err(PgocError::InvalidParam("delta_max_px must be finite in [0.0, 1.0]"));
        }
        if !self.w_min_px.is_finite() || !(0.05..=4.0).contains(&self.w_min_px) {
            return Err(PgocError::InvalidParam("w_min_px must be finite in [0.05, 4.0]"));
        }
        if !self.rho_thin.is_finite() || !(0.0..=0.5).contains(&self.rho_thin) {
            return Err(PgocError::InvalidParam("rho_thin must be finite in [0.0, 0.5]"));
        }
        if !self.beta_clear.is_finite() || !(0.0..=0.5).contains(&self.beta_clear) {
            return Err(PgocError::InvalidParam("beta_clear must be finite in [0.0, 0.5]"));
        }
        Ok(())
    }
}

/// Diagnostic and applied-shift result for a single glyph compensation call.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PgocResult {
    /// Applied total horizontal outline expansion in pixels.
    pub dx_px: f64,
    /// Applied total vertical outline expansion in pixels.
    pub dy_px: f64,
    /// Measured vertical stem width in pixels.
    pub w_x: f64,
    /// Measured horizontal stem width in pixels.
    pub w_y: f64,
    /// Hydraulic stem width `2|A|/P` in pixels.
    pub w_hyd: f64,
    /// Effective interior / inter-stroke clearance bound in pixels.
    pub c_eff: f64,
    /// Measured pixel-grid alignment fraction in `0.0..=1.0`.
    pub f_grid: f64,
    /// `true` if compensation was bypassed (opt-out, pixel-grid, degenerate, or scratch overflow).
    pub bypassed: bool,
    /// `true` if outline exceeded scratch point/contour capacity (safe no-op applied).
    pub scratch_overflow: bool,
    /// `true` if H/V segment table filled and PGOC fell back gracefully to hydraulic width.
    pub fallback_hydraulic: bool,
}

#[derive(Debug, Default, Clone, Copy)]
struct Seg {
    coord: f64,
    lo: f64,
    hi: f64,
    dir: i8,
}

/// Caller-owned reusable workspace eliminating steady-state heap allocations during glyph analysis.
#[derive(Debug, Clone)]
pub struct PgocScratch {
    pts: Vec<(f64, f64)>,
    c_ranges: Vec<(usize, usize)>,
    vsegs: Vec<Seg>,
    hsegs: Vec<Seg>,
    c_area: Vec<f64>,
    c_perim: Vec<f64>,
    c_bbox: Vec<(f64, f64, f64, f64)>,
    vw_samples: Vec<f64>,
    hw_samples: Vec<f64>,
    overflow_pts: bool,
    overflow_contours: bool,
    overflow_segs: bool,
}

impl Default for PgocScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl PgocScratch {
    /// Pre-allocate fixed-capacity scratch buffers once for reuse across glyphs.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pts: Vec::with_capacity(512),
            c_ranges: Vec::with_capacity(32),
            vsegs: Vec::with_capacity(64),
            hsegs: Vec::with_capacity(64),
            c_area: Vec::with_capacity(32),
            c_perim: Vec::with_capacity(32),
            c_bbox: Vec::with_capacity(32),
            vw_samples: Vec::with_capacity(64),
            hw_samples: Vec::with_capacity(64),
            overflow_pts: false,
            overflow_contours: false,
            overflow_segs: false,
        }
    }

    fn clear(&mut self) {
        self.pts.clear();
        self.c_ranges.clear();
        self.vsegs.clear();
        self.hsegs.clear();
        self.c_area.clear();
        self.c_perim.clear();
        self.c_bbox.clear();
        self.vw_samples.clear();
        self.hw_samples.clear();
        self.overflow_pts = false;
        self.overflow_contours = false;
        self.overflow_segs = false;
    }

    fn flat_push(&mut self, c_start: usize, x: f64, y: f64) {
        if self.overflow_pts || self.overflow_contours {
            return;
        }
        if self.pts.len() >= PGOC_MAX_FLAT_PTS {
            self.overflow_pts = true;
            return;
        }
        if self.pts.len() > c_start {
            let (px, py) = self.pts[self.pts.len() - 1];
            if (px - x).abs() < 1e-6 && (py - y).abs() < 1e-6 {
                return;
            }
        }
        self.pts.push((x, y));
    }

    fn flat_quad(&mut self, c_start: usize, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), tol: f64, depth: u8) {
        if self.overflow_pts || self.overflow_contours {
            return;
        }
        let mx = 0.25 * p0.0 + 0.5 * p1.0 + 0.25 * p2.0;
        let my = 0.25 * p0.1 + 0.5 * p1.1 + 0.25 * p2.1;
        let lx = 0.5 * (p0.0 + p2.0);
        let ly = 0.5 * (p0.1 + p2.1);
        if depth >= 7 || (mx - lx).hypot(my - ly) <= tol {
            self.flat_push(c_start, p2.0, p2.1);
            return;
        }
        let q0 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let q1 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
        let m = (mx, my);
        self.flat_quad(c_start, p0, q0, m, tol, depth + 1);
        self.flat_quad(c_start, m, q1, p2, tol, depth + 1);
    }

    #[allow(clippy::too_many_arguments)]
    fn flat_cubic(
        &mut self,
        c_start: usize,
        p0: (f64, f64),
        p1: (f64, f64),
        p2: (f64, f64),
        p3: (f64, f64),
        tol: f64,
        depth: u8,
    ) {
        if self.overflow_pts || self.overflow_contours {
            return;
        }
        let dx = p3.0 - p0.0;
        let dy = p3.1 - p0.1;
        let len = dx.hypot(dy);
        let (d1, d2) = if len < 1e-6 {
            ((p1.0 - p0.0).hypot(p1.1 - p0.1), (p2.0 - p0.0).hypot(p2.1 - p0.1))
        } else {
            (
                ((p1.0 - p0.0) * dy - (p1.1 - p0.1) * dx).abs() / len,
                ((p2.0 - p0.0) * dy - (p2.1 - p0.1) * dx).abs() / len,
            )
        };
        if depth >= 7 || d1.max(d2) <= tol {
            self.flat_push(c_start, p3.0, p3.1);
            return;
        }
        let p01 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let p12 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
        let p23 = (0.5 * (p2.0 + p3.0), 0.5 * (p2.1 + p3.1));
        let p012 = (0.5 * (p01.0 + p12.0), 0.5 * (p01.1 + p12.1));
        let p123 = (0.5 * (p12.0 + p23.0), 0.5 * (p12.1 + p23.1));
        let p0123 = (0.5 * (p012.0 + p123.0), 0.5 * (p012.1 + p123.1));
        self.flat_cubic(c_start, p0, p01, p012, p0123, tol, depth + 1);
        self.flat_cubic(c_start, p0123, p123, p23, p3, tol, depth + 1);
    }
}

fn check_coord(x: f32, y: f32) -> Result<(f64, f64), PgocError> {
    let xd = f64::from(x);
    let yd = f64::from(y);
    if !xd.is_finite() || !yd.is_finite() || xd.abs() > PGOC_MAX_COORD_PX || yd.abs() > PGOC_MAX_COORD_PX {
        return Err(PgocError::InvalidOutline("non-finite or out-of-range coordinate"));
    }
    Ok((xd, yd))
}

#[derive(Debug, Default, Clone, Copy)]
struct OutlineStats {
    w_x: f64,
    w_y: f64,
    w_hyd: f64,
    c_eff: f64,
    f_grid: f64,
    degenerate: bool,
    scratch_overflow: bool,
    fallback_hydraulic: bool,
}

fn analyze_contours(
    contours: &[Vec<ContourCmd>],
    compute_hv_pairs: bool,
    sc: &mut PgocScratch,
) -> Result<OutlineStats, PgocError> {
    sc.clear();
    let mut st = OutlineStats {
        w_x: 1.5,
        w_y: 1.5,
        w_hyd: 1.5,
        c_eff: 100.0,
        ..OutlineStats::default()
    };

    const FLAT_TOL: f64 = 0.15;

    for contour in contours {
        if contour.is_empty() {
            continue;
        }
        if sc.c_ranges.len() >= PGOC_MAX_CONTOURS {
            sc.overflow_contours = true;
            break;
        }
        let c_start = sc.pts.len();
        let mut cur = (0.0f64, 0.0f64);
        let mut started = false;

        for &cmd in contour {
            match cmd {
                ContourCmd::MoveTo(x, y) => {
                    let p = check_coord(x, y)?;
                    cur = p;
                    started = true;
                    sc.flat_push(c_start, p.0, p.1);
                }
                ContourCmd::LineTo(x, y) => {
                    let p = check_coord(x, y)?;
                    if started {
                        cur = p;
                        sc.flat_push(c_start, p.0, p.1);
                    }
                }
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    let p1 = check_coord(cx, cy)?;
                    let p2 = check_coord(x, y)?;
                    if started {
                        sc.flat_quad(c_start, cur, p1, p2, FLAT_TOL, 0);
                        cur = p2;
                    }
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    let p1 = check_coord(c1x, c1y)?;
                    let p2 = check_coord(c2x, c2y)?;
                    let p3 = check_coord(x, y)?;
                    if started {
                        sc.flat_cubic(c_start, cur, p1, p2, p3, FLAT_TOL, 0);
                        cur = p3;
                    }
                }
                ContourCmd::Close => {}
            }
            if sc.overflow_pts || sc.overflow_contours {
                break;
            }
        }
        if sc.overflow_pts || sc.overflow_contours {
            break;
        }
        if started && sc.pts.len() > c_start {
            sc.c_ranges.push((c_start, sc.pts.len()));
        }
    }

    if sc.overflow_pts || sc.overflow_contours {
        st.scratch_overflow = true;
        return Ok(st);
    }

    if sc.c_ranges.is_empty() || sc.pts.len() < 3 {
        st.degenerate = true;
        return Ok(st);
    }

    let mut total_signed_area = 0.0f64;
    let mut total_perim = 0.0f64;
    let mut gx0 = 1e12f64;
    let mut gy0 = 1e12f64;
    let mut gx1 = -1e12f64;
    let mut gy1 = -1e12f64;
    let mut grid_aligned_len = 0.0f64;
    let mut total_edge_len = 0.0f64;

    for ci in 0..sc.c_ranges.len() {
        let (s, e) = sc.c_ranges[ci];
        let n = e - s;
        if n < 2 {
            sc.c_area.push(0.0);
            sc.c_perim.push(0.0);
            sc.c_bbox.push((0.0, 0.0, 0.0, 0.0));
            continue;
        }
        let mut a = 0.0f64;
        let mut p = 0.0f64;
        let mut mx0 = 1e12f64;
        let mut my0 = 1e12f64;
        let mut mx1 = -1e12f64;
        let mut my1 = -1e12f64;

        for k in 0..n {
            let p0 = sc.pts[s + k];
            let p1 = sc.pts[s + ((k + 1) % n)];
            a += p0.0 * p1.1 - p1.0 * p0.1;
            let dx = p1.0 - p0.0;
            let dy = p1.1 - p0.1;
            let len = dx.hypot(dy);
            p += len;
            total_edge_len += len;

            mx0 = mx0.min(p0.0);
            mx1 = mx1.max(p0.0);
            my0 = my0.min(p0.1);
            my1 = my1.max(p0.1);

            if len >= 0.40 {
                if dx.abs() < 0.06 * len {
                    if (p0.0 - p0.0.round()).abs() < 1.0 / 32.0 {
                        grid_aligned_len += len;
                    }
                    if compute_hv_pairs {
                        if sc.vsegs.len() < PGOC_MAX_SEGS {
                            sc.vsegs.push(Seg {
                                coord: 0.5 * (p0.0 + p1.0),
                                lo: p0.1.min(p1.1),
                                hi: p0.1.max(p1.1),
                                dir: if dy > 0.0 { 1 } else { -1 },
                            });
                        } else {
                            sc.overflow_segs = true;
                        }
                    }
                } else if dy.abs() < 0.06 * len {
                    if (p0.1 - p0.1.round()).abs() < 1.0 / 32.0 {
                        grid_aligned_len += len;
                    }
                    if compute_hv_pairs {
                        if sc.hsegs.len() < PGOC_MAX_SEGS {
                            sc.hsegs.push(Seg {
                                coord: 0.5 * (p0.1 + p1.1),
                                lo: p0.0.min(p1.0),
                                hi: p0.0.max(p1.0),
                                dir: if dx > 0.0 { 1 } else { -1 },
                            });
                        } else {
                            sc.overflow_segs = true;
                        }
                    }
                }
            }
        }

        let area_c = 0.5 * a;
        sc.c_area.push(area_c);
        sc.c_perim.push(p);
        sc.c_bbox.push((mx0, my0, mx1, my1));
        gx0 = gx0.min(mx0);
        gx1 = gx1.max(mx1);
        gy0 = gy0.min(my0);
        gy1 = gy1.max(my1);
        total_signed_area += area_c;
        total_perim += p;
    }

    let abs_area = total_signed_area.abs();
    if abs_area < 1e-4 || total_perim < 1e-4 || gx1 <= gx0 || gy1 <= gy0 {
        st.degenerate = true;
        return Ok(st);
    }

    let bbox_w = gx1 - gx0;
    let bbox_h = gy1 - gy0;
    st.f_grid = if total_edge_len > 1e-6 {
        grid_aligned_len / total_edge_len
    } else {
        0.0
    };
    st.w_hyd = 2.0 * abs_area / total_perim;
    let main_sign = if total_signed_area >= 0.0 { 1.0 } else { -1.0 };

    let mut min_hole = 100.0f64;
    for ci in 0..sc.c_area.len() {
        if sc.c_area[ci] * main_sign < -0.02 && sc.c_perim[ci] > 1e-3 {
            let (x0, y0, x1, y1) = sc.c_bbox[ci];
            let hw = x1 - x0;
            let hh = y1 - y0;
            let hd = 4.0 * sc.c_area[ci].abs() / sc.c_perim[ci];
            let cl = hw.min(hh).min(hd);
            if cl > 0.05 && cl < min_hole {
                min_hole = cl;
            }
        }
    }

    let mut c_fill = 100.0f64;
    if sc.c_ranges.len() >= 3 && bbox_w > 1.0 && bbox_h > 1.0 {
        let white_area = (bbox_w * bbox_h - abs_area).max(0.0);
        c_fill = (2.0 * white_area / total_perim).max(0.25);
    }
    st.c_eff = min_hole.min(c_fill);

    if !compute_hv_pairs || sc.overflow_segs {
        st.w_x = st.w_hyd;
        st.w_y = st.w_hyd;
        if compute_hv_pairs && sc.overflow_segs {
            st.fallback_hydraulic = true;
        }
        return Ok(st);
    }

    for i in 0..sc.vsegs.len() {
        let si = sc.vsegs[i];
        let mut best_d = 1e9f64;
        let in_dir = -main_sign * f64::from(si.dir);
        for (j, &sj) in sc.vsegs.iter().enumerate() {
            if i == j || si.dir == sj.dir {
                continue;
            }
            let ov = si.hi.min(sj.hi) - si.lo.max(sj.lo);
            if ov <= 0.25 {
                continue;
            }
            let diff = sj.coord - si.coord;
            if diff * in_dir > 0.15 && diff.abs() < best_d {
                best_d = diff.abs();
            }
        }
        if best_d < 1e8 && best_d < 0.65 * bbox_w.max(1.0) {
            sc.vw_samples.push(best_d);
        }
    }

    for i in 0..sc.hsegs.len() {
        let si = sc.hsegs[i];
        let mut best_d = 1e9f64;
        let in_dir = main_sign * f64::from(si.dir);
        for (j, &sj) in sc.hsegs.iter().enumerate() {
            if i == j || si.dir == sj.dir {
                continue;
            }
            let ov = si.hi.min(sj.hi) - si.lo.max(sj.lo);
            if ov <= 0.25 {
                continue;
            }
            let diff = sj.coord - si.coord;
            if diff * in_dir > 0.15 && diff.abs() < best_d {
                best_d = diff.abs();
            }
        }
        if best_d < 1e8 && best_d < 0.65 * bbox_h.max(1.0) {
            sc.hw_samples.push(best_d);
        }
    }

    if sc.vw_samples.len() >= 2 {
        sc.vw_samples.sort_by(f64::total_cmp);
        st.w_x = sc.vw_samples[sc.vw_samples.len() / 2];
    } else {
        st.w_x = st.w_hyd;
    }

    if sc.hw_samples.len() >= 2 {
        sc.hw_samples.sort_by(f64::total_cmp);
        st.w_y = sc.hw_samples[sc.hw_samples.len() / 2];
    } else {
        st.w_y = st.w_hyd;
    }

    Ok(st)
}

fn delta_opt(w_px: f64, p: &PgocParams) -> f64 {
    if p.strength <= 0.0 || !w_px.is_finite() || w_px <= 1e-4 {
        return 0.0;
    }
    let r = w_px / p.w0_px;
    let thin_ramp = 1.0 - (-(w_px * w_px) / (p.w_min_px * p.w_min_px)).exp();
    let mut raw = p.strength * (p.delta_max_px / (1.0 + r * r)) * thin_ramp;
    let rel_cap = p.strength * p.rho_thin * w_px;
    if rel_cap > 1e-6 {
        raw = rel_cap * (raw / rel_cap).tanh();
    }
    if raw.is_finite() && raw > 0.0 { raw } else { 0.0 }
}

/// Measure the pixel-grid alignment fraction `f_grid` (`0.0..=1.0`) of a scaled outline.
pub fn measure_contours_grid_fraction(
    contours: &[Vec<ContourCmd>],
    scratch: &mut PgocScratch,
) -> Result<f64, PgocError> {
    let st = analyze_contours(contours, false, scratch)?;
    if st.scratch_overflow || st.degenerate {
        return Ok(0.0);
    }
    Ok(st.f_grid)
}

/// Compute optical compensation `(dx_px, dy_px)` for scaled glyph contours without modifying them.
pub fn compute_pgoc_result(
    contours: &[Vec<ContourCmd>],
    params: &PgocParams,
    scratch: &mut PgocScratch,
) -> Result<PgocResult, PgocError> {
    params.validate()?;

    if contours.is_empty() {
        return Ok(PgocResult {
            bypassed: true,
            ..PgocResult::default()
        });
    }

    if params.mode == PgocMode::Off
        || params.strength <= 0.0
        || params.force_bypass
        || params.pixel_grid_bypass
    {
        return Ok(PgocResult {
            bypassed: params.force_bypass || params.pixel_grid_bypass,
            ..PgocResult::default()
        });
    }

    let st = analyze_contours(contours, params.mode == PgocMode::Pgoc, scratch)?;
    if st.scratch_overflow || st.degenerate {
        return Ok(PgocResult {
            bypassed: true,
            scratch_overflow: st.scratch_overflow,
            ..PgocResult::default()
        });
    }

    let (dx_raw, dy_raw) = if params.mode == PgocMode::Hydraulic || st.fallback_hydraulic {
        let d = delta_opt(st.w_hyd, params);
        (d, d)
    } else {
        let dx = delta_opt(st.w_x, params);
        let mut dy = delta_opt(st.w_y, params);
        if st.w_x > 1e-3 && st.w_y > 1e-3 {
            let dom = delta_opt(st.w_x.max(st.w_y), params);
            let ratio = (st.w_y / st.w_x).clamp(0.35, 1.15);
            let y_cap = dx.max(dom) * ratio;
            if dy > y_cap {
                dy = y_cap;
            }
        }
        (dx, dy)
    };

    let c_cap = params.beta_clear * st.c_eff;
    let dx_edge = if c_cap > 1e-4 {
        c_cap * (dx_raw / c_cap).tanh()
    } else {
        0.0
    };
    let dy_edge = if c_cap > 1e-4 {
        c_cap * (dy_raw / c_cap).tanh()
    } else {
        0.0
    };

    // Match FreeType 26.6 quantization (1/64 px steps) for cross-engine consistency.
    let dx_px = (2.0 * dx_edge * 64.0).round() / 64.0;
    let dy_px = (2.0 * dy_edge * 64.0).round() / 64.0;

    Ok(PgocResult {
        dx_px,
        dy_px,
        w_x: st.w_x,
        w_y: st.w_y,
        w_hyd: st.w_hyd,
        c_eff: st.c_eff,
        f_grid: st.f_grid,
        bypassed: false,
        scratch_overflow: false,
        fallback_hydraulic: st.fallback_hydraulic,
    })
}

/// Apply centered PGOC / Hydraulic optical compensation to a set of contours.
pub fn compensate_contours(
    contours: &[Vec<ContourCmd>],
    params: &PgocParams,
    scratch: &mut PgocScratch,
) -> Result<(Vec<Vec<ContourCmd>>, PgocResult), PgocError> {
    let res = compute_pgoc_result(contours, params, scratch)?;
    if res.bypassed || (res.dx_px <= 0.0 && res.dy_px <= 0.0) {
        return Ok((contours.to_vec(), res));
    }
    let emb = embolden_contours(
        contours,
        StemDarkening {
            sx: res.dx_px as f32,
            sy: res.dy_px as f32,
        },
    );
    Ok((emb, res))
}

#[cfg(feature = "skrifa")]
mod skrifa_pgoc {
    use skrifa::instance::{LocationRef, NormalizedCoord, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::{FontRef, MetadataProvider};

    use super::{
        PgocError, PgocParams, PgocResult, PgocScratch, compensate_contours,
        measure_contours_grid_fraction,
    };
    use crate::darken::ContourCmd;

    /// Collect contours from a `skrifa::outline::OutlineGlyph` into a `Vec<Vec<ContourCmd>>`.
    #[derive(Debug, Default)]
    struct CollectPen {
        contours: Vec<Vec<ContourCmd>>,
        current: Vec<ContourCmd>,
    }

    impl CollectPen {
        fn finish(mut self) -> Vec<Vec<ContourCmd>> {
            if !self.current.is_empty() {
                self.contours.push(core::mem::take(&mut self.current));
            }
            self.contours
        }
    }

    impl OutlinePen for CollectPen {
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

    /// Face/strike-level pixel-grid detector matching FreeType's `ft_oc_is_strike_pixel_grid`.
    ///
    /// Samples representative unhinted outlines at `ppem` and returns `(is_pixel_grid, mean_f_grid)`.
    /// Cache this result per `(font, ppem, coords)` strike so single rectangular glyphs in ordinary
    /// typefaces never toggle compensation off mid-word.
    #[must_use]
    pub fn detect_face_pixel_grid(
        font: &FontRef<'_>,
        ppem: f32,
        coords: &[NormalizedCoord],
        scratch: &mut PgocScratch,
    ) -> (bool, f64) {
        if !ppem.is_finite() || ppem <= 0.0 || ppem > 4096.0 {
            return (false, 0.0);
        }
        const PROBES: [char; 14] = [
            'H', 'E', 'F', 'L', 'T', 'I', 'O', 'a', 'e', 'n', 'o', 'm', '0', '8',
        ];
        let charmap = font.charmap();
        let outlines = font.outline_glyphs();
        let size = Size::new(ppem);
        let loc = LocationRef::new(coords);

        let mut sum_f = 0.0f64;
        let mut counted = 0usize;

        for ch in PROBES {
            let Some(gid) = charmap.map(ch) else {
                continue;
            };
            let Some(og) = outlines.get(gid) else {
                continue;
            };
            let mut pen = CollectPen::default();
            if og.draw(DrawSettings::unhinted(size, loc), &mut pen).is_err() {
                continue;
            }
            let contours = pen.finish();
            if let Ok(fg) = measure_contours_grid_fraction(&contours, scratch) {
                sum_f += fg;
                counted += 1;
            }
        }

        if counted < 3 {
            return (false, 0.0);
        }
        let mean_f = sum_f / counted as f64;
        (mean_f >= 0.85, mean_f)
    }

    /// Drop-in [`OutlinePen`] adapter applying foreground-agnostic PGOC or Hydraulic optical
    /// compensation before replaying the compensated outline into `inner`.
    ///
    /// Hinting-orthogonal: works identically with `DrawSettings::unhinted(...)` and
    /// `DrawSettings::hinted(...)`.
    #[derive(Debug)]
    pub struct PgocPen<'a, P: OutlinePen> {
        inner: P,
        params: PgocParams,
        scratch: &'a mut PgocScratch,
        contours: Vec<Vec<ContourCmd>>,
        current: Vec<ContourCmd>,
    }

    impl<'a, P: OutlinePen> PgocPen<'a, P> {
        /// Create a new [`PgocPen`] wrapping `inner` and borrowing a reusable [`PgocScratch`].
        #[must_use]
        pub fn new(inner: P, params: PgocParams, scratch: &'a mut PgocScratch) -> Self {
            Self {
                inner,
                params,
                scratch,
                contours: Vec::new(),
                current: Vec::new(),
            }
        }

        /// Finalize outline collection, apply validated PGOC/Hydraulic compensation, and replay
        /// the resulting outline into `inner`.
        ///
        /// On invalid parameters or corrupted coordinates, returns `Err(PgocError)` without
        /// emitting half-mutated commands into `inner`.
        pub fn finish(mut self) -> Result<(P, PgocResult), PgocError> {
            if !self.current.is_empty() {
                self.contours.push(core::mem::take(&mut self.current));
            }
            let (out_contours, res) =
                compensate_contours(&self.contours, &self.params, self.scratch)?;
            for contour in out_contours {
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
            Ok((self.inner, res))
        }
    }

    impl<P: OutlinePen> OutlinePen for PgocPen<'_, P> {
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
}

#[cfg(feature = "skrifa")]
pub use skrifa_pgoc::{PgocPen, detect_face_pixel_grid};
