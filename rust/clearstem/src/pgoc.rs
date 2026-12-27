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
//! - **Zero steady-state allocations** in [`PgocPen`] and [`detect_face_pixel_grid`] via caller-reusable
//!   [`PgocScratch`] (which owns reusable flat outline, analysis, and emboldening buffers).
//!   Note: the slice-returning convenience function [`compensate_contours`] allocates its returned
//!   `Vec<Vec<ContourCmd>>`; prefer [`PgocPen`] or [`compensate_in_scratch`] for allocation-free hot loops.
//! - **Hardened overflow & validation**: explicit parameter bounds, finite-coordinate guards,
//!   safe no-op on point/contour scratch overflow, and graceful hydraulic fallback on segment overflow.

use core::fmt;

use crate::darken::{ContourCmd, signed_area};

/// Maximum flattened vertices held in [`PgocScratch`] before triggering safe no-op.
pub const PGOC_MAX_FLAT_PTS: usize = 4096;
/// Maximum contours held in [`PgocScratch`] before triggering safe no-op.
pub const PGOC_MAX_CONTOURS: usize = 256;
/// Maximum vertical or horizontal segments tracked per glyph before falling back to hydraulic width.
pub const PGOC_MAX_SEGS: usize = 128;
/// Maximum absolute coordinate magnitude (pixels) accepted before rejecting an outline.
pub const PGOC_MAX_COORD_PX: f64 = 8_000_000.0;

/// Promising experimentally selected operating point for stock sRGB compositing (`pgoc:0.35`).
///
/// Treated explicitly as an experimental candidate, **not** a universally validated optimum.
pub const PGOC_WEAK_SRGB_CANDIDATE_STRENGTH: f64 = 0.35;

/// Canonical unified automatic transition width (`auto` mode; matches FreeType `140902` in 16.16).
pub const PGOC_AUTO_W0_PX: f64 = 2.15;
/// Canonical unified automatic per-edge offset ceiling (`auto` mode; matches FreeType `6226` in 16.16).
pub const PGOC_AUTO_DELTA_MAX_PX: f64 = 0.095;
/// Canonical unified automatic thin-stem ramp scale (`auto` mode; matches FreeType `36045` in 16.16).
pub const PGOC_AUTO_W_MIN_PX: f64 = 0.55;
/// Canonical unified automatic proportional thin-stem cap (`auto` mode; matches FreeType `7209` in 16.16).
pub const PGOC_AUTO_RHO_THIN: f64 = 0.11;
/// Canonical unified automatic counter/aperture clearance cap (`auto` mode; matches FreeType `8520` in 16.16).
pub const PGOC_AUTO_BETA_CLEAR: f64 = 0.13;
/// Canonical unified automatic PGOC-gated concave coverage polish weight (`auto` mode; matches FreeType `27525` in 16.16).
pub const PGOC_AUTO_COVERAGE_BETA: f64 = 0.42;
/// Experimental need-aware automatic smoothing Nyquist necessity pivot (`auto_need` mode).
///
/// Governs the continuous C-infinity local necessity curve `N(w) = 1 / (1 + (w / w_n)^4)`
/// across both Stage 1 (per-vertex local stroke thickness) and Stage 2 (phase-invariant
/// local cross-section width in pixel space). No hard ppem or Retina cutoffs.
pub const PGOC_AUTONEED_WN_PX: f64 = 1.60;

/// Optical compensation algorithm selection.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PgocMode {
    /// No outline modification (default).
    #[default]
    Off,
    /// Full PGOC: anisotropic H/V stem pairing + hydraulic fallback + clearance cap (geometry-only).
    Pgoc,
    /// Simpler comparison model: isotropic hydraulic width `2|A|/P` + clearance cap.
    Hydraulic,
    /// Frozen unified automatic Font Smoothing: PGOC v2 geometry authority (open-aperture clearance,
    /// per-contour detached-dot attenuation, large-size taper) + PGOC-gated strictly
    /// support-preserving local coverage polish.
    Auto,
    /// Experimental need-aware automatic Font Smoothing: replaces uniform glyph-wide
    /// expansion and global thickness authority with a continuous local necessity function
    /// `N(w_local) = 1 / (1 + (w_local / w_n)^4)` driven by per-vertex local stroke width
    /// and local clearance in Stage 1, plus phase-invariant 4-orientation local cross-section
    /// width gating in Stage 2. Naturally fades to near-zero on well-resolved thick stems
    /// while preserving delicate hairlines and thin weights at any scale (1x, 2x, 3x).
    AutoNeed,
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
    /// PGOC-gated strictly support-preserving local coverage polish weight (`0.0..=1.0`, `0.42` in `Auto`).
    pub coverage_beta: f64,
    /// Optional rasterization ppem for `Auto` smooth large-size taper (`32..56 ppem`; `0.0` disables taper).
    pub ppem: f64,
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
        let is_auto = mode == PgocMode::Auto;
        let is_need = mode == PgocMode::AutoNeed;
        Self {
            mode,
            strength: s,
            w0_px: if is_need {
                PGOC_AUTONEED_WN_PX
            } else if is_auto {
                PGOC_AUTO_W0_PX
            } else {
                1.80
            },
            delta_max_px: if is_auto || is_need { PGOC_AUTO_DELTA_MAX_PX } else { 0.16 },
            w_min_px: if is_auto || is_need { PGOC_AUTO_W_MIN_PX } else { 0.55 },
            rho_thin: if is_auto || is_need { PGOC_AUTO_RHO_THIN } else { 0.14 },
            beta_clear: if is_auto || is_need { PGOC_AUTO_BETA_CLEAR } else { 0.16 },
            coverage_beta: if is_auto || is_need { PGOC_AUTO_COVERAGE_BETA } else { 0.0 },
            ppem: 0.0,
            force_bypass: false,
            pixel_grid_bypass: false,
        }
    }

    /// Unified automatic stock-sRGB Font Smoothing matching FreeType `smooth:optical-compensation=auto`.
    #[must_use]
    pub fn auto() -> Self {
        Self::auto_scaled(1.0)
    }

    /// Unified automatic smoothing with an optional advanced strength multiplier in `0.0..=2.0`.
    #[must_use]
    pub fn auto_scaled(scale: f64) -> Self {
        Self::new(PgocMode::Auto, scale)
    }

    /// Experimental need-aware automatic Font Smoothing (`PgocMode::AutoNeed`).
    #[must_use]
    pub fn auto_need() -> Self {
        Self::auto_need_scaled(1.0)
    }

    /// Experimental need-aware automatic smoothing with an optional strength multiplier in `0.0..=2.0`.
    #[must_use]
    pub fn auto_need_scaled(scale: f64) -> Self {
        Self::new(PgocMode::AutoNeed, scale)
    }

    /// Attach rasterization ppem to enable smooth `32..56 ppem` display taper and `>= 56 ppem` early exit.
    #[must_use]
    pub fn with_ppem(mut self, ppem: f64) -> Self {
        self.ppem = if ppem.is_finite() && ppem > 0.0 {
            ppem
        } else {
            0.0
        };
        self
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
        if !self.coverage_beta.is_finite() || !(0.0..=1.0).contains(&self.coverage_beta) {
            return Err(PgocError::InvalidParam("coverage_beta must be finite in [0.0, 1.0]"));
        }
        if !self.ppem.is_finite() || self.ppem < 0.0 {
            return Err(PgocError::InvalidParam("ppem must be finite and >= 0.0"));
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
    /// PGOC-derived local coverage polish authority (`0..=255`; non-zero only in `PgocMode::Auto`).
    pub coverage_auth: u8,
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

/// Caller-owned reusable workspace eliminating steady-state heap allocations across glyph
/// collection, geometry analysis, and miter-bisector emboldening.
#[derive(Debug, Clone)]
pub struct PgocScratch {
    // Reusable input/output flat outline storage
    in_cmds: Vec<ContourCmd>,
    in_contours: Vec<(usize, usize)>,
    out_cmds: Vec<ContourCmd>,
    // Reusable embolden scratch
    emb_pts: Vec<(f32, f32)>,
    emb_on_curve: Vec<bool>,
    emb_pt_ranges: Vec<(usize, usize)>,
    emb_shifted: Vec<(f32, f32)>,
    emb_deltas: Vec<f32>,
    emb_deltas_tmp: Vec<f32>,
    // Reusable geometry analysis workspace
    pts: Vec<(f64, f64)>,
    c_ranges: Vec<(usize, usize)>,
    vsegs: Vec<Seg>,
    hsegs: Vec<Seg>,
    c_area: Vec<f64>,
    c_perim: Vec<f64>,
    c_bbox: Vec<(f64, f64, f64, f64)>,
    c_scale: Vec<f32>,
    vw_samples: Vec<f64>,
    hw_samples: Vec<f64>,
    polish_row_prev: Vec<u8>,
    polish_row_cur: Vec<u8>,
    polish_snapshot: Vec<u8>,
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
    /// Pre-allocate reusable outline, analysis, and emboldening buffers once for steady-state reuse.
    #[must_use]
    pub fn new() -> Self {
        Self {
            in_cmds: Vec::with_capacity(256),
            in_contours: Vec::with_capacity(32),
            out_cmds: Vec::with_capacity(256),
            emb_pts: Vec::with_capacity(512),
            emb_on_curve: Vec::with_capacity(512),
            emb_pt_ranges: Vec::with_capacity(32),
            emb_shifted: Vec::with_capacity(256),
            emb_deltas: Vec::with_capacity(256),
            emb_deltas_tmp: Vec::with_capacity(256),
            pts: Vec::with_capacity(512),
            c_ranges: Vec::with_capacity(32),
            vsegs: Vec::with_capacity(64),
            hsegs: Vec::with_capacity(64),
            c_area: Vec::with_capacity(32),
            c_perim: Vec::with_capacity(32),
            c_bbox: Vec::with_capacity(32),
            c_scale: Vec::with_capacity(32),
            vw_samples: Vec::with_capacity(64),
            hw_samples: Vec::with_capacity(64),
            polish_row_prev: Vec::with_capacity(256),
            polish_row_cur: Vec::with_capacity(256),
            polish_snapshot: Vec::with_capacity(2048),
            overflow_pts: false,
            overflow_contours: false,
            overflow_segs: false,
        }
    }

    fn clear_input(&mut self) {
        self.in_cmds.clear();
        self.in_contours.clear();
    }

    fn clear_analysis(&mut self) {
        self.pts.clear();
        self.c_ranges.clear();
        self.vsegs.clear();
        self.hsegs.clear();
        self.c_area.clear();
        self.c_perim.clear();
        self.c_bbox.clear();
        self.c_scale.clear();
        self.vw_samples.clear();
        self.hw_samples.clear();
        self.overflow_pts = false;
        self.overflow_contours = false;
        self.overflow_segs = false;
    }

    /// Borrow the flat compensated output commands produced by [`compensate_in_scratch`].
    #[must_use]
    pub fn output_commands(&self) -> &[ContourCmd] {
        &self.out_cmds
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

    fn flat_quad(
        &mut self,
        c_start: usize,
        p0: (f64, f64),
        p1: (f64, f64),
        p2: (f64, f64),
        tol: f64,
        depth: u8,
    ) {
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

    fn load_slice_contours(&mut self, contours: &[Vec<ContourCmd>]) {
        self.clear_input();
        for c in contours {
            if c.is_empty() {
                continue;
            }
            let start = self.in_cmds.len();
            self.in_cmds.extend_from_slice(c);
            self.in_contours.push((start, self.in_cmds.len()));
        }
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

#[inline]
fn normalize_f32(dx: f32, dy: f32) -> Option<(f32, f32)> {
    let len = dx.hypot(dy);
    if len > 1e-6 {
        Some((dx / len, dy / len))
    } else {
        None
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct OutlineStats {
    w_x: f64,
    w_y: f64,
    w_x_min: f64,
    w_y_min: f64,
    w_hyd: f64,
    c_eff: f64,
    c_eff_x: f64,
    c_eff_y: f64,
    f_grid: f64,
    degenerate: bool,
    scratch_overflow: bool,
    fallback_hydraulic: bool,
}

fn analyze_scratch_input(
    compute_hv_pairs: bool,
    unified_auto: bool,
    sc: &mut PgocScratch,
) -> Result<OutlineStats, PgocError> {
    sc.clear_analysis();
    let mut st = OutlineStats {
        w_x: 1.5,
        w_y: 1.5,
        w_x_min: 1.5,
        w_y_min: 1.5,
        w_hyd: 1.5,
        c_eff: 100.0,
        c_eff_x: 100.0,
        c_eff_y: 100.0,
        ..OutlineStats::default()
    };

    const FLAT_TOL: f64 = 0.15;
    let n_in_contours = sc.in_contours.len();

    for ci in 0..n_in_contours {
        let (cmd_s, cmd_e) = sc.in_contours[ci];
        if cmd_s == cmd_e {
            continue;
        }
        if sc.c_ranges.len() >= PGOC_MAX_CONTOURS {
            sc.overflow_contours = true;
            break;
        }
        let c_start = sc.pts.len();
        let mut cur = (0.0f64, 0.0f64);
        let mut started = false;

        for idx in cmd_s..cmd_e {
            let cmd = sc.in_cmds[idx];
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

            let seg_min_len = if unified_auto { 0.35 } else { 0.40 };
            if len >= seg_min_len {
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
    let mut max_pos_area = 0.0f64;
    for ci in 0..sc.c_area.len() {
        if sc.c_area[ci] * main_sign > 0.0 {
            max_pos_area = max_pos_area.max(sc.c_area[ci].abs());
        } else if sc.c_area[ci] * main_sign < -0.02 && sc.c_perim[ci] > 1e-3 {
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

    // Per-contour detached-dot / diacritic attenuation factors for `Auto`.
    let n_contours = sc.c_area.len();
    for ci in 0..n_contours {
        let mut cs = 1.0f64;
        if unified_auto && sc.c_area[ci] * main_sign > 0.0 {
            let (x0, y0, x1, y1) = sc.c_bbox[ci];
            let cw = x1 - x0;
            let ch = y1 - y0;
            let ca = sc.c_area[ci].abs();
            let cdim = cw.max(ch);
            if n_contours >= 2 && max_pos_area > 1e-4 && (ca < 0.14 * max_pos_area || cdim < 2.2) {
                cs = (cdim / 3.0).clamp(0.20, 0.45);
            } else if n_contours == 1 && cdim < 2.0 {
                cs = (cdim / 2.5).clamp(0.25, 0.65);
            }
        }
        sc.c_scale.push(cs as f32);
    }

    let mut c_fill = 100.0f64;
    if sc.c_ranges.len() >= 3 && bbox_w > 1.0 && bbox_h > 1.0 {
        let white_area = (bbox_w * bbox_h - abs_area).max(0.0);
        c_fill = (2.0 * white_area / total_perim).max(0.25);
    }
    st.c_eff = min_hole.min(c_fill);
    st.c_eff_x = st.c_eff;
    st.c_eff_y = st.c_eff;

    if !compute_hv_pairs || sc.overflow_segs {
        st.w_x = st.w_hyd;
        st.w_y = st.w_hyd;
        st.w_x_min = st.w_hyd;
        st.w_y_min = st.w_hyd;
        if compute_hv_pairs && sc.overflow_segs {
            st.fallback_hydraulic = true;
        }
        return Ok(st);
    }

    let ov_v_min = if unified_auto { (0.10 * bbox_h).max(0.25) } else { 0.25 };
    let ov_h_min = if unified_auto { (0.10 * bbox_w).max(0.25) } else { 0.25 };
    let mut min_gap_x = 100.0f64;
    let mut min_gap_y = 100.0f64;

    for i in 0..sc.vsegs.len() {
        let si = sc.vsegs[i];
        let mut best_in = 1e9f64;
        let mut best_out = 1e9f64;
        let in_dir = -main_sign * f64::from(si.dir);
        for (j, &sj) in sc.vsegs.iter().enumerate() {
            if i == j || si.dir == sj.dir {
                continue;
            }
            let ov = si.hi.min(sj.hi) - si.lo.max(sj.lo);
            let diff = sj.coord - si.coord;
            let signed = diff * in_dir;
            if signed > 0.15 {
                if ov > ov_v_min && signed < best_in {
                    best_in = signed;
                }
            } else if unified_auto && signed < -0.12 && ov > 0.12 {
                let ad = -signed;
                if ad < best_out {
                    best_out = ad;
                }
            }
        }
        if best_in < 1e8 && best_in < 0.65 * bbox_w.max(1.0) {
            sc.vw_samples.push(best_in);
        }
        if best_out < min_gap_x {
            min_gap_x = best_out;
        }
    }

    for i in 0..sc.hsegs.len() {
        let si = sc.hsegs[i];
        let mut best_in = 1e9f64;
        let mut best_out = 1e9f64;
        let in_dir = main_sign * f64::from(si.dir);
        for (j, &sj) in sc.hsegs.iter().enumerate() {
            if i == j || si.dir == sj.dir {
                continue;
            }
            let ov = si.hi.min(sj.hi) - si.lo.max(sj.lo);
            let diff = sj.coord - si.coord;
            let signed = diff * in_dir;
            if signed > 0.15 {
                if ov > ov_h_min && signed < best_in {
                    best_in = signed;
                }
            } else if unified_auto && signed < -0.12 && ov > 0.12 {
                let ad = -signed;
                if ad < best_out {
                    best_out = ad;
                }
            }
        }
        if best_in < 1e8 && best_in < 0.65 * bbox_h.max(1.0) {
            sc.hw_samples.push(best_in);
        }
        if best_out < min_gap_y {
            min_gap_y = best_out;
        }
    }

    if sc.vw_samples.len() >= 2 {
        sc.vw_samples.sort_by(f64::total_cmp);
        st.w_x = sc.vw_samples[sc.vw_samples.len() / 2];
        st.w_x_min = sc.vw_samples[0];
        if unified_auto && n_contours == 1 && st.w_x < 0.55 * st.w_hyd {
            st.w_x = st.w_hyd;
            st.w_x_min = st.w_hyd;
        }
    } else {
        st.w_x = st.w_hyd;
        st.w_x_min = st.w_hyd;
    }

    if sc.hw_samples.len() >= 2 {
        sc.hw_samples.sort_by(f64::total_cmp);
        st.w_y = sc.hw_samples[sc.hw_samples.len() / 2];
        st.w_y_min = sc.hw_samples[0];
        if unified_auto && n_contours == 1 && st.w_y < 0.55 * st.w_hyd {
            st.w_y = st.w_hyd;
            st.w_y_min = st.w_hyd;
        }
    } else {
        st.w_y = st.w_hyd;
        st.w_y_min = st.w_hyd;
    }

    if unified_auto {
        st.c_eff_x = st.c_eff.min(min_gap_x);
        st.c_eff_y = st.c_eff.min(min_gap_y);
        st.c_eff = st.c_eff_x.min(st.c_eff_y);
    }

    Ok(st)
}

/// Zero-allocation-in-steady-state centered miter-bisector emboldener operating on
/// `sc.in_cmds` / `sc.in_contours` and writing shifted commands into `sc.out_cmds`.
fn embolden_scratch_in_place(sc: &mut PgocScratch, sx: f32, sy: f32, per_contour_scale: bool) {
    sc.out_cmds.clear();
    if (sx <= 0.0 && sy <= 0.0) || sc.in_contours.is_empty() {
        sc.out_cmds.extend_from_slice(&sc.in_cmds);
        return;
    }

    let base_hx = 0.5 * sx;
    let base_hy = 0.5 * sy;

    sc.emb_pts.clear();
    sc.emb_pt_ranges.clear();

    let mut total_area = 0.0f32;
    for &(cmd_s, cmd_e) in &sc.in_contours {
        let p_start = sc.emb_pts.len();
        for &cmd in &sc.in_cmds[cmd_s..cmd_e] {
            match cmd {
                ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => sc.emb_pts.push((x, y)),
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    sc.emb_pts.push((cx, cy));
                    sc.emb_pts.push((x, y));
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    sc.emb_pts.push((c1x, c1y));
                    sc.emb_pts.push((c2x, c2y));
                    sc.emb_pts.push((x, y));
                }
                ContourCmd::Close => {}
            }
        }
        let p_end = sc.emb_pts.len();
        total_area += signed_area(&sc.emb_pts[p_start..p_end]);
        sc.emb_pt_ranges.push((p_start, p_end));
    }

    if total_area.abs() < 1e-5 {
        sc.out_cmds.extend_from_slice(&sc.in_cmds);
        return;
    }
    let sign = if total_area > 0.0 { 1.0f32 } else { -1.0f32 };

    let n_contours = sc.in_contours.len();
    for ci in 0..n_contours {
        let (cmd_s, cmd_e) = sc.in_contours[ci];
        let (p_start, p_end) = sc.emb_pt_ranges[ci];
        let n = p_end - p_start;
        if n < 2 {
            sc.out_cmds.extend_from_slice(&sc.in_cmds[cmd_s..cmd_e]);
            continue;
        }
        let cs = if per_contour_scale {
            sc.c_scale.get(ci).copied().unwrap_or(1.0)
        } else {
            1.0
        };
        let hx = base_hx * cs;
        let hy = base_hy * cs;

        sc.emb_shifted.clear();
        for i in 0..n {
            let cur = sc.emb_pts[p_start + i];
            let mut prev = cur;
            for step in 1..n {
                let p = sc.emb_pts[p_start + ((i + n - step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    prev = p;
                    break;
                }
            }
            let mut next = cur;
            for step in 1..n {
                let p = sc.emb_pts[p_start + ((i + step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    next = p;
                    break;
                }
            }

            let in_dir = normalize_f32(cur.0 - prev.0, cur.1 - prev.1);
            let out_dir = normalize_f32(next.0 - cur.0, next.1 - cur.1);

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
            sc.emb_shifted.push((cur.0 + ox, cur.1 + oy));
        }

        let mut idx = 0usize;
        for ci_cmd in cmd_s..cmd_e {
            let cmd = sc.in_cmds[ci_cmd];
            let new_cmd = match cmd {
                ContourCmd::MoveTo(_, _) => {
                    let (x, y) = sc.emb_shifted[idx];
                    idx += 1;
                    ContourCmd::MoveTo(x, y)
                }
                ContourCmd::LineTo(_, _) => {
                    let (x, y) = sc.emb_shifted[idx];
                    idx += 1;
                    ContourCmd::LineTo(x, y)
                }
                ContourCmd::QuadTo(_, _, _, _) => {
                    let (cx, cy) = sc.emb_shifted[idx];
                    let (x, y) = sc.emb_shifted[idx + 1];
                    idx += 2;
                    ContourCmd::QuadTo(cx, cy, x, y)
                }
                ContourCmd::CurveTo(_, _, _, _, _, _) => {
                    let (c1x, c1y) = sc.emb_shifted[idx];
                    let (c2x, c2y) = sc.emb_shifted[idx + 1];
                    let (x, y) = sc.emb_shifted[idx + 2];
                    idx += 3;
                    ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y)
                }
                ContourCmd::Close => ContourCmd::Close,
            };
            sc.out_cmds.push(new_cmd);
        }
    }
}

/// Continuous C-infinity local stroke enhancement-necessity function `N(w) = 1 / (1 + (w / w_n)^4)`.
///
/// Naturally approaches `1.0` for subpixel and ~1 px delicate strokes (where Nyquist sampling
/// contrast loss and sRGB edge gamma thinning are severe) and smoothly vanishes toward `0.0`
/// for well-resolved multi-pixel strokes without any hardcoded Retina mode or step cutoff.
#[inline]
#[must_use]
pub fn auto_need_local_necessity(w_px: f64, w_n_px: f64) -> f64 {
    if !w_px.is_finite() || w_px <= 0.0 || !w_n_px.is_finite() || w_n_px <= 1e-4 {
        return 0.0;
    }
    let r = w_px / w_n_px;
    let r2 = r * r;
    1.0 / (1.0 + r2 * r2)
}

/// Continuous compositing-behavior scale factor derived from exact physical mid-edge CIE L*
/// shortfall between sRGB alpha blending and physical linear-light compositing.
///
/// - Under linear-light compositing (`linear_blend == true`), sRGB edge gamma error is zero,
///   so only geometric Nyquist stabilization is needed (returns a gentle geometric-only factor).
/// - Under sRGB compositing, white-on-dark (`WoB`) suffers positive luminance shortfall
///   (boosts toward `1.0`), whereas dark-on-light (`BoW`) is already over-darkened by sRGB
///   gamma (smoothly reduces compositing boost while preserving geometric thin-stroke protection).
#[must_use]
pub fn auto_need_compositing_scale(fg_srgb: f64, bg_srgb: f64, linear_blend: bool) -> f64 {
    if linear_blend {
        return 0.35;
    }
    let s2l = |v: f64| {
        let c = v.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let lstar = |y: f64| {
        let yc = y.max(0.0);
        let f = if yc > 0.008856 {
            yc.cbrt()
        } else {
            7.787 * yc + 16.0 / 116.0
        };
        ((116.0 * f - 16.0) / 100.0).clamp(0.0, 1.0)
    };
    let y_fg = s2l(fg_srgb);
    let y_bg = s2l(bg_srgb);
    let l_fg = lstar(y_fg);
    let l_bg = lstar(y_bg);
    let span = (l_fg - l_bg).abs();
    if span < 1e-4 {
        return 0.5;
    }
    let y_srgb_mid = s2l(0.5 * (fg_srgb + bg_srgb));
    let y_lin_mid = 0.5 * (y_fg + y_bg);
    let k_srgb = (lstar(y_srgb_mid) - l_bg).abs() / span;
    let k_lin = (lstar(y_lin_mid) - l_bg).abs() / span;
    // Signed shortfall: positive when sRGB thins the stroke (WoB), negative when sRGB darkens (BoW).
    let shortfall = (k_lin - k_srgb).clamp(-0.30, 0.30);
    // Smooth logistic mapping in [0.22, 1.15]: BoW (~-0.22) -> ~0.28, Neutral (0) -> ~0.68, WoB (+0.22) -> ~1.10.
    let t = (shortfall / 0.22).clamp(-1.5, 1.5);
    let sig = 1.0 / (1.0 + (-2.4 * t).exp());
    0.22 + 0.93 * sig
}

/// Cast a 3-ray fan (`0`, `+12 deg`, `-12 deg`) from `(ox, oy)` along `(rx, ry)` against the
/// flattened outline in `sc.pts` / `sc.c_ranges`.
/// If `inward == true`, matches opposing stroke edges (`dot(ray, edge_out_normal) > 0.20`).
/// If `inward == false`, matches opposite counter/aperture walls (`dot(ray, edge_out_normal) < -0.20`).
#[allow(clippy::too_many_arguments)]
fn cast_local_ray_fan(
    pts: &[(f64, f64)],
    c_ranges: &[(usize, usize)],
    main_sign: f64,
    ox: f64,
    oy: f64,
    rx: f64,
    ry: f64,
    inward: bool,
    max_t: f64,
) -> Option<f64> {
    // cos(12 deg) = 0.9781476, sin(12 deg) = 0.2079117
    const C12: f64 = 0.9781476;
    const S12: f64 = 0.2079117;
    let dirs = [
        (rx, ry),
        (rx * C12 - ry * S12, rx * S12 + ry * C12),
        (rx * C12 + ry * S12, -rx * S12 + ry * C12),
    ];
    let mut best_t = f64::INFINITY;
    // Subsample step only if an extraordinarily complex glyph has > 240 flattened points
    let stride = (pts.len() / 240).max(1);

    for &(s, e) in c_ranges {
        let n = e - s;
        if n < 2 {
            continue;
        }
        let mut k = 0usize;
        while k < n {
            let p0 = pts[s + k];
            let p1 = pts[s + ((k + stride).min(n) % n)];
            k += stride;
            let ex = p1.0 - p0.0;
            let ey = p1.1 - p0.1;
            let elen = ex.hypot(ey);
            if elen < 1e-6 {
                continue;
            }
            let e_out_x = main_sign * (ey / elen);
            let e_out_y = -main_sign * (ex / elen);
            let ax = p0.0 - ox;
            let ay = p0.1 - oy;

            for &(drx, dry) in &dirs {
                let ndot = drx * e_out_x + dry * e_out_y;
                if inward {
                    if ndot <= 0.20 {
                        continue;
                    }
                } else if ndot >= -0.20 {
                    continue;
                }
                let denom = drx * ey - dry * ex;
                if denom.abs() < 1e-9 {
                    continue;
                }
                let t = (ax * ey - ay * ex) / denom;
                if t <= 0.04 || t >= best_t || t > max_t {
                    continue;
                }
                let u = (ax * dry - ay * drx) / denom;
                if (-0.01..=1.01).contains(&u) {
                    best_t = t;
                }
            }
        }
    }
    if best_t.is_finite() { Some(best_t) } else { None }
}

/// Zero-allocation-in-steady-state per-vertex local-necessity emboldener for `PgocMode::AutoNeed`.
///
/// Modulates outward offset continuously at every vertex using actual local stroke thickness
/// `w_local` and local clearance `c_local`, leaving well-resolved thick stems virtually untouched
/// while stabilizing delicate hairlines and thin weights even at 2x or 3x scales.
/// Returns the mean applied total shift `(mean_dx_px, mean_dy_px)` for diagnostics.
fn embolden_scratch_auto_need(
    sc: &mut PgocScratch,
    params: &PgocParams,
    w_hyd: f64,
    c_eff: f64,
) -> (f64, f64) {
    sc.out_cmds.clear();
    if params.strength <= 0.0 || sc.in_contours.is_empty() {
        sc.out_cmds.extend_from_slice(&sc.in_cmds);
        return (0.0, 0.0);
    }

    sc.emb_pts.clear();
    sc.emb_on_curve.clear();
    sc.emb_pt_ranges.clear();

    let mut total_area = 0.0f32;
    let mut gx0 = 1e12f64;
    let mut gx1 = -1e12f64;
    let mut gy0 = 1e12f64;
    let mut gy1 = -1e12f64;

    for &(cmd_s, cmd_e) in &sc.in_contours {
        let p_start = sc.emb_pts.len();
        for &cmd in &sc.in_cmds[cmd_s..cmd_e] {
            match cmd {
                ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => {
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    gx0 = gx0.min(f64::from(x));
                    gx1 = gx1.max(f64::from(x));
                    gy0 = gy0.min(f64::from(y));
                    gy1 = gy1.max(f64::from(y));
                }
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    sc.emb_pts.push((cx, cy));
                    sc.emb_on_curve.push(false);
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    gx0 = gx0.min(f64::from(x));
                    gx1 = gx1.max(f64::from(x));
                    gy0 = gy0.min(f64::from(y));
                    gy1 = gy1.max(f64::from(y));
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    sc.emb_pts.push((c1x, c1y));
                    sc.emb_on_curve.push(false);
                    sc.emb_pts.push((c2x, c2y));
                    sc.emb_on_curve.push(false);
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    gx0 = gx0.min(f64::from(x));
                    gx1 = gx1.max(f64::from(x));
                    gy0 = gy0.min(f64::from(y));
                    gy1 = gy1.max(f64::from(y));
                }
                ContourCmd::Close => {}
            }
        }
        let p_end = sc.emb_pts.len();
        total_area += signed_area(&sc.emb_pts[p_start..p_end]);
        sc.emb_pt_ranges.push((p_start, p_end));
    }

    if total_area.abs() < 1e-5 {
        sc.out_cmds.extend_from_slice(&sc.in_cmds);
        return (0.0, 0.0);
    }
    let sign = if total_area > 0.0 { 1.0f32 } else { -1.0f32 };
    let main_sign = f64::from(sign);
    let max_t = 0.60 * (gx1 - gx0).hypot(gy1 - gy0).max(1.0);
    let w_n = params.w0_px;

    let mut sum_abs_ox = 0.0f64;
    let mut sum_abs_oy = 0.0f64;
    let mut sum_nx = 0.0f64;
    let mut sum_ny = 0.0f64;

    let n_contours = sc.in_contours.len();
    for ci in 0..n_contours {
        let (cmd_s, cmd_e) = sc.in_contours[ci];
        let (p_start, p_end) = sc.emb_pt_ranges[ci];
        let n = p_end - p_start;
        if n < 2 {
            sc.out_cmds.extend_from_slice(&sc.in_cmds[cmd_s..cmd_e]);
            continue;
        }
        let cs = f64::from(sc.c_scale.get(ci).copied().unwrap_or(1.0));

        // Step 1: Compute per-vertex outward bisector unit vector & miter scale, plus local delta.
        sc.emb_deltas.clear();
        sc.emb_deltas.resize(n, -1.0f32);
        sc.emb_shifted.clear();

        // Store (ux * miter, uy * miter) temporarily in emb_shifted.
        for i in 0..n {
            let cur = sc.emb_pts[p_start + i];
            let mut prev = cur;
            for step in 1..n {
                let p = sc.emb_pts[p_start + ((i + n - step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    prev = p;
                    break;
                }
            }
            let mut next = cur;
            for step in 1..n {
                let p = sc.emb_pts[p_start + ((i + step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    next = p;
                    break;
                }
            }

            let in_dir = normalize_f32(cur.0 - prev.0, cur.1 - prev.1);
            let out_dir = normalize_f32(next.0 - cur.0, next.1 - cur.1);

            let (mx, my, ux_d, uy_d) = match (in_dir, out_dir) {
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
                        (ux * miter, uy * miter, f64::from(ux), f64::from(uy))
                    } else {
                        (n1.0, n1.1, f64::from(n1.0), f64::from(n1.1))
                    }
                }
                (Some((ix, iy)), None) => {
                    let nx = sign * iy;
                    let ny = -sign * ix;
                    (nx, ny, f64::from(nx), f64::from(ny))
                }
                (None, Some((ox_d, oy_d))) => {
                    let nx = sign * oy_d;
                    let ny = -sign * ox_d;
                    (nx, ny, f64::from(nx), f64::from(ny))
                }
                (None, None) => (0.0, 0.0, 0.0, 0.0),
            };
            sc.emb_shifted.push((mx, my));

            if sc.emb_on_curve[p_start + i] && ux_d.hypot(uy_d) > 0.5 {
                let w_loc = cast_local_ray_fan(
                    &sc.pts,
                    &sc.c_ranges,
                    main_sign,
                    f64::from(cur.0),
                    f64::from(cur.1),
                    -ux_d,
                    -uy_d,
                    true,
                    max_t,
                )
                .unwrap_or(w_hyd);
                let c_loc = cast_local_ray_fan(
                    &sc.pts,
                    &sc.c_ranges,
                    main_sign,
                    f64::from(cur.0),
                    f64::from(cur.1),
                    ux_d,
                    uy_d,
                    false,
                    max_t,
                )
                .map(|v| v.min(c_eff))
                .unwrap_or(c_eff);

                let need = auto_need_local_necessity(w_loc, w_n);
                let thin_ramp = 1.0 - (-(w_loc * w_loc) / (params.w_min_px * params.w_min_px)).exp();
                let raw = params.strength * params.delta_max_px * need * thin_ramp;
                let cap_thin = params.strength * params.rho_thin * w_loc;
                let mut d_edge = if cap_thin > 1e-6 {
                    cap_thin * (raw / cap_thin).tanh()
                } else {
                    0.0
                };
                d_edge = d_edge.min(params.beta_clear * c_loc) * cs;
                if d_edge < 0.004 {
                    d_edge = 0.0;
                }
                sc.emb_deltas[i] = d_edge as f32;
            }
        }

        // Step 2: Interpolate off-curve control point deltas from nearest adjacent on-curve vertices.
        for i in 0..n {
            if sc.emb_deltas[i] < 0.0 {
                let mut prev_val = 0.0f32;
                let mut prev_dist = 1usize;
                for step in 1..n {
                    let v = sc.emb_deltas[(i + n - step) % n];
                    if v >= 0.0 {
                        prev_val = v;
                        prev_dist = step;
                        break;
                    }
                }
                let mut next_val = prev_val;
                let mut next_dist = 1usize;
                for step in 1..n {
                    let v = sc.emb_deltas[(i + step) % n];
                    if v >= 0.0 {
                        next_val = v;
                        next_dist = step;
                        break;
                    }
                }
                let t = prev_dist as f32 / (prev_dist + next_dist) as f32;
                sc.emb_deltas[i] = prev_val * (1.0 - t) + next_val * t;
            }
        }

        // Step 3: 2 passes of circular (0.25, 0.50, 0.25) smoothing for C1-smooth stem->hairline transitions.
        for _ in 0..2 {
            sc.emb_deltas_tmp.clear();
            for i in 0..n {
                let p = sc.emb_deltas[(i + n - 1) % n];
                let c = sc.emb_deltas[i];
                let q = sc.emb_deltas[(i + 1) % n];
                sc.emb_deltas_tmp.push(0.25 * p + 0.50 * c + 0.25 * q);
            }
            core::mem::swap(&mut sc.emb_deltas, &mut sc.emb_deltas_tmp);
        }

        // Step 4: Apply per-vertex shift to build final coordinates in emb_shifted.
        for i in 0..n {
            let cur = sc.emb_pts[p_start + i];
            let (mx, my) = sc.emb_shifted[i];
            let d = sc.emb_deltas[i];
            let ox = mx * d;
            let oy = my * d;
            sc.emb_shifted[i] = (cur.0 + ox, cur.1 + oy);
            if sc.emb_on_curve[p_start + i] {
                let anx = f64::from(mx.abs());
                let any = f64::from(my.abs());
                sum_abs_ox += f64::from(ox.abs());
                sum_abs_oy += f64::from(oy.abs());
                sum_nx += anx;
                sum_ny += any;
            }
        }

        let mut idx = 0usize;
        for ci_cmd in cmd_s..cmd_e {
            let cmd = sc.in_cmds[ci_cmd];
            let new_cmd = match cmd {
                ContourCmd::MoveTo(_, _) => {
                    let (x, y) = sc.emb_shifted[idx];
                    idx += 1;
                    ContourCmd::MoveTo(x, y)
                }
                ContourCmd::LineTo(_, _) => {
                    let (x, y) = sc.emb_shifted[idx];
                    idx += 1;
                    ContourCmd::LineTo(x, y)
                }
                ContourCmd::QuadTo(_, _, _, _) => {
                    let (cx, cy) = sc.emb_shifted[idx];
                    let (x, y) = sc.emb_shifted[idx + 1];
                    idx += 2;
                    ContourCmd::QuadTo(cx, cy, x, y)
                }
                ContourCmd::CurveTo(_, _, _, _, _, _) => {
                    let (c1x, c1y) = sc.emb_shifted[idx];
                    let (c2x, c2y) = sc.emb_shifted[idx + 1];
                    let (x, y) = sc.emb_shifted[idx + 2];
                    idx += 3;
                    ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y)
                }
                ContourCmd::Close => ContourCmd::Close,
            };
            sc.out_cmds.push(new_cmd);
        }
    }

    let mean_dx = if sum_nx > 1e-4 { 2.0 * (sum_abs_ox / sum_nx) } else { 0.0 };
    let mean_dy = if sum_ny > 1e-4 { 2.0 * (sum_abs_oy / sum_ny) } else { 0.0 };
    (mean_dx, mean_dy)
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

fn compute_result_from_scratch(
    params: &PgocParams,
    scratch: &mut PgocScratch,
) -> Result<PgocResult, PgocError> {
    params.validate()?;

    if scratch.in_contours.is_empty() {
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

    let unified_auto = params.mode == PgocMode::Auto;
    let auto_need = params.mode == PgocMode::AutoNeed;

    if unified_auto && params.ppem >= 56.0 - 1e-4 {
        return Ok(PgocResult {
            bypassed: true,
            ..PgocResult::default()
        });
    }

    let st = analyze_scratch_input(
        params.mode == PgocMode::Pgoc || unified_auto || auto_need,
        unified_auto || auto_need,
        scratch,
    )?;
    if st.scratch_overflow || st.degenerate {
        return Ok(PgocResult {
            bypassed: true,
            scratch_overflow: st.scratch_overflow,
            ..PgocResult::default()
        });
    }

    let (dx_edge, dy_edge, coverage_auth) = if auto_need {
        // Stage 1 per-vertex offsets are computed directly in `embolden_scratch_auto_need`
        // from exact local stroke widths; report representative necessity-scaled dx/dy here
        // and let Stage 2 carry geometric safety authority (`clear_auth * thin_auth`) while
        // the pixel-level phase-invariant local cross-section width gate applies `N(W_local)`.
        let (wx, wy, wxmin, wymin) = if st.fallback_hydraulic {
            (st.w_hyd, st.w_hyd, st.w_hyd, st.w_hyd)
        } else {
            (st.w_x, st.w_y, st.w_x_min, st.w_y_min)
        };
        let need_x = auto_need_local_necessity(wx, params.w0_px);
        let need_y = auto_need_local_necessity(wy, params.w0_px);
        let raw_x = params.strength
            * params.delta_max_px
            * need_x
            * (1.0 - (-(wx * wx) / (params.w_min_px * params.w_min_px)).exp());
        let raw_y = params.strength
            * params.delta_max_px
            * need_y
            * (1.0 - (-(wy * wy) / (params.w_min_px * params.w_min_px)).exp());
        let cap_x = params.strength * params.rho_thin * wx.min(1.6 * wxmin);
        let cap_y = params.strength * params.rho_thin * wy.min(1.6 * wymin);
        let dx = if cap_x > 1e-6 {
            (cap_x * (raw_x / cap_x).tanh()).min(params.beta_clear * st.c_eff_x)
        } else {
            0.0
        };
        let dy = if cap_y > 1e-6 {
            (cap_y * (raw_y / cap_y).tanh()).min(params.beta_clear * st.c_eff_y)
        } else {
            0.0
        };
        let clear_auth = ((st.c_eff - 0.55) / 0.85).clamp(0.0, 1.0);
        let thin_auth = ((wx.min(wy) - 0.40) / 0.70).clamp(0.25, 1.0);
        // No arbitrary ppem taper or global thick_auth here: local pixel-space cross-section
        // width `W_local` governs Stage 2 continuously so thick serif stems drop to ~0 while
        // delicate hairlines in the same glyph retain full protection.
        let auth = (clear_auth * thin_auth).clamp(0.0, 1.0);
        (dx, dy, (auth * 255.0).round() as u8)
    } else if unified_auto {
        let size_taper = if params.ppem > 32.0 {
            let t = ((params.ppem - 32.0) / 24.0).clamp(0.0, 1.0);
            1.0 - t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };
        let (wx, wy, wxmin, wymin) = if st.fallback_hydraulic {
            (st.w_hyd, st.w_hyd, st.w_hyd, st.w_hyd)
        } else {
            (st.w_x, st.w_y, st.w_x_min, st.w_y_min)
        };
        let raw_x = params.strength
            * (params.delta_max_px / (1.0 + (wx / params.w0_px).powi(2)))
            * (1.0 - (-(wx * wx) / (params.w_min_px * params.w_min_px)).exp())
            * size_taper;
        let raw_y = params.strength
            * (params.delta_max_px / (1.0 + (wy / params.w0_px).powi(2)))
            * (1.0 - (-(wy * wy) / (params.w_min_px * params.w_min_px)).exp())
            * size_taper;
        let cap_x = params.strength * params.rho_thin * wx.min(1.6 * wxmin);
        let cap_y = params.strength * params.rho_thin * wy.min(1.6 * wymin);
        let mut dx = if cap_x > 1e-6 {
            cap_x * (raw_x / cap_x).tanh()
        } else {
            0.0
        };
        let mut dy = if cap_y > 1e-6 {
            cap_y * (raw_y / cap_y).tanh()
        } else {
            0.0
        };
        dx = dx.min(params.beta_clear * st.c_eff_x);
        dy = dy.min(params.beta_clear * st.c_eff_y);
        let avg = 0.5 * (dx + dy);
        dx = dx.min(1.8 * avg + 0.015);
        dy = dy.min(1.8 * avg + 0.015);
        if dx < 0.008 && dy < 0.008 {
            dx = 0.0;
            dy = 0.0;
        }

        let clear_auth = ((st.c_eff - 0.55) / 0.85).clamp(0.0, 1.0);
        let thin_auth = ((wx.min(wy) - 0.40) / 0.70).clamp(0.25, 1.0);
        let thick_auth = 1.0 / (1.0 + (st.w_hyd / 2.8).powi(2));
        let auth = (size_taper * clear_auth * thin_auth * (thick_auth * 1.4).min(1.0)).clamp(0.0, 1.0);
        (dx, dy, (auth * 255.0).round() as u8)
    } else {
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
        let dx_e = if c_cap > 1e-4 {
            c_cap * (dx_raw / c_cap).tanh()
        } else {
            0.0
        };
        let dy_e = if c_cap > 1e-4 {
            c_cap * (dy_raw / c_cap).tanh()
        } else {
            0.0
        };
        (dx_e, dy_e, 0u8)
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
        coverage_auth,
        bypassed: false,
        scratch_overflow: false,
        fallback_hydraulic: st.fallback_hydraulic,
    })
}

/// Valley-stopped 1D cross-section coverage integral along direction `(dx, dy)` centered at
/// `(x, y)` in an immutable `width x rows` bitmap snapshot.
/// Returns `(width_px, max_val_on_line)` so edge-parallel directions (which never climb into
/// the stroke interior) can be excluded cleanly.
#[inline]
#[allow(clippy::too_many_arguments)]
fn measure_cross_section_width(
    snap: &[u8],
    width: usize,
    rows: usize,
    x: usize,
    y: usize,
    dx: i32,
    dy: i32,
    max_steps: i32,
    step_scale: f64,
) -> (f64, i32) {
    let c = i32::from(snap[y * width + x]);
    let mut sum = c;
    let mut max_v = c;

    for dir in [-1i32, 1i32] {
        let mut prev = c;
        let mut descending = false;
        for s in 1..=max_steps {
            let nx = x as i32 + dir * s * dx;
            let ny = y as i32 + dir * s * dy;
            if nx < 0 || ny < 0 || nx >= width as i32 || ny >= rows as i32 {
                break;
            }
            let v = i32::from(snap[ny as usize * width + nx as usize]);
            if v == 0 {
                break;
            }
            if v < prev {
                descending = true;
            } else if descending && prev < 180 && v > prev + 8 {
                // Reached a counter valley and started climbing into an adjacent stroke: stop!
                break;
            }
            sum += v;
            if v > max_v {
                max_v = v;
            }
            prev = v;
        }
    }
    ((sum as f64 / 255.0) * step_scale, max_v)
}

fn polish_grayscale_bitmap_auto_need(
    buf: &mut [u8],
    width: usize,
    rows: usize,
    stride: usize,
    params: &PgocParams,
    auth: u8,
    scratch: &mut PgocScratch,
) {
    let beta_s = (params.coverage_beta * params.strength).clamp(0.0, 1.0);
    let eff_q8 = (beta_s * f64::from(auth) * (256.0 / 255.0)).round() as i32;
    if eff_q8 <= 0 {
        return;
    }

    // Copy immutable packed snapshot into scratch (zero steady-state allocations).
    let total = width * rows;
    scratch.polish_snapshot.clear();
    scratch.polish_snapshot.reserve(total);
    for y in 0..rows {
        let row_s = y * stride;
        scratch
            .polish_snapshot
            .extend_from_slice(&buf[row_s..row_s + width]);
    }
    let snap = &scratch.polish_snapshot;
    let w_n = params.w0_px;
    const SQRT2: f64 = core::f64::consts::SQRT_2;

    for y in 0..rows {
        let dst_start = y * stride;
        let row_off = y * width;
        for x in 0..width {
            let c = i32::from(snap[row_off + x]);
            if c == 0 || c == 255 {
                continue;
            }
            let l = if x > 0 { i32::from(snap[row_off + x - 1]) } else { 0 };
            let r = if x + 1 < width { i32::from(snap[row_off + x + 1]) } else { 0 };
            let t = if y > 0 { i32::from(snap[(y - 1) * width + x]) } else { 0 };
            let b = if y + 1 < rows { i32::from(snap[(y + 1) * width + x]) } else { 0 };

            let m4 = l.max(r).max(t).max(b);
            if m4 <= 140 {
                continue;
            }
            let gc = if m4 >= 230 { 256 } else { ((m4 - 140) * 256) / 90 };

            let v = (l.min(r) - c).max(t.min(b) - c);
            let gv = if v > 0 {
                let g = 256 - ((v * 230_272) >> 16);
                if g <= 0 {
                    continue;
                }
                g
            } else {
                256
            };

            // Phase-invariant 4-orientation valley-stopped local stroke width `W_local`.
            // Only directions that actually cross into the stroke interior (`max_v >= 0.75 * m4`)
            // are valid cross-sections (excluding directions parallel to a thick stroke's edge).
            let interior_req = (m4 * 3) / 4;
            let mut w_local = f64::INFINITY;
            let dirs = [
                (1i32, 0i32, 4i32, 1.0f64),
                (0, 1, 4, 1.0),
                (1, 1, 3, SQRT2),
                (1, -1, 3, SQRT2),
            ];
            for (ddx, ddy, steps, scale) in dirs {
                let (w_dir, max_dir) =
                    measure_cross_section_width(snap, width, rows, x, y, ddx, ddy, steps, scale);
                if max_dir >= interior_req && w_dir < w_local {
                    w_local = w_dir;
                }
            }
            if !w_local.is_finite() {
                w_local = 2.0;
            }

            let g_need = (auto_need_local_necessity(w_local, w_n) * 256.0).round() as i32;
            if g_need <= 0 {
                continue;
            }

            let conc = (c * (255 - c) + 127) / 255;
            let guard_q8 = (((gv * gc) >> 8) * g_need) >> 8;
            let boost = (eff_q8 * guard_q8 * conc + 32_768) >> 16;
            buf[dst_start + x] = (c + boost).min(255) as u8;
        }
    }
}

/// Apply the PGOC-gated, strictly support-preserving, valley- and core-support-guarded
/// local coverage polish to an 8-bit grayscale rasterized glyph bitmap in-place.
///
/// Matches FreeType `ft_optcomp_polish_bitmap` bit-for-bit in `PgocMode::Auto`:
/// - **0 px atlas padding & 0 neighbor bleed**: pixels with `c == 0` or `c == 255` are never altered.
/// - **Valley guard**: suppresses boost inside 1-px counters and open apertures.
/// - **Core-support ridge guard**: requires `max(L, R, T, B) > 140` (~0.55) so subpixel hairlines
///   and detached dots/diacritics receive zero extra coverage bloat.
/// - **Zero steady-state heap allocations** via reusable `scratch` row buffers.
///
/// In `PgocMode::AutoNeed`, applies the same strict support/valley/core guards additionally
/// modulated pixel-by-pixel by the phase-invariant local stroke-width necessity `N(W_local)`.
pub fn polish_grayscale_bitmap(
    buf: &mut [u8],
    width: usize,
    rows: usize,
    stride: usize,
    params: &PgocParams,
    auth: u8,
    scratch: &mut PgocScratch,
) {
    if (params.mode != PgocMode::Auto && params.mode != PgocMode::AutoNeed)
        || params.coverage_beta <= 0.0
        || params.strength <= 0.0
        || auth == 0
        || width == 0
        || rows == 0
        || stride < width
        || buf.len() < (rows - 1) * stride + width
    {
        return;
    }

    if params.mode == PgocMode::AutoNeed {
        polish_grayscale_bitmap_auto_need(buf, width, rows, stride, params, auth, scratch);
        return;
    }

    let beta_s = (params.coverage_beta * params.strength).clamp(0.0, 1.0);
    let eff_q8 = (beta_s * f64::from(auth) * (256.0 / 255.0)).round() as i32;
    if eff_q8 <= 0 {
        return;
    }

    scratch.polish_row_prev.clear();
    scratch.polish_row_prev.resize(width, 0u8);
    scratch.polish_row_cur.clear();
    scratch.polish_row_cur.extend_from_slice(&buf[..width]);

    for y in 0..rows {
        let next_start = (y + 1) * stride;
        let has_next = y + 1 < rows;
        let dst_start = y * stride;

        for x in 0..width {
            let c = i32::from(scratch.polish_row_cur[x]);
            if c == 0 || c == 255 {
                continue;
            }
            let l = if x > 0 { i32::from(scratch.polish_row_cur[x - 1]) } else { 0 };
            let r = if x + 1 < width { i32::from(scratch.polish_row_cur[x + 1]) } else { 0 };
            let t = i32::from(scratch.polish_row_prev[x]);
            let b = if has_next { i32::from(buf[next_start + x]) } else { 0 };

            let m4 = l.max(r).max(t).max(b);
            if m4 <= 140 {
                continue;
            }
            let gc = if m4 >= 230 { 256 } else { ((m4 - 140) * 256) / 90 };

            let v = (l.min(r) - c).max(t.min(b) - c);
            let gv = if v > 0 {
                let g = 256 - ((v * 230_272) >> 16);
                if g <= 0 {
                    continue;
                }
                g
            } else {
                256
            };

            let conc = (c * (255 - c) + 127) / 255;
            let boost = (eff_q8 * ((gv * gc) >> 8) * conc + 32_768) >> 16;
            buf[dst_start + x] = (c + boost).min(255) as u8;
        }

        core::mem::swap(&mut scratch.polish_row_prev, &mut scratch.polish_row_cur);
        if has_next {
            scratch.polish_row_cur.clear();
            scratch
                .polish_row_cur
                .extend_from_slice(&buf[next_start..next_start + width]);
        }
    }
}

/// Measure the pixel-grid alignment fraction `f_grid` (`0.0..=1.0`) of a scaled outline.
pub fn measure_contours_grid_fraction(
    contours: &[Vec<ContourCmd>],
    scratch: &mut PgocScratch,
) -> Result<f64, PgocError> {
    scratch.load_slice_contours(contours);
    let st = analyze_scratch_input(false, false, scratch)?;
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
    scratch.load_slice_contours(contours);
    compute_result_from_scratch(params, scratch)
}

/// Apply centered PGOC / Hydraulic / Auto optical compensation directly into
/// `scratch.output_commands()`, performing zero heap allocations in steady state.
pub fn compensate_in_scratch(
    contours: &[Vec<ContourCmd>],
    params: &PgocParams,
    scratch: &mut PgocScratch,
) -> Result<PgocResult, PgocError> {
    scratch.load_slice_contours(contours);
    let mut res = compute_result_from_scratch(params, scratch)?;
    if res.bypassed {
        scratch.out_cmds.clear();
        scratch.out_cmds.extend_from_slice(&scratch.in_cmds);
    } else if params.mode == PgocMode::AutoNeed && params.strength > 0.0 {
        let (mdx, mdy) = embolden_scratch_auto_need(scratch, params, res.w_hyd, res.c_eff);
        res.dx_px = (mdx * 64.0).round() / 64.0;
        res.dy_px = (mdy * 64.0).round() / 64.0;
    } else if res.dx_px <= 0.0 && res.dy_px <= 0.0 {
        scratch.out_cmds.clear();
        scratch.out_cmds.extend_from_slice(&scratch.in_cmds);
    } else {
        embolden_scratch_in_place(
            scratch,
            res.dx_px as f32,
            res.dy_px as f32,
            params.mode == PgocMode::Auto,
        );
    }
    Ok(res)
}

/// Apply centered PGOC / Hydraulic optical compensation and return owned per-contour command lists.
///
/// Note: allocates the returned `Vec<Vec<ContourCmd>>`. For allocation-free steady-state loops,
/// use [`PgocPen`] (with `skrifa`) or [`compensate_in_scratch`].
pub fn compensate_contours(
    contours: &[Vec<ContourCmd>],
    params: &PgocParams,
    scratch: &mut PgocScratch,
) -> Result<(Vec<Vec<ContourCmd>>, PgocResult), PgocError> {
    let res = compensate_in_scratch(contours, params, scratch)?;
    if res.bypassed || (res.dx_px <= 0.0 && res.dy_px <= 0.0) {
        return Ok((contours.to_vec(), res));
    }
    let mut out = Vec::with_capacity(scratch.in_contours.len());
    for &(s, e) in &scratch.in_contours {
        out.push(scratch.out_cmds[s..e].to_vec());
    }
    Ok((out, res))
}

#[cfg(feature = "skrifa")]
mod skrifa_pgoc {
    use skrifa::instance::{LocationRef, NormalizedCoord, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::{FontRef, MetadataProvider};

    use super::{
        PgocError, PgocMode, PgocParams, PgocResult, PgocScratch, analyze_scratch_input,
        compute_result_from_scratch, embolden_scratch_auto_need, embolden_scratch_in_place,
    };
    use crate::darken::ContourCmd;

    /// Collect contours directly into `scratch.in_cmds` / `scratch.in_contours` with zero allocations.
    struct ScratchCollectPen<'a> {
        scratch: &'a mut PgocScratch,
        cur_start: usize,
    }

    impl<'a> ScratchCollectPen<'a> {
        fn new(scratch: &'a mut PgocScratch) -> Self {
            scratch.clear_input();
            Self {
                scratch,
                cur_start: 0,
            }
        }

        fn flush_open_contour(&mut self) {
            let end = self.scratch.in_cmds.len();
            if end > self.cur_start {
                self.scratch.in_contours.push((self.cur_start, end));
                self.cur_start = end;
            }
        }
    }

    impl OutlinePen for ScratchCollectPen<'_> {
        fn move_to(&mut self, x: f32, y: f32) {
            self.flush_open_contour();
            self.cur_start = self.scratch.in_cmds.len();
            self.scratch.in_cmds.push(ContourCmd::MoveTo(x, y));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.scratch.in_cmds.push(ContourCmd::LineTo(x, y));
        }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.scratch.in_cmds.push(ContourCmd::QuadTo(cx0, cy0, x, y));
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.scratch
                .in_cmds
                .push(ContourCmd::CurveTo(cx0, cy0, cx1, cy1, x, y));
        }
        fn close(&mut self) {
            self.scratch.in_cmds.push(ContourCmd::Close);
            self.flush_open_contour();
        }
    }

    /// Face/strike-level pixel-grid detector matching FreeType's `ft_oc_is_strike_pixel_grid`.
    ///
    /// Samples representative unhinted outlines at `ppem` directly into `scratch` (zero steady-state
    /// allocations) and returns `(is_pixel_grid, mean_f_grid)`. Cache this result per
    /// `(font, ppem, coords)` strike so single rectangular glyphs never toggle compensation off.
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
            'o', 'e', 'a', '8', '0', 'O', 'm', 'n', 'H', 'E', 'F', 'L', 'T', 'I',
        ];
        let charmap = font.charmap();
        let outlines = font.outline_glyphs();
        let size = Size::new(ppem);
        let loc = LocationRef::new(coords);

        let mut sum_f = 0.0f64;
        let mut counted = 0usize;

        for (i, ch) in PROBES.iter().copied().enumerate() {
            let Some(gid) = charmap.map(ch) else {
                continue;
            };
            let Some(og) = outlines.get(gid) else {
                continue;
            };
            {
                let mut pen = ScratchCollectPen::new(scratch);
                if og.draw(DrawSettings::unhinted(size, loc), &mut pen).is_err() {
                    continue;
                }
                pen.flush_open_contour();
            }
            if let Ok(st) = analyze_scratch_input(false, false, scratch) {
                if !st.scratch_overflow && !st.degenerate {
                    sum_f += st.f_grid;
                    counted += 1;
                    let rem = PROBES.len() - 1 - i;
                    if counted >= 3 && (sum_f + rem as f64) < 0.85 * (counted + rem) as f64 {
                        return (false, sum_f / counted as f64);
                    }
                }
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
    /// Uses `scratch`'s reusable flat input/analysis/output buffers for genuinely zero
    /// steady-state heap allocations per glyph.
    ///
    /// Hinting-orthogonal: works identically with `DrawSettings::unhinted(...)` and
    /// `DrawSettings::hinted(...)`.
    #[derive(Debug)]
    pub struct PgocPen<'a, P: OutlinePen> {
        inner: P,
        params: PgocParams,
        scratch: &'a mut PgocScratch,
        cur_start: usize,
    }

    impl<'a, P: OutlinePen> PgocPen<'a, P> {
        /// Create a new [`PgocPen`] wrapping `inner` and borrowing a reusable [`PgocScratch`].
        #[must_use]
        pub fn new(inner: P, params: PgocParams, scratch: &'a mut PgocScratch) -> Self {
            scratch.clear_input();
            Self {
                inner,
                params,
                scratch,
                cur_start: 0,
            }
        }

        fn flush_open_contour(&mut self) {
            let end = self.scratch.in_cmds.len();
            if end > self.cur_start {
                self.scratch.in_contours.push((self.cur_start, end));
                self.cur_start = end;
            }
        }

        /// Finalize outline collection, apply validated PGOC/Hydraulic compensation in-place
        /// inside `scratch`, and replay the resulting outline into `inner`.
        ///
        /// On invalid parameters or corrupted coordinates, returns `Err(PgocError)` without
        /// emitting half-mutated commands into `inner`.
        pub fn finish(mut self) -> Result<(P, PgocResult), PgocError> {
            self.flush_open_contour();
            let mut res = compute_result_from_scratch(&self.params, self.scratch)?;
            let cmds: &[ContourCmd] = if res.bypassed {
                &self.scratch.in_cmds
            } else if self.params.mode == PgocMode::AutoNeed && self.params.strength > 0.0 {
                let (mdx, mdy) =
                    embolden_scratch_auto_need(self.scratch, &self.params, res.w_hyd, res.c_eff);
                res.dx_px = (mdx * 64.0).round() / 64.0;
                res.dy_px = (mdy * 64.0).round() / 64.0;
                &self.scratch.out_cmds
            } else if res.dx_px <= 0.0 && res.dy_px <= 0.0 {
                &self.scratch.in_cmds
            } else {
                embolden_scratch_in_place(
                    self.scratch,
                    res.dx_px as f32,
                    res.dy_px as f32,
                    self.params.mode == PgocMode::Auto,
                );
                &self.scratch.out_cmds
            };
            for &cmd in cmds {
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
            Ok((self.inner, res))
        }
    }

    impl<P: OutlinePen> OutlinePen for PgocPen<'_, P> {
        fn move_to(&mut self, x: f32, y: f32) {
            self.flush_open_contour();
            self.cur_start = self.scratch.in_cmds.len();
            self.scratch.in_cmds.push(ContourCmd::MoveTo(x, y));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.scratch.in_cmds.push(ContourCmd::LineTo(x, y));
        }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.scratch.in_cmds.push(ContourCmd::QuadTo(cx0, cy0, x, y));
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.scratch
                .in_cmds
                .push(ContourCmd::CurveTo(cx0, cy0, cx1, cy1, x, y));
        }
        fn close(&mut self) {
            self.scratch.in_cmds.push(ContourCmd::Close);
            self.flush_open_contour();
        }
    }
}

#[cfg(feature = "skrifa")]
pub use skrifa_pgoc::{PgocPen, detect_face_pixel_grid};
