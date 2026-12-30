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
    /// Hardened experimental need-aware automatic Font Smoothing (revision 2):
    /// - Exact 12x12 spatial-grid DDA acceleration inside `PgocScratch` (zero steady-state
    ///   heap allocations, `stride = 1` with zero complex-outline subsampling).
    /// - Incident-edge exclusion eliminating acute-corner self-intersections, explicit
    ///   off-curve Bezier midpoint clearance rays, and post-smoothing clearance re-clamping.
    /// - Compact 8x8 (64-byte) outline-derived local enhancement authority reused directly
    ///   in Stage 2 coverage polish (eliminating quantized bitmap cross-section phase ripple
    ///   and parallel-stroke valley bleed).
    AutoNeedV2,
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
        let is_need = mode == PgocMode::AutoNeed || mode == PgocMode::AutoNeedV2;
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

    /// Hardened experimental need-aware automatic Font Smoothing (`PgocMode::AutoNeedV2`).
    #[must_use]
    pub fn auto_need_v2() -> Self {
        Self::auto_need_v2_scaled(1.0)
    }

    /// Hardened experimental need-aware automatic smoothing with an optional strength multiplier in `0.0..=2.0`.
    #[must_use]
    pub fn auto_need_v2_scaled(scale: f64) -> Self {
        Self::new(PgocMode::AutoNeedV2, scale)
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

/// Precomputed flattened outline segment with outward unit normal, padded AABB, and
/// contour/command provenance for exact O(1) incident-edge exclusion in `AutoNeedV2`.
#[derive(Debug, Default, Clone, Copy)]
struct RaySeg {
    x0: f64,
    y0: f64,
    ex: f64,
    ey: f64,
    out_nx: f64,
    out_ny: f64,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    contour_idx: u16,
    cmd_idx: u16,
    contour_n_cmds: u16,
}

const V2_GRID_DIM: usize = 12;
const V2_GRID_CELLS: usize = V2_GRID_DIM * V2_GRID_DIM;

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
    // Hardened AutoNeedV2 zero-alloc DDA grid, clearance & outline-authority scratch
    emb_clear_caps: Vec<f32>,
    emb_w_locs: Vec<f32>,
    emb_cmd_prev: Vec<u16>,
    emb_cmd_next: Vec<u16>,
    emb_n_cmds: Vec<u16>,
    ray_segs: Vec<RaySeg>,
    grid_counts: [u32; V2_GRID_CELLS],
    grid_offsets: [u32; V2_GRID_CELLS + 1],
    grid_cursor: [u32; V2_GRID_CELLS],
    grid_segs: Vec<u32>,
    grid_x0: f64,
    grid_y0: f64,
    grid_dx: f64,
    grid_dy: f64,
    grid_inv_dx: f64,
    grid_inv_dy: f64,
    local_need_grid: [u8; 64],
    local_need_valid: bool,
    glyph_need_auth: u8,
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
            emb_clear_caps: Vec::with_capacity(512),
            emb_w_locs: Vec::with_capacity(512),
            emb_cmd_prev: Vec::with_capacity(512),
            emb_cmd_next: Vec::with_capacity(512),
            emb_n_cmds: Vec::with_capacity(32),
            ray_segs: Vec::with_capacity(512),
            grid_counts: [0u32; V2_GRID_CELLS],
            grid_offsets: [0u32; V2_GRID_CELLS + 1],
            grid_cursor: [0u32; V2_GRID_CELLS],
            grid_segs: Vec::with_capacity(2048),
            grid_x0: 0.0,
            grid_y0: 0.0,
            grid_dx: 1.0,
            grid_dy: 1.0,
            grid_inv_dx: 1.0,
            grid_inv_dy: 1.0,
            local_need_grid: [0u8; 64],
            local_need_valid: false,
            glyph_need_auth: 0,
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

    /// Compact 8x8 (64-byte) outline-derived local enhancement authority map populated by
    /// `PgocMode::AutoNeedV2` during Stage 1 (row 0 = top of glyph, row 7 = bottom).
    #[must_use]
    pub fn local_need_grid(&self) -> Option<&[u8; 64]> {
        if self.local_need_valid {
            Some(&self.local_need_grid)
        } else {
            None
        }
    }

    /// Simpler 1-byte glyph-level enhancement authority (`u8`) derived from the 25th-percentile
    /// local stroke necessity during `PgocMode::AutoNeedV2` Stage 1.
    #[must_use]
    pub fn glyph_need_auth(&self) -> u8 {
        self.glyph_need_auth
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

#[allow(clippy::too_many_arguments)]
fn push_ray_seg_v2(
    out: &mut Vec<RaySeg>,
    main_sign: f64,
    p0: (f64, f64),
    p1: (f64, f64),
    contour_idx: u16,
    cmd_idx: u16,
    contour_n_cmds: u16,
) {
    let ex = p1.0 - p0.0;
    let ey = p1.1 - p0.1;
    let elen = ex.hypot(ey);
    if elen < 1e-6 {
        return;
    }
    let inv = 1.0 / elen;
    // Pad cell AABB by 0.015 * extent + 1e-4 to match u in [-0.01, 1.01] endpoint tolerance.
    let pad_x = 0.015 * ex.abs() + 1e-4;
    let pad_y = 0.015 * ey.abs() + 1e-4;
    out.push(RaySeg {
        x0: p0.0,
        y0: p0.1,
        ex,
        ey,
        out_nx: main_sign * ey * inv,
        out_ny: -main_sign * ex * inv,
        min_x: p0.0.min(p1.0) - pad_x,
        max_x: p0.0.max(p1.0) + pad_x,
        min_y: p0.1.min(p1.1) - pad_y,
        max_y: p0.1.max(p1.1) + pad_y,
        contour_idx,
        cmd_idx,
        contour_n_cmds,
    });
}

#[allow(clippy::too_many_arguments)]
fn flat_quad_ray_v2(
    out: &mut Vec<RaySeg>,
    main_sign: f64,
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    contour_idx: u16,
    cmd_idx: u16,
    contour_n_cmds: u16,
    depth: u8,
) {
    let mx = 0.25 * p0.0 + 0.5 * p1.0 + 0.25 * p2.0;
    let my = 0.25 * p0.1 + 0.5 * p1.1 + 0.25 * p2.1;
    let lx = 0.5 * (p0.0 + p2.0);
    let ly = 0.5 * (p0.1 + p2.1);
    if depth >= 7 || (mx - lx).hypot(my - ly) <= 0.04 {
        push_ray_seg_v2(out, main_sign, p0, p2, contour_idx, cmd_idx, contour_n_cmds);
        return;
    }
    let q0 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
    let q1 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
    flat_quad_ray_v2(out, main_sign, p0, q0, (mx, my), contour_idx, cmd_idx, contour_n_cmds, depth + 1);
    flat_quad_ray_v2(out, main_sign, (mx, my), q1, p2, contour_idx, cmd_idx, contour_n_cmds, depth + 1);
}

#[allow(clippy::too_many_arguments)]
fn flat_cubic_ray_v2(
    out: &mut Vec<RaySeg>,
    main_sign: f64,
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    contour_idx: u16,
    cmd_idx: u16,
    contour_n_cmds: u16,
    depth: u8,
) {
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
    if depth >= 7 || d1.max(d2) <= 0.04 {
        push_ray_seg_v2(out, main_sign, p0, p3, contour_idx, cmd_idx, contour_n_cmds);
        return;
    }
    let p01 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
    let p12 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
    let p23 = (0.5 * (p2.0 + p3.0), 0.5 * (p2.1 + p3.1));
    let p012 = (0.5 * (p01.0 + p12.0), 0.5 * (p01.1 + p12.1));
    let p123 = (0.5 * (p12.0 + p23.0), 0.5 * (p12.1 + p23.1));
    let p0123 = (0.5 * (p012.0 + p123.0), 0.5 * (p012.1 + p123.1));
    flat_cubic_ray_v2(out, main_sign, p0, p01, p012, p0123, contour_idx, cmd_idx, contour_n_cmds, depth + 1);
    flat_cubic_ray_v2(out, main_sign, p0123, p123, p23, p3, contour_idx, cmd_idx, contour_n_cmds, depth + 1);
}

/// Build the exact 12x12 uniform spatial grid CSR index inside `sc` with `stride = 1`
/// (zero complex-outline subsampling, zero steady-state heap allocations).
/// Returns exact flattened bounding box `(gx0, gy0, gx1, gy1)`.
fn build_ray_grid_v2(sc: &mut PgocScratch, main_sign: f64) -> (f64, f64, f64, f64) {
    sc.ray_segs.clear();
    sc.emb_n_cmds.clear();

    let n_contours = sc.in_contours.len();
    for ci in 0..n_contours {
        let (cmd_s, cmd_e) = sc.in_contours[ci];
        let mut start = (0.0f64, 0.0f64);
        let mut cur = (0.0f64, 0.0f64);
        let mut has_start = false;
        let mut draw_count = 0u16;
        for &cmd in &sc.in_cmds[cmd_s..cmd_e] {
            match cmd {
                ContourCmd::MoveTo(x, y) => {
                    start = (f64::from(x), f64::from(y));
                    cur = start;
                    has_start = true;
                }
                ContourCmd::LineTo(x, y) => {
                    cur = (f64::from(x), f64::from(y));
                    draw_count = draw_count.saturating_add(1);
                }
                ContourCmd::QuadTo(_, _, x, y) => {
                    cur = (f64::from(x), f64::from(y));
                    draw_count = draw_count.saturating_add(1);
                }
                ContourCmd::CurveTo(_, _, _, _, x, y) => {
                    cur = (f64::from(x), f64::from(y));
                    draw_count = draw_count.saturating_add(1);
                }
                ContourCmd::Close => {}
            }
        }
        let needs_close_seg = has_start && (cur.0 - start.0).hypot(cur.1 - start.1) > 1e-5;
        let total_cmds = if needs_close_seg {
            draw_count.saturating_add(1)
        } else {
            draw_count
        };
        sc.emb_n_cmds.push(total_cmds);

        let ci_u16 = ci.min(u16::MAX as usize) as u16;
        let mut c_idx = 0u16;
        cur = start;
        for ci_cmd in cmd_s..cmd_e {
            let cmd = sc.in_cmds[ci_cmd];
            match cmd {
                ContourCmd::MoveTo(x, y) => {
                    start = (f64::from(x), f64::from(y));
                    cur = start;
                }
                ContourCmd::LineTo(x, y) => {
                    let p = (f64::from(x), f64::from(y));
                    push_ray_seg_v2(&mut sc.ray_segs, main_sign, cur, p, ci_u16, c_idx, total_cmds);
                    cur = p;
                    c_idx = c_idx.saturating_add(1);
                }
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    let p1 = (f64::from(cx), f64::from(cy));
                    let p2 = (f64::from(x), f64::from(y));
                    flat_quad_ray_v2(&mut sc.ray_segs, main_sign, cur, p1, p2, ci_u16, c_idx, total_cmds, 0);
                    cur = p2;
                    c_idx = c_idx.saturating_add(1);
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    let p1 = (f64::from(c1x), f64::from(c1y));
                    let p2 = (f64::from(c2x), f64::from(c2y));
                    let p3 = (f64::from(x), f64::from(y));
                    flat_cubic_ray_v2(&mut sc.ray_segs, main_sign, cur, p1, p2, p3, ci_u16, c_idx, total_cmds, 0);
                    cur = p3;
                    c_idx = c_idx.saturating_add(1);
                }
                ContourCmd::Close => {}
            }
        }
        if needs_close_seg {
            push_ray_seg_v2(&mut sc.ray_segs, main_sign, cur, start, ci_u16, c_idx, total_cmds);
        }
    }

    // Compute exact bounding box over ALL flattened segment AABBs (handles cubic Bezier bulges!).
    let (mut gx0, mut gy0, mut gx1, mut gy1) = (1e12f64, 1e12f64, -1e12f64, -1e12f64);
    for seg in &sc.ray_segs {
        gx0 = gx0.min(seg.min_x);
        gy0 = gy0.min(seg.min_y);
        gx1 = gx1.max(seg.max_x);
        gy1 = gy1.max(seg.max_y);
    }
    if gx1 <= gx0 || gy1 <= gy0 {
        sc.grid_counts = [0u32; V2_GRID_CELLS];
        sc.grid_offsets = [0u32; V2_GRID_CELLS + 1];
        sc.grid_segs.clear();
        return (0.0, 0.0, 1.0, 1.0);
    }

    let pad = 1e-3;
    let x0 = gx0 - pad;
    let y0 = gy0 - pad;
    let w = (gx1 - gx0 + 2.0 * pad).max(1e-3);
    let h = (gy1 - gy0 + 2.0 * pad).max(1e-3);
    let dx = w / V2_GRID_DIM as f64;
    let dy = h / V2_GRID_DIM as f64;
    let inv_dx = 1.0 / dx;
    let inv_dy = 1.0 / dy;

    sc.grid_x0 = x0;
    sc.grid_y0 = y0;
    sc.grid_dx = dx;
    sc.grid_dy = dy;
    sc.grid_inv_dx = inv_dx;
    sc.grid_inv_dy = inv_dy;
    sc.grid_counts = [0u32; V2_GRID_CELLS];

    let lim = (V2_GRID_DIM - 1) as isize;
    for seg in &sc.ray_segs {
        let cx0 = (((seg.min_x - x0) * inv_dx).floor() as isize).clamp(0, lim) as usize;
        let cx1 = (((seg.max_x - x0) * inv_dx).floor() as isize).clamp(0, lim) as usize;
        let cy0 = (((seg.min_y - y0) * inv_dy).floor() as isize).clamp(0, lim) as usize;
        let cy1 = (((seg.max_y - y0) * inv_dy).floor() as isize).clamp(0, lim) as usize;
        for cy in cy0..=cy1 {
            let row = cy * V2_GRID_DIM;
            for cx in cx0..=cx1 {
                sc.grid_counts[row + cx] += 1;
            }
        }
    }

    sc.grid_offsets[0] = 0;
    for i in 0..V2_GRID_CELLS {
        sc.grid_offsets[i + 1] = sc.grid_offsets[i] + sc.grid_counts[i];
        sc.grid_cursor[i] = sc.grid_offsets[i];
    }
    let total = sc.grid_offsets[V2_GRID_CELLS] as usize;
    sc.grid_segs.clear();
    sc.grid_segs.resize(total, 0u32);

    for (si, seg) in sc.ray_segs.iter().enumerate() {
        let cx0 = (((seg.min_x - x0) * inv_dx).floor() as isize).clamp(0, lim) as usize;
        let cx1 = (((seg.max_x - x0) * inv_dx).floor() as isize).clamp(0, lim) as usize;
        let cy0 = (((seg.min_y - y0) * inv_dy).floor() as isize).clamp(0, lim) as usize;
        let cy1 = (((seg.max_y - y0) * inv_dy).floor() as isize).clamp(0, lim) as usize;
        for cy in cy0..=cy1 {
            let row = cy * V2_GRID_DIM;
            for cx in cx0..=cx1 {
                let c = row + cx;
                sc.grid_segs[sc.grid_cursor[c] as usize] = si as u32;
                sc.grid_cursor[c] += 1;
            }
        }
    }
    (gx0, gy0, gx1, gy1)
}

/// Exact Amanatides-Woo DDA single-ray cast over the 12x12 spatial grid in `sc`.
/// When `skip_contour != u16::MAX`, skips incident contour commands `skip_cmd_a` and
/// `skip_cmd_b` (when `contour_n_cmds >= 3`) to prevent acute-corner self-intersections.
#[inline]
#[allow(clippy::too_many_arguments)]
fn cast_single_ray_grid_v2(
    sc: &PgocScratch,
    ox: f64,
    oy: f64,
    drx: f64,
    dry: f64,
    inward: bool,
    max_t: f64,
    skip_contour: u16,
    skip_cmd_a: u16,
    skip_cmd_b: u16,
) -> f64 {
    if sc.ray_segs.is_empty() {
        return f64::INFINITY;
    }
    let lim = (V2_GRID_DIM - 1) as isize;
    let mut cx = (((ox - sc.grid_x0) * sc.grid_inv_dx).floor() as isize).clamp(0, lim);
    let mut cy = (((oy - sc.grid_y0) * sc.grid_inv_dy).floor() as isize).clamp(0, lim);

    let (step_x, mut t_max_x, t_delta_x) = if drx > 1e-12 {
        let next_bx = sc.grid_x0 + (cx + 1) as f64 * sc.grid_dx;
        (1isize, (next_bx - ox) / drx, sc.grid_dx / drx)
    } else if drx < -1e-12 {
        let next_bx = sc.grid_x0 + cx as f64 * sc.grid_dx;
        (-1isize, (next_bx - ox) / drx, -sc.grid_dx / drx)
    } else {
        (0isize, f64::INFINITY, f64::INFINITY)
    };

    let (step_y, mut t_max_y, t_delta_y) = if dry > 1e-12 {
        let next_by = sc.grid_y0 + (cy + 1) as f64 * sc.grid_dy;
        (1isize, (next_by - oy) / dry, sc.grid_dy / dry)
    } else if dry < -1e-12 {
        let next_by = sc.grid_y0 + cy as f64 * sc.grid_dy;
        (-1isize, (next_by - oy) / dry, -sc.grid_dy / dry)
    } else {
        (0isize, f64::INFINITY, f64::INFINITY)
    };

    let mut best_t = f64::INFINITY;
    loop {
        let cell = (cy as usize) * V2_GRID_DIM + (cx as usize);
        let s0 = sc.grid_offsets[cell] as usize;
        let s1 = sc.grid_offsets[cell + 1] as usize;
        for &si in &sc.grid_segs[s0..s1] {
            let seg = &sc.ray_segs[si as usize];
            if seg.contour_idx == skip_contour
                && seg.contour_n_cmds >= 3
                && (seg.cmd_idx == skip_cmd_a || seg.cmd_idx == skip_cmd_b)
            {
                continue;
            }
            let ndot = drx * seg.out_nx + dry * seg.out_ny;
            if inward {
                if ndot <= 0.20 {
                    continue;
                }
            } else if ndot >= -0.20 {
                continue;
            }
            let denom = drx * seg.ey - dry * seg.ex;
            if denom.abs() < 1e-9 {
                continue;
            }
            let ax = seg.x0 - ox;
            let ay = seg.y0 - oy;
            let t = (ax * seg.ey - ay * seg.ex) / denom;
            if t <= 0.04 || t >= best_t || t > max_t {
                continue;
            }
            let u = (ax * dry - ay * drx) / denom;
            if (-0.01..=1.01).contains(&u) {
                best_t = t;
            }
        }

        let t_next = t_max_x.min(t_max_y);
        if t_next > max_t || t_next >= best_t {
            break;
        }
        let t_cur;
        if t_max_x < t_max_y {
            t_cur = t_max_x;
            t_max_x += t_delta_x;
            cx += step_x;
            if cx < 0 || cx > lim {
                break;
            }
        } else {
            t_cur = t_max_y;
            t_max_y += t_delta_y;
            cy += step_y;
            if cy < 0 || cy > lim {
                break;
            }
        }
        if t_cur > max_t {
            break;
        }
    }
    best_t
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn cast_ray_fan_grid_v2(
    sc: &PgocScratch,
    ox: f64,
    oy: f64,
    rx: f64,
    ry: f64,
    inward: bool,
    max_t: f64,
    skip_contour: u16,
    skip_cmd_a: u16,
    skip_cmd_b: u16,
) -> Option<f64> {
    const C12: f64 = 0.9781476;
    const S12: f64 = 0.2079117;
    let mut best = cast_single_ray_grid_v2(
        sc, ox, oy, rx, ry, inward, max_t, skip_contour, skip_cmd_a, skip_cmd_b,
    );
    let cap1 = best.min(max_t);
    let t1 = cast_single_ray_grid_v2(
        sc,
        ox,
        oy,
        rx * C12 - ry * S12,
        rx * S12 + ry * C12,
        inward,
        cap1,
        skip_contour,
        skip_cmd_a,
        skip_cmd_b,
    );
    if t1 < best {
        best = t1;
    }
    let cap2 = best.min(max_t);
    let t2 = cast_single_ray_grid_v2(
        sc,
        ox,
        oy,
        rx * C12 + ry * S12,
        -rx * S12 + ry * C12,
        inward,
        cap2,
        skip_contour,
        skip_cmd_a,
        skip_cmd_b,
    );
    if t2 < best {
        best = t2;
    }
    if best.is_finite() { Some(best) } else { None }
}

/// Brute-force reference ray fan over `sc.ray_segs` (stride = 1) used solely for exactness verification.
#[allow(clippy::too_many_arguments)]
fn cast_ray_fan_bruteforce_v2(
    sc: &PgocScratch,
    ox: f64,
    oy: f64,
    rx: f64,
    ry: f64,
    inward: bool,
    max_t: f64,
    skip_contour: u16,
    skip_cmd_a: u16,
    skip_cmd_b: u16,
) -> Option<f64> {
    const C12: f64 = 0.9781476;
    const S12: f64 = 0.2079117;
    let dirs = [
        (rx, ry),
        (rx * C12 - ry * S12, rx * S12 + ry * C12),
        (rx * C12 + ry * S12, -rx * S12 + ry * C12),
    ];
    let mut best_t = f64::INFINITY;
    for seg in &sc.ray_segs {
        if seg.contour_idx == skip_contour
            && seg.contour_n_cmds >= 3
            && (seg.cmd_idx == skip_cmd_a || seg.cmd_idx == skip_cmd_b)
        {
            continue;
        }
        let ax = seg.x0 - ox;
        let ay = seg.y0 - oy;
        for &(drx, dry) in &dirs {
            let ndot = drx * seg.out_nx + dry * seg.out_ny;
            if inward {
                if ndot <= 0.20 {
                    continue;
                }
            } else if ndot >= -0.20 {
                continue;
            }
            let denom = drx * seg.ey - dry * seg.ex;
            if denom.abs() < 1e-9 {
                continue;
            }
            let t = (ax * seg.ey - ay * seg.ex) / denom;
            if t <= 0.04 || t >= best_t || t > max_t {
                continue;
            }
            let u = (ax * dry - ay * drx) / denom;
            if (-0.01..=1.01).contains(&u) {
                best_t = t;
            }
        }
    }
    if best_t.is_finite() { Some(best_t) } else { None }
}

/// Verify integrated 12x12 spatial-grid DDA against full `stride = 1` brute-force ray casting
/// on every on-curve vertex of `contours`. Returns `(rays_checked, max_abs_error_px)`.
pub fn verify_v2_grid_dda_exactness(
    contours: &[Vec<ContourCmd>],
    scratch: &mut PgocScratch,
) -> (usize, f64) {
    scratch.load_slice_contours(contours);
    let mut total_area = 0.0f32;
    scratch.emb_pts.clear();
    scratch.emb_on_curve.clear();
    scratch.emb_pt_ranges.clear();
    for &(cmd_s, cmd_e) in &scratch.in_contours {
        let p_start = scratch.emb_pts.len();
        for &cmd in &scratch.in_cmds[cmd_s..cmd_e] {
            match cmd {
                ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => {
                    scratch.emb_pts.push((x, y));
                    scratch.emb_on_curve.push(true);
                }
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    scratch.emb_pts.push((cx, cy));
                    scratch.emb_on_curve.push(false);
                    scratch.emb_pts.push((x, y));
                    scratch.emb_on_curve.push(true);
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    scratch.emb_pts.push((c1x, c1y));
                    scratch.emb_on_curve.push(false);
                    scratch.emb_pts.push((c2x, c2y));
                    scratch.emb_on_curve.push(false);
                    scratch.emb_pts.push((x, y));
                    scratch.emb_on_curve.push(true);
                }
                ContourCmd::Close => {}
            }
        }
        let p_end = scratch.emb_pts.len();
        total_area += signed_area(&scratch.emb_pts[p_start..p_end]);
        scratch.emb_pt_ranges.push((p_start, p_end));
    }
    if total_area.abs() < 1e-5 {
        return (0, 0.0);
    }
    let sign = if total_area > 0.0 { 1.0f32 } else { -1.0f32 };
    let main_sign = f64::from(sign);
    let (gx0, gy0, gx1, gy1) = build_ray_grid_v2(scratch, main_sign);
    let max_t = 0.60 * (gx1 - gx0).hypot(gy1 - gy0).max(1.0);

    let mut checked = 0usize;
    let mut max_err = 0.0f64;
    let n_contours = scratch.in_contours.len();
    for ci in 0..n_contours {
        let (p_start, p_end) = scratch.emb_pt_ranges[ci];
        let n = p_end - p_start;
        if n < 2 {
            continue;
        }
        for i in 0..n {
            if !scratch.emb_on_curve[p_start + i] {
                continue;
            }
            let cur = scratch.emb_pts[p_start + i];
            let mut prev = cur;
            for step in 1..n {
                let p = scratch.emb_pts[p_start + ((i + n - step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    prev = p;
                    break;
                }
            }
            let mut next = cur;
            for step in 1..n {
                let p = scratch.emb_pts[p_start + ((i + step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 {
                    next = p;
                    break;
                }
            }
            if let (Some((ix, iy)), Some((ox_d, oy_d))) = (
                normalize_f32(cur.0 - prev.0, cur.1 - prev.1),
                normalize_f32(next.0 - cur.0, next.1 - cur.1),
            ) {
                let n1 = (sign * iy, -sign * ix);
                let n2 = (sign * oy_d, -sign * ox_d);
                let bx = n1.0 + n2.0;
                let by = n1.1 + n2.1;
                let blen = bx.hypot(by);
                let (ux, uy) = if blen > 1e-4 {
                    (f64::from(bx / blen), f64::from(by / blen))
                } else {
                    (f64::from(n1.0), f64::from(n1.1))
                };
                for inward in [true, false] {
                    let (rx, ry) = if inward { (-ux, -uy) } else { (ux, uy) };
                    let t_grid = cast_ray_fan_grid_v2(
                        scratch,
                        f64::from(cur.0),
                        f64::from(cur.1),
                        rx,
                        ry,
                        inward,
                        max_t,
                        u16::MAX,
                        0,
                        0,
                    );
                    let t_bf = cast_ray_fan_bruteforce_v2(
                        scratch,
                        f64::from(cur.0),
                        f64::from(cur.1),
                        rx,
                        ry,
                        inward,
                        max_t,
                        u16::MAX,
                        0,
                        0,
                    );
                    checked += 1;
                    match (t_grid, t_bf) {
                        (Some(a), Some(b)) => max_err = max_err.max((a - b).abs()),
                        (None, None) => {}
                        _ => max_err = max_err.max(999.0),
                    }
                }
            }
        }
    }
    (checked, max_err)
}

/// Compact em-normalized local outline geometry cached across rasterization sizes for
/// identical unhinted font instances under uniform isotropic transforms.
#[derive(Debug, Clone)]
pub struct CachedOutlineGeom {
    /// On-curve vertex local stroke widths in `em` units (`Q15`: `val / 32768.0` em, range `0..2 em`).
    pub w_em_q15: Vec<u16>,
    /// On-curve vertex local clearance in `em` units (`Q15`).
    pub c_em_q15: Vec<u16>,
    /// Curved-command midpoint outward clearance in `em` units (`Q15`).
    pub mid_c_em_q15: Vec<u16>,
    /// Per-contour detached-feature scale in `[0..255]` (`val / 255.0`), size-invariant in em space.
    pub c_scale_u8: Vec<u8>,
    /// Hydraulic stroke width in `em` units.
    pub w_hyd_em: f32,
    /// Global contour/hole clearance in `em` units.
    pub c_eff_em: f32,
    /// Exact number of contour commands the cache entry was built against (sanity guard).
    pub expected_cmds: usize,
}

impl CachedOutlineGeom {
    /// Approximate heap memory footprint of this cached glyph entry in bytes.
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        core::mem::size_of::<Self>()
            + (self.w_em_q15.capacity() + self.c_em_q15.capacity() + self.mid_c_em_q15.capacity())
                * core::mem::size_of::<u16>()
            + self.c_scale_u8.capacity()
    }
}

/// Cache key uniquely identifying an unhinted font glyph instance including all variation
/// coordinates (`wght`, `wdth`, `opsz`, `GRAD`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutlineGeomCacheKey {
    /// Stable caller-assigned font face identifier.
    pub font_id: u64,
    /// Glyph ID within the font face.
    pub glyph_id: u32,
    /// 64-bit hash of all normalized variation coordinates (must change whenever `wght`/`opsz`/etc. change).
    pub variation_hash: u64,
}

/// Compute a deterministic 64-bit FNV-1a hash over normalized F2Dot14 variation coordinates
/// (covering `wght`, `wdth`, `opsz`, `GRAD`, etc.) for [`OutlineGeomCacheKey`].
#[must_use]
pub fn hash_variation_coords(coords: &[i16]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &c in coords {
        let bytes = c.to_le_bytes();
        h ^= u64::from(bytes[0]);
        h = h.wrapping_mul(0x0100_0000_01b3);
        h ^= u64::from(bytes[1]);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Caller-owned, size-invariant local outline geometry cache for unhinted `AutoNeedV2` outlines.
///
/// Strictly bypassed/invalidated whenever:
/// - hinting is active (`is_hinted == true`),
/// - variation coordinates or optical sizing (`opsz`) change (`variation_hash` in key), or
/// - the 2x2 transform is anisotropic or sheared (`!is_transform_cache_eligible(...)`).
#[derive(Debug, Default, Clone)]
pub struct AutoNeedOutlineCache {
    entries: std::collections::HashMap<OutlineGeomCacheKey, CachedOutlineGeom>,
    hits: u64,
    misses: u64,
    bypasses: u64,
}

impl AutoNeedOutlineCache {
    /// Create an empty outline geometry cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` iff an outline drawn with `is_hinted` and 2x2 linear transform
    /// `[[m00, m01], [m10, m11]]` preserves Euclidean width/clearance linearity across sizes.
    ///
    /// Rejects hinted outlines, non-finite/singular transforms, anisotropic scaling (`>0.5%`
    /// aspect ratio mismatch), and non-orthogonal shear (`>1e-4`).
    #[must_use]
    pub fn is_transform_cache_eligible(
        is_hinted: bool,
        m00: f64,
        m01: f64,
        m10: f64,
        m11: f64,
    ) -> bool {
        if is_hinted
            || !m00.is_finite()
            || !m01.is_finite()
            || !m10.is_finite()
            || !m11.is_finite()
        {
            return false;
        }
        let s0 = m00.hypot(m10);
        let s1 = m01.hypot(m11);
        if s0 <= 1e-6 || s1 <= 1e-6 {
            return false;
        }
        if ((s0 / s1) - 1.0).abs() > 0.005 {
            return false;
        }
        let dot = (m00 * m01 + m10 * m11).abs();
        dot <= 1e-4 * s0 * s1
    }

    /// Number of cached glyph geometry entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total heap bytes used by cached entries (excluding hash-table bucket overhead).
    #[must_use]
    pub fn total_entry_bytes(&self) -> usize {
        self.entries.values().map(CachedOutlineGeom::memory_bytes).sum()
    }

    /// Cache statistics `(hits, misses, bypasses)`.
    #[must_use]
    pub fn stats(&self) -> (u64, u64, u64) {
        (self.hits, self.misses, self.bypasses)
    }

    /// Clear all cached entries and reset counters.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.hits = 0;
        self.misses = 0;
        self.bypasses = 0;
    }

    /// Invalidate all cached entries belonging to `font_id`.
    pub fn invalidate_font(&mut self, font_id: u64) {
        self.entries.retain(|k, _| k.font_id != font_id);
    }

    /// Lookup an existing cached entry by key.
    #[must_use]
    pub fn get(&self, key: &OutlineGeomCacheKey) -> Option<&CachedOutlineGeom> {
        self.entries.get(key)
    }
}

#[inline]
fn encode_em_q15(val_px: f64, ppem: f64) -> u16 {
    if !val_px.is_finite() || ppem <= 1e-4 {
        return u16::MAX;
    }
    let em = (val_px / ppem).clamp(0.0, 1.9999);
    (em * 32768.0 + 0.5).clamp(0.0, 65535.0) as u16
}

#[inline]
fn decode_em_q15(q15: u16, ppem: f64) -> f64 {
    (f64::from(q15) / 32768.0) * ppem
}

/// Hardened zero-allocation-in-steady-state per-vertex local-necessity emboldener for
/// `PgocMode::AutoNeedV2`.
///
/// Key hardening upgrades over `AutoNeed`:
/// - Uses the exact 12x12 spatial-grid DDA (`stride = 1`, zero subsampling).
/// - Excludes incident contour commands `(cmd_prev, cmd_next)` to prevent acute-corner self-hits.
/// - Casts explicit outward clearance rays at `QuadTo`/`CurveTo` midpoints `B(0.5)` to constrain
///   off-curve Bezier control points inside tight counters.
/// - Re-applies per-vertex `beta_clear * c_loc` clamping AFTER 2-pass contour smoothing (`0.0%`
///   clearance violations).
/// - Populates the compact 8x8 (64-byte) outline-derived local enhancement authority grid in
///   `sc.local_need_grid` (and 1-byte `sc.glyph_need_auth`) directly from Stage 1 geometry.
///
/// When `cached_in` is `Some`, replays em-normalized local widths/clearances scaled by `ppem`
/// with zero grid construction and zero ray-casting. When `record_out` is `Some`, records
/// the newly computed em-normalized geometry for cross-size caching.
#[allow(clippy::too_many_arguments)]
fn embolden_scratch_auto_need_v2(
    sc: &mut PgocScratch,
    params: &PgocParams,
    w_hyd: f64,
    c_eff: f64,
    ppem_for_cache: f64,
    cached_in: Option<&CachedOutlineGeom>,
    mut record_out: Option<&mut CachedOutlineGeom>,
) -> (f64, f64, u8) {
    sc.out_cmds.clear();
    sc.local_need_valid = false;
    sc.glyph_need_auth = 0;

    if params.strength <= 0.0 || sc.in_contours.is_empty() {
        sc.out_cmds.extend_from_slice(&sc.in_cmds);
        return (0.0, 0.0, 0);
    }

    sc.emb_pts.clear();
    sc.emb_on_curve.clear();
    sc.emb_cmd_prev.clear();
    sc.emb_cmd_next.clear();
    sc.emb_pt_ranges.clear();

    let mut total_area = 0.0f32;
    let (mut gx0, mut gx1, mut gy0, mut gy1) = (1e12f64, -1e12f64, 1e12f64, -1e12f64);

    let n_contours = sc.in_contours.len();
    for ci in 0..n_contours {
        let (cmd_s, cmd_e) = sc.in_contours[ci];
        let p_start = sc.emb_pts.len();

        // Count draw commands & whether implicit closing segment exists (matches build_ray_grid_v2).
        let mut start_pt = (0.0f64, 0.0f64);
        let mut cur_pt = (0.0f64, 0.0f64);
        let mut has_start = false;
        let mut draw_count = 0u16;
        for &cmd in &sc.in_cmds[cmd_s..cmd_e] {
            match cmd {
                ContourCmd::MoveTo(x, y) => {
                    start_pt = (f64::from(x), f64::from(y));
                    cur_pt = start_pt;
                    has_start = true;
                }
                ContourCmd::LineTo(x, y) => {
                    cur_pt = (f64::from(x), f64::from(y));
                    draw_count = draw_count.saturating_add(1);
                }
                ContourCmd::QuadTo(_, _, x, y) => {
                    cur_pt = (f64::from(x), f64::from(y));
                    draw_count = draw_count.saturating_add(1);
                }
                ContourCmd::CurveTo(_, _, _, _, x, y) => {
                    cur_pt = (f64::from(x), f64::from(y));
                    draw_count = draw_count.saturating_add(1);
                }
                ContourCmd::Close => {}
            }
        }
        let needs_close_seg = has_start && (cur_pt.0 - start_pt.0).hypot(cur_pt.1 - start_pt.1) > 1e-5;
        let total_cmds = if needs_close_seg {
            draw_count.saturating_add(1)
        } else {
            draw_count
        };
        let last_cmd = total_cmds.saturating_sub(1);

        let mut c_idx = 0u16;
        for &cmd in &sc.in_cmds[cmd_s..cmd_e] {
            match cmd {
                ContourCmd::MoveTo(x, y) => {
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    sc.emb_cmd_prev.push(last_cmd);
                    sc.emb_cmd_next.push(0);
                    gx0 = gx0.min(f64::from(x)); gx1 = gx1.max(f64::from(x));
                    gy0 = gy0.min(f64::from(y)); gy1 = gy1.max(f64::from(y));
                }
                ContourCmd::LineTo(x, y) => {
                    let next_c = if c_idx + 1 < total_cmds { c_idx + 1 } else { 0 };
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    sc.emb_cmd_prev.push(c_idx);
                    sc.emb_cmd_next.push(next_c);
                    c_idx = c_idx.saturating_add(1);
                    gx0 = gx0.min(f64::from(x)); gx1 = gx1.max(f64::from(x));
                    gy0 = gy0.min(f64::from(y)); gy1 = gy1.max(f64::from(y));
                }
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    let next_c = if c_idx + 1 < total_cmds { c_idx + 1 } else { 0 };
                    sc.emb_pts.push((cx, cy));
                    sc.emb_on_curve.push(false);
                    sc.emb_cmd_prev.push(c_idx);
                    sc.emb_cmd_next.push(c_idx);
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    sc.emb_cmd_prev.push(c_idx);
                    sc.emb_cmd_next.push(next_c);
                    c_idx = c_idx.saturating_add(1);
                    gx0 = gx0.min(f64::from(x)).min(f64::from(cx));
                    gx1 = gx1.max(f64::from(x)).max(f64::from(cx));
                    gy0 = gy0.min(f64::from(y)).min(f64::from(cy));
                    gy1 = gy1.max(f64::from(y)).max(f64::from(cy));
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    let next_c = if c_idx + 1 < total_cmds { c_idx + 1 } else { 0 };
                    sc.emb_pts.push((c1x, c1y));
                    sc.emb_on_curve.push(false);
                    sc.emb_cmd_prev.push(c_idx);
                    sc.emb_cmd_next.push(c_idx);
                    sc.emb_pts.push((c2x, c2y));
                    sc.emb_on_curve.push(false);
                    sc.emb_cmd_prev.push(c_idx);
                    sc.emb_cmd_next.push(c_idx);
                    sc.emb_pts.push((x, y));
                    sc.emb_on_curve.push(true);
                    sc.emb_cmd_prev.push(c_idx);
                    sc.emb_cmd_next.push(next_c);
                    c_idx = c_idx.saturating_add(1);
                    gx0 = gx0.min(f64::from(x)).min(f64::from(c1x)).min(f64::from(c2x));
                    gx1 = gx1.max(f64::from(x)).max(f64::from(c1x)).max(f64::from(c2x));
                    gy0 = gy0.min(f64::from(y)).min(f64::from(c1y)).min(f64::from(c2y));
                    gy1 = gy1.max(f64::from(y)).max(f64::from(c1y)).max(f64::from(c2y));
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
        return (0.0, 0.0, 0);
    }
    let sign = if total_area > 0.0 { 1.0f32 } else { -1.0f32 };
    let main_sign = f64::from(sign);

    // Build exact 12x12 DDA grid only on cache miss (0 ray-casts on cache hit!).
    let use_cache = cached_in
        .map(|c| c.expected_cmds == sc.in_cmds.len() && ppem_for_cache > 1e-4)
        .unwrap_or(false);
    let (bbox_x0, bbox_y0, bbox_x1, bbox_y1) = if !use_cache {
        build_ray_grid_v2(sc, main_sign)
    } else {
        (gx0, gy0, gx1, gy1)
    };
    let max_t = 0.60 * (bbox_x1 - bbox_x0).hypot(bbox_y1 - bbox_y0).max(1.0);
    let w_n = params.w0_px;

    let mut grid_need_sum = [0.0f32; 64];
    let mut grid_need_cnt = [0u16; 64];
    let bbox_w = (bbox_x1 - bbox_x0).max(1e-4);
    let bbox_h = (bbox_y1 - bbox_y0).max(1e-4);

    let mut splat_need = |px: f64, py: f64, need_val: f32| {
        let ux = (((px - bbox_x0) / bbox_w) * 7.999).clamp(0.0, 7.0) as usize;
        // Screen top-down: row 0 = bbox_y1 (top of glyph), row 7 = bbox_y0 (bottom).
        let vy = (((bbox_y1 - py) / bbox_h) * 7.999).clamp(0.0, 7.0) as usize;
        let idx = vy * 8 + ux;
        grid_need_sum[idx] += need_val;
        grid_need_cnt[idx] = grid_need_cnt[idx].saturating_add(1);
    };

    let mut sum_abs_ox = 0.0f64;
    let mut sum_abs_oy = 0.0f64;
    let mut sum_nx = 0.0f64;
    let mut sum_ny = 0.0f64;
    let mut cache_on_idx = 0usize;
    let mut cache_mid_idx = 0usize;
    sc.vw_samples.clear(); // Reuse scratch Vec<f64> to collect w_local samples for p25 glyph auth!

    if let Some(rec) = record_out.as_deref_mut() {
        rec.w_em_q15.clear();
        rec.c_em_q15.clear();
        rec.mid_c_em_q15.clear();
        rec.c_scale_u8.clear();
        for ci in 0..n_contours {
            let cs_v = sc.c_scale.get(ci).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            rec.c_scale_u8.push((cs_v * 255.0 + 0.5).clamp(0.0, 255.0) as u8);
        }
        rec.w_hyd_em = if ppem_for_cache > 1e-4 { (w_hyd / ppem_for_cache) as f32 } else { 0.0 };
        rec.c_eff_em = if ppem_for_cache > 1e-4 { (c_eff / ppem_for_cache) as f32 } else { 0.0 };
        rec.expected_cmds = sc.in_cmds.len();
    }

    for ci in 0..n_contours {
        let (cmd_s, cmd_e) = sc.in_contours[ci];
        let (p_start, p_end) = sc.emb_pt_ranges[ci];
        let n = p_end - p_start;
        if n < 2 {
            sc.out_cmds.extend_from_slice(&sc.in_cmds[cmd_s..cmd_e]);
            continue;
        }
        let cs = f64::from(sc.c_scale.get(ci).copied().unwrap_or(1.0));
        let ci_u16 = ci.min(u16::MAX as usize) as u16;

        sc.emb_deltas.clear();
        sc.emb_deltas.resize(n, -1.0f32);
        sc.emb_clear_caps.clear();
        sc.emb_clear_caps.resize(n, (params.beta_clear * c_eff * cs) as f32);
        sc.emb_w_locs.clear();
        sc.emb_w_locs.resize(n, w_hyd as f32);
        sc.emb_shifted.clear();

        // Step 1: Per-vertex outward bisector + miter + exact DDA ray-cast (incident edges excluded).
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

            let in_len = (cur.0 - prev.0).hypot(cur.1 - prev.1);
            let out_len = (next.0 - cur.0).hypot(next.1 - cur.1);
            let in_dir = normalize_f32(cur.0 - prev.0, cur.1 - prev.1);
            let out_dir = normalize_f32(next.0 - cur.0, next.1 - cur.1);
            let is_concave = match (in_dir, out_dir) {
                (Some((ix, iy)), Some((ox_d, oy_d))) => sign * (ix * oy_d - iy * ox_d) < -0.25,
                _ => false,
            };
            let concave_edge_cap = if is_concave {
                0.42 * in_len.min(out_len)
            } else {
                f32::INFINITY
            };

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
                let (w_loc, c_loc) = if use_cache {
                    let c_entry = cached_in.unwrap();
                    let wl = c_entry
                        .w_em_q15
                        .get(cache_on_idx)
                        .map(|&q| decode_em_q15(q, ppem_for_cache))
                        .unwrap_or(w_hyd);
                    let cl = c_entry
                        .c_em_q15
                        .get(cache_on_idx)
                        .map(|&q| decode_em_q15(q, ppem_for_cache).min(c_eff))
                        .unwrap_or(c_eff);
                    cache_on_idx += 1;
                    (wl, cl)
                } else {
                    let cmd_a = sc.emb_cmd_prev[p_start + i];
                    let cmd_b = sc.emb_cmd_next[p_start + i];
                    let wl = cast_ray_fan_grid_v2(
                        sc,
                        f64::from(cur.0),
                        f64::from(cur.1),
                        -ux_d,
                        -uy_d,
                        true,
                        max_t,
                        ci_u16,
                        cmd_a,
                        cmd_b,
                    )
                    .unwrap_or(w_hyd);
                    let cl = cast_ray_fan_grid_v2(
                        sc,
                        f64::from(cur.0),
                        f64::from(cur.1),
                        ux_d,
                        uy_d,
                        false,
                        max_t,
                        ci_u16,
                        cmd_a,
                        cmd_b,
                    )
                    .map(|v| v.min(c_eff))
                    .unwrap_or(c_eff);
                    if let Some(rec) = record_out.as_deref_mut() {
                        rec.w_em_q15.push(encode_em_q15(wl, ppem_for_cache));
                        rec.c_em_q15.push(encode_em_q15(cl, ppem_for_cache));
                    }
                    (wl, cl)
                };

                sc.emb_w_locs[i] = w_loc as f32;
                sc.vw_samples.push(w_loc);

                let need = auto_need_local_necessity(w_loc, w_n);
                let thin_ramp = 1.0 - (-(w_loc * w_loc) / (params.w_min_px * params.w_min_px)).exp();
                let raw = params.strength * params.delta_max_px * need * thin_ramp;
                let cap_thin = params.strength * params.rho_thin * w_loc;
                let mut d_edge = if cap_thin > 1e-6 {
                    cap_thin * (raw / cap_thin).tanh()
                } else {
                    0.0
                };
                let c_cap = ((params.beta_clear * c_loc * cs) as f32).min(concave_edge_cap);
                sc.emb_clear_caps[i] = c_cap;
                d_edge = (d_edge * cs).min(f64::from(c_cap));
                if d_edge < 0.004 {
                    d_edge = 0.0;
                }
                sc.emb_deltas[i] = d_edge as f32;
                let local_clear = ((c_loc - 0.55) / 0.85).clamp(0.0, 1.0);
                splat_need(f64::from(cur.0), f64::from(cur.1), (need * cs * local_clear) as f32);
            }
        }

        // Step 2: Constrain off-curve Bezier control points via explicit curve-midpoint outward
        // clearance rays B(0.5) AND neighbor endpoint caps, plus interpolate off-curve deltas.
        // Also splat intermediate samples along every draw command into the 8x8 local need grid.
        {
            let mut p_idx = 0usize;
            let mut prev_on_idx = 0usize;
            let mut prev_pt = (0.0f64, 0.0f64);
            let mut seg_cmd_idx = 0u16;
            for ci_cmd in cmd_s..cmd_e {
                let cmd = sc.in_cmds[ci_cmd];
                match cmd {
                    ContourCmd::MoveTo(x, y) => {
                        prev_on_idx = p_idx;
                        prev_pt = (f64::from(x), f64::from(y));
                        p_idx += 1;
                    }
                    ContourCmd::LineTo(x, y) => {
                        let end_idx = p_idx;
                        let p_end_pt = (f64::from(x), f64::from(y));
                        let n0 = (auto_need_local_necessity(f64::from(sc.emb_w_locs[prev_on_idx]), w_n) * cs) as f32;
                        let n1 = (auto_need_local_necessity(f64::from(sc.emb_w_locs[end_idx]), w_n) * cs) as f32;
                        for &(t, nt) in &[(0.25f64, 0.75 * n0 + 0.25 * n1), (0.50, 0.50 * (n0 + n1)), (0.75, 0.25 * n0 + 0.75 * n1)] {
                            splat_need(
                                prev_pt.0 + (p_end_pt.0 - prev_pt.0) * t,
                                prev_pt.1 + (p_end_pt.1 - prev_pt.1) * t,
                                nt,
                            );
                        }
                        prev_on_idx = end_idx;
                        prev_pt = p_end_pt;
                        p_idx += 1;
                        seg_cmd_idx = seg_cmd_idx.saturating_add(1);
                    }
                    ContourCmd::QuadTo(cx, cy, x, y) => {
                        let off_idx = p_idx;
                        let end_idx = p_idx + 1;
                        let c_pt = (f64::from(cx), f64::from(cy));
                        let p2 = (f64::from(x), f64::from(y));
                        let mid = (
                            0.25 * prev_pt.0 + 0.5 * c_pt.0 + 0.25 * p2.0,
                            0.25 * prev_pt.1 + 0.5 * c_pt.1 + 0.25 * p2.1,
                        );
                        let tx = p2.0 - prev_pt.0;
                        let ty = p2.1 - prev_pt.1;
                        let tlen = tx.hypot(ty);
                        let c_mid = if use_cache {
                            let c_entry = cached_in.unwrap();
                            let cm = c_entry
                                .mid_c_em_q15
                                .get(cache_mid_idx)
                                .map(|&q| decode_em_q15(q, ppem_for_cache).min(c_eff))
                                .unwrap_or(c_eff);
                            cache_mid_idx += 1;
                            cm
                        } else {
                            let cm = if tlen > 1e-5 {
                                let nx = main_sign * (ty / tlen);
                                let ny = -main_sign * (tx / tlen);
                                cast_ray_fan_grid_v2(
                                    sc, mid.0, mid.1, nx, ny, false, max_t, ci_u16, seg_cmd_idx, seg_cmd_idx,
                                )
                                .map(|v| v.min(c_eff))
                                .unwrap_or(c_eff)
                            } else {
                                c_eff
                            };
                            if let Some(rec) = record_out.as_deref_mut() {
                                rec.mid_c_em_q15.push(encode_em_q15(cm, ppem_for_cache));
                            }
                            cm
                        };
                        let cap_mid = (params.beta_clear * c_mid * cs) as f32;
                        let cap_off = sc.emb_clear_caps[prev_on_idx]
                            .min(sc.emb_clear_caps[end_idx])
                            .min(cap_mid);
                        sc.emb_clear_caps[off_idx] = cap_off;
                        let d_interp = 0.5 * (sc.emb_deltas[prev_on_idx].max(0.0) + sc.emb_deltas[end_idx].max(0.0));
                        sc.emb_deltas[off_idx] = d_interp.min(cap_off);

                        let n0 = (auto_need_local_necessity(f64::from(sc.emb_w_locs[prev_on_idx]), w_n) * cs) as f32;
                        let n1 = (auto_need_local_necessity(f64::from(sc.emb_w_locs[end_idx]), w_n) * cs) as f32;
                        let mid_clear = ((c_mid - 0.55) / 0.85).clamp(0.0, 1.0) as f32;
                        splat_need(mid.0, mid.1, 0.5 * (n0 + n1) * mid_clear);

                        prev_on_idx = end_idx;
                        prev_pt = p2;
                        p_idx += 2;
                        seg_cmd_idx = seg_cmd_idx.saturating_add(1);
                    }
                    ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                        let off1_idx = p_idx;
                        let off2_idx = p_idx + 1;
                        let end_idx = p_idx + 2;
                        let c1 = (f64::from(c1x), f64::from(c1y));
                        let c2 = (f64::from(c2x), f64::from(c2y));
                        let p3 = (f64::from(x), f64::from(y));
                        let mid = (
                            0.125 * prev_pt.0 + 0.375 * c1.0 + 0.375 * c2.0 + 0.125 * p3.0,
                            0.125 * prev_pt.1 + 0.375 * c1.1 + 0.375 * c2.1 + 0.125 * p3.1,
                        );
                        let tx = 0.75 * ((c2.0 + p3.0) - (prev_pt.0 + c1.0));
                        let ty = 0.75 * ((c2.1 + p3.1) - (prev_pt.1 + c1.1));
                        let tlen = tx.hypot(ty);
                        let c_mid = if use_cache {
                            let c_entry = cached_in.unwrap();
                            let cm = c_entry
                                .mid_c_em_q15
                                .get(cache_mid_idx)
                                .map(|&q| decode_em_q15(q, ppem_for_cache).min(c_eff))
                                .unwrap_or(c_eff);
                            cache_mid_idx += 1;
                            cm
                        } else {
                            let cm = if tlen > 1e-5 {
                                let nx = main_sign * (ty / tlen);
                                let ny = -main_sign * (tx / tlen);
                                cast_ray_fan_grid_v2(
                                    sc, mid.0, mid.1, nx, ny, false, max_t, ci_u16, seg_cmd_idx, seg_cmd_idx,
                                )
                                .map(|v| v.min(c_eff))
                                .unwrap_or(c_eff)
                            } else {
                                c_eff
                            };
                            if let Some(rec) = record_out.as_deref_mut() {
                                rec.mid_c_em_q15.push(encode_em_q15(cm, ppem_for_cache));
                            }
                            cm
                        };
                        let cap_mid = (params.beta_clear * c_mid * cs) as f32;
                        let cap_off = sc.emb_clear_caps[prev_on_idx]
                            .min(sc.emb_clear_caps[end_idx])
                            .min(cap_mid);
                        sc.emb_clear_caps[off1_idx] = cap_off;
                        sc.emb_clear_caps[off2_idx] = cap_off;
                        let d0 = sc.emb_deltas[prev_on_idx].max(0.0);
                        let d1 = sc.emb_deltas[end_idx].max(0.0);
                        sc.emb_deltas[off1_idx] = (d0 * (2.0 / 3.0) + d1 * (1.0 / 3.0)).min(cap_off);
                        sc.emb_deltas[off2_idx] = (d0 * (1.0 / 3.0) + d1 * (2.0 / 3.0)).min(cap_off);

                        let n0 = (auto_need_local_necessity(f64::from(sc.emb_w_locs[prev_on_idx]), w_n) * cs) as f32;
                        let n1 = (auto_need_local_necessity(f64::from(sc.emb_w_locs[end_idx]), w_n) * cs) as f32;
                        let mid_clear = ((c_mid - 0.55) / 0.85).clamp(0.0, 1.0) as f32;
                        splat_need(mid.0, mid.1, 0.5 * (n0 + n1) * mid_clear);

                        prev_on_idx = end_idx;
                        prev_pt = p3;
                        p_idx += 3;
                        seg_cmd_idx = seg_cmd_idx.saturating_add(1);
                    }
                    ContourCmd::Close => {}
                }
            }
        }

        // Fill any remaining uninitialized negative deltas safely (degenerate zero-length vertices).
        for i in 0..n {
            if sc.emb_deltas[i] < 0.0 {
                sc.emb_deltas[i] = 0.0;
            }
        }

        // Step 3: 2 passes of circular (0.25, 0.50, 0.25) smoothing for C1-smooth stem->hairline
        // transitions, followed by STRICT post-smoothing local clearance re-clamping (0% violations).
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
        for i in 0..n {
            let miter_len = sc.emb_shifted[i].0.hypot(sc.emb_shifted[i].1).max(1.0);
            let eff_cap = sc.emb_clear_caps[i] / miter_len;
            let clamped = sc.emb_deltas[i].min(eff_cap);
            sc.emb_deltas[i] = if clamped < 0.004 { 0.0 } else { clamped };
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
                sum_abs_ox += f64::from(ox.abs());
                sum_abs_oy += f64::from(oy.abs());
                sum_nx += f64::from(mx.abs());
                sum_ny += f64::from(my.abs());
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

    // Finalize compact 8x8 outline-derived local authority map & 1-byte glyph-level authority.
    let w_p25 = if sc.vw_samples.is_empty() {
        w_hyd
    } else {
        sc.vw_samples.sort_by(f64::total_cmp);
        sc.vw_samples[sc.vw_samples.len() / 4]
    };
    let need_p25 = auto_need_local_necessity(w_p25, w_n);
    let clear_auth = ((c_eff - 0.55) / 0.85).clamp(0.0, 1.0);
    let thin_auth = ((w_p25 - 0.40) / 0.70).clamp(0.25, 1.0);
    let base_auth = (clear_auth * thin_auth).clamp(0.0, 1.0);
    let base_auth_u8 = (base_auth * 255.0).round() as u8;
    sc.glyph_need_auth = (base_auth * need_p25 * 255.0).round().clamp(0.0, 255.0) as u8;

    let mut filled = [false; 64];
    let mut grid_u8 = [0u8; 64];
    for i in 0..64 {
        if grid_need_cnt[i] > 0 {
            let avg = (grid_need_sum[i] / f32::from(grid_need_cnt[i])).clamp(0.0, 1.0);
            grid_u8[i] = (avg * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            filled[i] = true;
        }
    }
    // 3 passes of 4-neighbor average flood-fill for empty interior cells (zero heap).
    for _ in 0..3 {
        let prev_g = grid_u8;
        let prev_f = filled;
        for gy in 0..8usize {
            for gx in 0..8usize {
                let idx = gy * 8 + gx;
                if prev_f[idx] {
                    continue;
                }
                let mut sum = 0u32;
                let mut cnt = 0u32;
                if gx > 0 && prev_f[idx - 1] { sum += u32::from(prev_g[idx - 1]); cnt += 1; }
                if gx + 1 < 8 && prev_f[idx + 1] { sum += u32::from(prev_g[idx + 1]); cnt += 1; }
                if gy > 0 && prev_f[idx - 8] { sum += u32::from(prev_g[idx - 8]); cnt += 1; }
                if gy + 1 < 8 && prev_f[idx + 8] { sum += u32::from(prev_g[idx + 8]); cnt += 1; }
                if cnt > 0 {
                    grid_u8[idx] = ((sum + cnt / 2) / cnt) as u8;
                    filled[idx] = true;
                }
            }
        }
    }
    let fallback_u8 = (need_p25 * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    for i in 0..64 {
        if !filled[i] {
            grid_u8[i] = fallback_u8;
        }
    }
    sc.local_need_grid = grid_u8;
    sc.local_need_valid = true;

    let mean_dx = if sum_nx > 1e-4 { 2.0 * (sum_abs_ox / sum_nx) } else { 0.0 };
    let mean_dy = if sum_ny > 1e-4 { 2.0 * (sum_abs_oy / sum_ny) } else { 0.0 };
    (mean_dx, mean_dy, base_auth_u8)
}

/// Apply `PgocMode::AutoNeedV2` using an optional cross-size unhinted [`AutoNeedOutlineCache`].
///
/// Strictly enforces invalidation: if `!AutoNeedOutlineCache::is_transform_cache_eligible(...)`
/// or `ppem <= 0.0`, the cache is bypassed cleanly and full Stage 1 ray-casting runs directly.
#[allow(clippy::too_many_arguments)]
pub fn compensate_auto_need_v2_cached(
    contours: &[Vec<ContourCmd>],
    params: &PgocParams,
    ppem: f64,
    key: OutlineGeomCacheKey,
    is_hinted: bool,
    transform_2x2: (f64, f64, f64, f64),
    cache: &mut AutoNeedOutlineCache,
    scratch: &mut PgocScratch,
) -> Result<PgocResult, PgocError> {
    params.validate()?;
    scratch.load_slice_contours(contours);
    if scratch.in_contours.is_empty()
        || params.strength <= 0.0
        || params.force_bypass
        || params.pixel_grid_bypass
    {
        scratch.out_cmds.clear();
        scratch.out_cmds.extend_from_slice(&scratch.in_cmds);
        return Ok(PgocResult {
            bypassed: true,
            ..PgocResult::default()
        });
    }

    let eligible = ppem.is_finite()
        && ppem > 0.0
        && AutoNeedOutlineCache::is_transform_cache_eligible(
            is_hinted,
            transform_2x2.0,
            transform_2x2.1,
            transform_2x2.2,
            transform_2x2.3,
        );

    if eligible {
        if let Some(entry) = cache.entries.get(&key) {
            if entry.expected_cmds == scratch.in_cmds.len()
                && entry.c_scale_u8.len() == scratch.in_contours.len()
            {
                // True zero-analysis cache hit: skip flattening, H/V pairing, c_eff, grid build,
                // and all ray-casting! Replay em-normalized geometry scaled linearly by `ppem`.
                scratch.c_scale.clear();
                for &cs_u8 in &entry.c_scale_u8 {
                    scratch.c_scale.push(f32::from(cs_u8) / 255.0);
                }
                let w_hyd = f64::from(entry.w_hyd_em) * ppem;
                let c_eff = f64::from(entry.c_eff_em) * ppem;
                let (mdx, mdy, auth) = embolden_scratch_auto_need_v2(
                    scratch,
                    params,
                    w_hyd,
                    c_eff,
                    ppem,
                    Some(entry),
                    None,
                );
                cache.hits += 1;
                return Ok(PgocResult {
                    dx_px: (mdx * 64.0).round() / 64.0,
                    dy_px: (mdy * 64.0).round() / 64.0,
                    w_x: w_hyd,
                    w_y: w_hyd,
                    w_hyd,
                    c_eff,
                    f_grid: 0.0,
                    coverage_auth: auth,
                    bypassed: false,
                    scratch_overflow: false,
                    fallback_hydraulic: false,
                });
            }
        }
    } else {
        cache.bypasses += 1;
    }

    let st = analyze_scratch_input(false, true, scratch)?;
    if st.scratch_overflow || st.degenerate {
        scratch.out_cmds.clear();
        scratch.out_cmds.extend_from_slice(&scratch.in_cmds);
        return Ok(PgocResult {
            bypassed: true,
            scratch_overflow: st.scratch_overflow,
            ..PgocResult::default()
        });
    }

    let (mdx, mdy, auth) = if eligible {
        let mut rec = CachedOutlineGeom {
            w_em_q15: Vec::with_capacity(64),
            c_em_q15: Vec::with_capacity(64),
            mid_c_em_q15: Vec::with_capacity(32),
            c_scale_u8: Vec::with_capacity(scratch.in_contours.len()),
            w_hyd_em: 0.0,
            c_eff_em: 0.0,
            expected_cmds: 0,
        };
        let out = embolden_scratch_auto_need_v2(
            scratch,
            params,
            st.w_hyd,
            st.c_eff,
            ppem,
            None,
            Some(&mut rec),
        );
        rec.w_em_q15.shrink_to_fit();
        rec.c_em_q15.shrink_to_fit();
        rec.mid_c_em_q15.shrink_to_fit();
        rec.c_scale_u8.shrink_to_fit();
        cache.entries.insert(key, rec);
        cache.misses += 1;
        out
    } else {
        embolden_scratch_auto_need_v2(scratch, params, st.w_hyd, st.c_eff, 0.0, None, None)
    };

    Ok(PgocResult {
        dx_px: (mdx * 64.0).round() / 64.0,
        dy_px: (mdy * 64.0).round() / 64.0,
        w_x: st.w_hyd,
        w_y: st.w_hyd,
        w_hyd: st.w_hyd,
        c_eff: st.c_eff,
        f_grid: st.f_grid,
        coverage_auth: auth,
        bypassed: false,
        scratch_overflow: false,
        fallback_hydraulic: false,
    })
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
    let auto_need_v2 = params.mode == PgocMode::AutoNeedV2;

    if unified_auto && params.ppem >= 56.0 - 1e-4 {
        return Ok(PgocResult {
            bypassed: true,
            ..PgocResult::default()
        });
    }

    let st = analyze_scratch_input(
        params.mode == PgocMode::Pgoc || unified_auto || auto_need,
        unified_auto || auto_need || auto_need_v2,
        scratch,
    )?;
    if st.scratch_overflow || st.degenerate {
        return Ok(PgocResult {
            bypassed: true,
            scratch_overflow: st.scratch_overflow,
            ..PgocResult::default()
        });
    }

    let (dx_edge, dy_edge, coverage_auth) = if auto_need_v2 {
        // Hardened AutoNeedV2 computes exact per-vertex local widths, clearance, and
        // outline-derived Stage 2 authority directly inside `embolden_scratch_auto_need_v2`.
        let clear_auth = ((st.c_eff - 0.55) / 0.85).clamp(0.0, 1.0);
        let thin_auth = ((st.w_hyd - 0.40) / 0.70).clamp(0.25, 1.0);
        (0.0, 0.0, ((clear_auth * thin_auth).clamp(0.0, 1.0) * 255.0).round() as u8)
    } else if auto_need {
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

/// Hardened `AutoNeedV2` Stage 2 coverage polish reusing the compact 8x8 (64-byte)
/// outline-derived local enhancement authority grid from `scratch.local_need_grid`.
///
/// Zero bitmap snapshot copy, zero 4-direction ray-marching, zero floating-point math per
/// pixel, 100% phase-invariant necessity across all 16 subpixel phases & stroke angles, and
/// zero `<2 px` parallel-stroke valley bleed.
fn polish_grayscale_bitmap_auto_need_v2(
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

    // Find tight non-zero ink bounding box so arbitrary bitmap padding/margins never skew mapping.
    let (mut bx0, mut bx1, mut by0, mut by1) = (width, 0usize, rows, 0usize);
    for y in 0..rows {
        let row = &buf[y * stride..y * stride + width];
        for (x, &v) in row.iter().enumerate() {
            if v != 0 {
                if x < bx0 { bx0 = x; }
                if x > bx1 { bx1 = x; }
                if y < by0 { by0 = y; }
                if y > by1 { by1 = y; }
            }
        }
    }
    if bx0 > bx1 || by0 > by1 {
        return;
    }

    let span_x = (bx1 - bx0).max(1);
    let span_y = (by1 - by0).max(1);
    let use_grid = scratch.local_need_valid;
    let grid = scratch.local_need_grid;
    let fallback_need = i32::from(scratch.glyph_need_auth);

    scratch.polish_row_prev.clear();
    scratch.polish_row_prev.resize(width, 0u8);
    scratch.polish_row_cur.clear();
    scratch.polish_row_cur.extend_from_slice(&buf[..width]);

    for y in 0..rows {
        let next_start = (y + 1) * stride;
        let has_next = y + 1 < rows;
        let dst_start = y * stride;

        // Precompute vertical bilinear coordinate in [0..7*256] once per row.
        let v_q8 = if y <= by0 {
            0usize
        } else if y >= by1 {
            7 * 256
        } else {
            ((y - by0) * (7 * 256)) / span_y
        };
        let gy0 = (v_q8 >> 8).min(6);
        let gy1 = gy0 + 1;
        let fy = (v_q8 - (gy0 << 8)) as i32;
        let row0 = gy0 * 8;
        let row1 = gy1 * 8;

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

            let g_need = if use_grid {
                let u_q8 = if x <= bx0 {
                    0usize
                } else if x >= bx1 {
                    7 * 256
                } else {
                    ((x - bx0) * (7 * 256)) / span_x
                };
                let gx0 = (u_q8 >> 8).min(6);
                let gx1 = gx0 + 1;
                let fx = (u_q8 - (gx0 << 8)) as i32;
                let c00 = i32::from(grid[row0 + gx0]);
                let c10 = i32::from(grid[row0 + gx1]);
                let c01 = i32::from(grid[row1 + gx0]);
                let c11 = i32::from(grid[row1 + gx1]);
                let top = c00 + (((c10 - c00) * fx) >> 8);
                let bot = c01 + (((c11 - c01) * fx) >> 8);
                let val = top + (((bot - top) * fy) >> 8);
                // Map [0..255] -> [0..256]
                val + (val >> 7)
            } else {
                fallback_need + (fallback_need >> 7)
            };
            if g_need <= 0 {
                continue;
            }

            let conc = (c * (255 - c) + 127) / 255;
            let guard_q8 = (((gv * gc) >> 8) * g_need) >> 8;
            let boost = (eff_q8 * guard_q8 * conc + 32_768) >> 16;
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

/// Apply the simpler 1-byte glyph-level authority Stage 2 polish (identical inner loop to
/// `PgocMode::Auto` using `scratch.glyph_need_auth()`) for direct Stage 2 ablation studies.
pub fn polish_grayscale_bitmap_glyph_authority(
    buf: &mut [u8],
    width: usize,
    rows: usize,
    stride: usize,
    params: &PgocParams,
    glyph_auth: u8,
    scratch: &mut PgocScratch,
) {
    let mut p = *params;
    p.mode = PgocMode::Auto;
    polish_grayscale_bitmap(buf, width, rows, stride, &p, glyph_auth, scratch);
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
/// modulated pixel-by-pixel by the 4-orientation bitmap cross-section width `N(W_local)`.
/// In `PgocMode::AutoNeedV2`, reuses the compact 8x8 (64-byte) outline-derived local authority
/// grid computed in Stage 1 (`scratch.local_need_grid`), eliminating bitmap ray-marching.
pub fn polish_grayscale_bitmap(
    buf: &mut [u8],
    width: usize,
    rows: usize,
    stride: usize,
    params: &PgocParams,
    auth: u8,
    scratch: &mut PgocScratch,
) {
    if (params.mode != PgocMode::Auto
        && params.mode != PgocMode::AutoNeed
        && params.mode != PgocMode::AutoNeedV2)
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

    if params.mode == PgocMode::AutoNeedV2 {
        polish_grayscale_bitmap_auto_need_v2(buf, width, rows, stride, params, auth, scratch);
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
    } else if params.mode == PgocMode::AutoNeedV2 && params.strength > 0.0 {
        let (mdx, mdy, auth) =
            embolden_scratch_auto_need_v2(scratch, params, res.w_hyd, res.c_eff, 0.0, None, None);
        res.dx_px = (mdx * 64.0).round() / 64.0;
        res.dy_px = (mdy * 64.0).round() / 64.0;
        res.coverage_auth = auth;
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
        compute_result_from_scratch, embolden_scratch_auto_need, embolden_scratch_auto_need_v2,
        embolden_scratch_in_place,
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
            } else if self.params.mode == PgocMode::AutoNeedV2 && self.params.strength > 0.0 {
                let (mdx, mdy, auth) = embolden_scratch_auto_need_v2(
                    self.scratch,
                    &self.params,
                    res.w_hyd,
                    res.c_eff,
                    0.0,
                    None,
                    None,
                );
                res.dx_px = (mdx * 64.0).round() / 64.0;
                res.dy_px = (mdy * 64.0).round() / 64.0;
                res.coverage_auth = auth;
                &self.scratch.out_cmds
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
