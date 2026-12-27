//! Pure-Rust WebAssembly engine for the Clearstem WebGPU Typography Playground.
//!
//! Responsibilities:
//! 1. Manage uploaded or bundled TrueType / OpenType / Variable Font files (`wght` axis).
//! 2. Perform real OpenType text shaping via `harfrust` (kerning, ligatures, mark positioning,
//!    Arabic RTL contextual joining, line wrapping).
//! 3. Extract unhinted glyph outlines via `skrifa`, run Clearstem PGOC v2 (`Auto`, `Pgoc`,
//!    `Hydraulic`, `Linear_HDR_Unified`, `Off`) using a persistent reusable `PgocScratch`,
//!    and flatten quadratic/cubic curves into closed contour line segments.
//! 4. Pack paired `(Stock, Clearstem)` glyph tiles into an A8 atlas with `8x8` GPU dispatch
//!    work-blocks and export zero-copy `#[repr(C)]` buffers directly for WebGPU upload.
//! 5. Provide an exact analytical trapezoid-area CPU rasterizer + Stage 2 polish fallback
//!    (matching the WGSL compute shaders pixel-for-pixel) for browsers without WebGPU and
//!    for bit-exact CPU-vs-WebGPU verification.

use std::cell::RefCell;
use std::collections::HashMap;
use std::slice;

use clearstem::linear_hdr::{
    LinearHdrCacheMode, LinearHdrParams, condition_linear_hdr_mask_with_mode,
    linear_hdr_outline_params,
};
use clearstem::pgoc::{
    PgocMode, PgocParams, PgocPen, PgocResult, PgocScratch, detect_face_pixel_grid,
    polish_grayscale_bitmap,
};
use harfrust::{Buffer as HrBuffer, Direction as HrDirection, Font as HrFont, ShapeOptions, ShaperFont};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::Tag;
use skrifa::{FontRef, GlyphId, MetadataProvider};

const MAX_FONT_SLOTS: usize = 8;
const ATLAS_WIDTH: u32 = 1024;
const ATLAS_MAX_HEIGHT: u32 = 2048;
const MAX_TILE_DIM: u32 = 512;
const FLATTEN_TOL_PX: f32 = 0.035;

/// Flattened contour segment in tile-local Y-down pixel coordinates (16 bytes = `vec4<f32>`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Segment {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// GPU tile metadata (32 bytes = 8 x `u32`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TileMeta {
    pub atlas_x: u32,
    pub atlas_y: u32,
    pub w: u32,
    pub h: u32,
    pub seg_start: u32,
    pub seg_count: u32,
    pub eff_q8: u32,
    /// bit 0: is_clearstem, bit 1: use_linear_hdr_stage2, bits 8..15: coverage_auth
    pub flags: u32,
}

/// 8x8 pixel work-block for single-dispatch WebGPU compute rasterization & polish (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TileBlock {
    pub tile_idx: u32,
    pub block_x: u32,
    pub block_y: u32,
    pub _pad: u32,
}

/// Positioned glyph quad referencing paired Stock and Clearstem atlas tiles (48 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct QuadInstance {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub stock_ax: u32,
    pub stock_ay: u32,
    pub cs_ax: u32,
    pub cs_ay: u32,
    pub diag_idx: u32,
    pub codepoint: u32,
    pub stock_tile_idx: u32,
    pub cs_tile_idx: u32,
}

/// Per-unique-glyph PGOC diagnostic telemetry for the Glyph Inspector (64 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct GlyphDiag {
    pub glyph_id: u32,
    pub codepoint: u32,
    pub stock_tile_idx: u32,
    pub cs_tile_idx: u32,
    pub w_x: f32,
    pub w_y: f32,
    pub w_hyd: f32,
    pub c_eff: f32,
    pub dx_px: f32,
    pub dy_px: f32,
    pub f_grid: f32,
    pub ppem: f32,
    pub coverage_auth: u32,
    pub eff_q8: u32,
    /// bit 0: bypassed, bit 1: pixel_grid_strike, bit 2: fallback_hydraulic, bit 3: scratch_overflow
    pub flags: u32,
    /// `(tile_w << 16) | tile_h`
    pub tile_w_h: u32,
}

/// Summary metadata for the last layout pass (64 bytes = 16 x `u32`/`f32`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LayoutSummary {
    pub atlas_w: u32,
    pub atlas_h: u32,
    pub tile_count: u32,
    pub block_count: u32,
    pub segment_count: u32,
    pub quad_count: u32,
    pub diag_count: u32,
    pub pixel_grid_strike: u32,
    pub content_height_px: f32,
    pub mean_f_grid: f32,
    pub line_count: u32,
    pub mode: u32,
    pub ascender_px: f32,
    pub descender_px: f32,
    pub line_height_px: f32,
    pub reserved: u32,
}

/// Font axis and metadata summary written on `load_font` (32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct FontMeta {
    pub num_glyphs: u32,
    pub units_per_em: u32,
    pub has_wght: u32,
    pub wght_min: f32,
    pub wght_def: f32,
    pub wght_max: f32,
    pub is_cff: u32,
    pub valid: u32,
}

struct LoadedFont {
    bytes: Vec<u8>,
    hr_font: HrFont,
    meta: FontMeta,
}

struct EngineState {
    fonts: [Option<LoadedFont>; MAX_FONT_SLOTS],
    scratch: PgocScratch,
    segments: Vec<Segment>,
    tiles: Vec<TileMeta>,
    blocks: Vec<TileBlock>,
    quads: Vec<QuadInstance>,
    diags: Vec<GlyphDiag>,
    summary: LayoutSummary,
    font_meta: FontMeta,
    // CPU fallback atlas (raw + polished)
    cpu_raw_atlas: Vec<u8>,
    cpu_polished_atlas: Vec<u8>,
}

impl Default for EngineState {
    fn default() -> Self {
        Self {
            fonts: std::array::from_fn(|_| None),
            scratch: PgocScratch::default(),
            segments: Vec::new(),
            tiles: Vec::new(),
            blocks: Vec::new(),
            quads: Vec::new(),
            diags: Vec::new(),
            summary: LayoutSummary::default(),
            font_meta: FontMeta::default(),
            cpu_raw_atlas: Vec::new(),
            cpu_polished_atlas: Vec::new(),
        }
    }
}

thread_local! {
    static ENGINE: RefCell<EngineState> = RefCell::new(EngineState::default());
}

/// Flattening outline pen collecting Y-up closed contour segments + tight bounding box.
struct FlattenPen {
    segs: Vec<Segment>,
    cur_x: f32,
    cur_y: f32,
    start_x: f32,
    start_y: f32,
    has_contour: bool,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl FlattenPen {
    fn new() -> Self {
        Self {
            segs: Vec::with_capacity(64),
            cur_x: 0.0,
            cur_y: 0.0,
            start_x: 0.0,
            start_y: 0.0,
            has_contour: false,
            min_x: f32::INFINITY,
            min_y: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            max_y: f32::NEG_INFINITY,
        }
    }

    #[inline]
    fn include_pt(&mut self, x: f32, y: f32) {
        if x.is_finite() && y.is_finite() {
            self.min_x = self.min_x.min(x);
            self.min_y = self.min_y.min(y);
            self.max_x = self.max_x.max(x);
            self.max_y = self.max_y.max(y);
        }
    }

    #[inline]
    fn push_seg(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        if (x1 - x0).abs() > 1e-6 || (y1 - y0).abs() > 1e-6 {
            self.include_pt(x0, y0);
            self.include_pt(x1, y1);
            self.segs.push(Segment { x0, y0, x1, y1 });
        }
    }

    fn flatten_quad(&mut self, x0: f32, y0: f32, cx: f32, cy: f32, x1: f32, y1: f32, depth: u8) {
        let mx = 0.5 * (x0 + x1);
        let my = 0.5 * (y0 + y1);
        let dx = cx - mx;
        let dy = cy - my;
        // Max deviation of quadratic Bezier from its chord is 0.5 * dist(c, midpoint).
        if depth >= 7 || (dx * dx + dy * dy) <= (2.0 * FLATTEN_TOL_PX) * (2.0 * FLATTEN_TOL_PX) {
            self.push_seg(x0, y0, x1, y1);
            return;
        }
        let q0x = 0.5 * (x0 + cx);
        let q0y = 0.5 * (y0 + cy);
        let q1x = 0.5 * (cx + x1);
        let q1y = 0.5 * (cy + y1);
        let rx = 0.5 * (q0x + q1x);
        let ry = 0.5 * (q0y + q1y);
        self.flatten_quad(x0, y0, q0x, q0y, rx, ry, depth + 1);
        self.flatten_quad(rx, ry, q1x, q1y, x1, y1, depth + 1);
    }

    fn flatten_cubic(
        &mut self,
        x0: f32,
        y0: f32,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x1: f32,
        y1: f32,
        depth: u8,
    ) {
        let d1x = 3.0 * c1x - 2.0 * x0 - x1;
        let d1y = 3.0 * c1y - 2.0 * y0 - y1;
        let d2x = 3.0 * c2x - x0 - 2.0 * x1;
        let d2y = 3.0 * c2y - y0 - 2.0 * y1;
        let err_sq = (d1x * d1x + d1y * d1y).max(d2x * d2x + d2y * d2y);
        let limit = 16.0 * FLATTEN_TOL_PX * FLATTEN_TOL_PX;
        if depth >= 7 || err_sq <= limit {
            self.push_seg(x0, y0, x1, y1);
            return;
        }
        let m01x = 0.5 * (x0 + c1x);
        let m01y = 0.5 * (y0 + c1y);
        let m12x = 0.5 * (c1x + c2x);
        let m12y = 0.5 * (c1y + c2y);
        let m23x = 0.5 * (c2x + x1);
        let m23y = 0.5 * (c2y + y1);
        let m012x = 0.5 * (m01x + m12x);
        let m012y = 0.5 * (m01y + m12y);
        let m123x = 0.5 * (m12x + m23x);
        let m123y = 0.5 * (m12y + m23y);
        let rx = 0.5 * (m012x + m123x);
        let ry = 0.5 * (m012y + m123y);
        self.flatten_cubic(x0, y0, m01x, m01y, m012x, m012y, rx, ry, depth + 1);
        self.flatten_cubic(rx, ry, m123x, m123y, m23x, m23y, x1, y1, depth + 1);
    }

    fn finish_open(&mut self) {
        if self.has_contour {
            self.push_seg(self.cur_x, self.cur_y, self.start_x, self.start_y);
            self.has_contour = false;
        }
    }
}

impl OutlinePen for FlattenPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_open();
        self.cur_x = x;
        self.cur_y = y;
        self.start_x = x;
        self.start_y = y;
        self.has_contour = true;
        self.include_pt(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push_seg(self.cur_x, self.cur_y, x, y);
        self.cur_x = x;
        self.cur_y = y;
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.flatten_quad(self.cur_x, self.cur_y, cx0, cy0, x, y, 0);
        self.cur_x = x;
        self.cur_y = y;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.flatten_cubic(self.cur_x, self.cur_y, cx0, cy0, cx1, cy1, x, y, 0);
        self.cur_x = x;
        self.cur_y = y;
    }

    fn close(&mut self) {
        self.finish_open();
    }
}

struct ShelfPacker {
    cur_x: u32,
    cur_y: u32,
    row_h: u32,
    max_w: u32,
    max_h: u32,
}

impl ShelfPacker {
    fn new(max_w: u32, max_h: u32) -> Self {
        Self {
            cur_x: 0,
            cur_y: 0,
            row_h: 0,
            max_w,
            max_h,
        }
    }

    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0 || h == 0 || w > self.max_w || h > self.max_h {
            return None;
        }
        // 1px spacing between tiles for extra visual cleanliness (shaders also clamp to tile rect)
        let pw = w + 1;
        let ph = h + 1;
        if self.cur_x + pw > self.max_w {
            self.cur_x = 0;
            self.cur_y = self.cur_y.saturating_add(self.row_h);
            self.row_h = 0;
        }
        if self.cur_y + ph > self.max_h {
            return None;
        }
        let pos = (self.cur_x, self.cur_y);
        self.cur_x += pw;
        self.row_h = self.row_h.max(ph);
        Some(pos)
    }

    fn used_height(&self) -> u32 {
        let h = self.cur_y.saturating_add(self.row_h).max(64);
        // Round up to multiple of 64 for clean GPU alignment
        ((h + 63) & !63).min(self.max_h)
    }
}

fn has_rtl_chars(s: &str) -> bool {
    s.chars().any(|c| {
        let u = c as u32;
        (0x0590..=0x08FF).contains(&u)
            || (0xFB1D..=0xFDFF).contains(&u)
            || (0xFE70..=0xFEFF).contains(&u)
    })
}

fn compute_eff_q8(beta_strength: f32, coverage_auth: u8) -> u32 {
    let bs = beta_strength.clamp(0.0, 1.0);
    ((bs * f32::from(coverage_auth) * (256.0 / 255.0) + 0.5).floor()) as u32
}

/// Exact analytical signed horizontal trapezoid-area coverage for pixel `(px, py)`.
/// Matches `rasterize_glyph_a8` in `shaders.wgsl` identically.
#[inline]
pub fn analytic_pixel_coverage(segs: &[Segment], px: f32, py: f32) -> u8 {
    let mut area = 0.0f32;
    let py1 = py + 1.0;

    for s in segs {
        let (xa, ya, xb, yb, dir) = if s.y1 > s.y0 {
            (s.x0, s.y0, s.x1, s.y1, 1.0f32)
        } else if s.y0 > s.y1 {
            (s.x1, s.y1, s.x0, s.y0, -1.0f32)
        } else {
            continue;
        };

        if yb <= py || ya >= py1 {
            continue;
        }
        let dy_full = yb - ya;
        if dy_full <= 1e-7 {
            continue;
        }
        let cy0 = ya.max(py);
        let cy1 = yb.min(py1);
        let h = cy1 - cy0;
        if h <= 1e-7 {
            continue;
        }
        let inv_dy = 1.0 / dy_full;
        let dx_full = xb - xa;
        let rx0 = (xa + dx_full * ((cy0 - ya) * inv_dy)) - px;
        let rx1 = (xa + dx_full * ((cy1 - ya) * inv_dy)) - px;

        let contrib = if rx0 <= 0.0 && rx1 <= 0.0 {
            h
        } else if rx0 >= 1.0 && rx1 >= 1.0 {
            0.0
        } else {
            let x_lo = rx0.min(rx1);
            let x_hi = rx0.max(rx1);
            let span = x_hi - x_lo;
            if span <= 1e-6 {
                let xm = 0.5 * (rx0 + rx1);
                h * (1.0 - xm).clamp(0.0, 1.0)
            } else {
                let inv_span = 1.0 / span;
                let h_left = if x_lo < 0.0 {
                    h * (x_hi.min(0.0) - x_lo) * inv_span
                } else {
                    0.0
                };
                let a = x_lo.clamp(0.0, 1.0);
                let b = x_hi.clamp(0.0, 1.0);
                let h_mid = h * (b - a) * inv_span;
                h_left + h_mid * (1.0 - 0.5 * (a + b))
            }
        };
        area += dir * contrib;
    }

    let cov = area.abs().clamp(0.0, 1.0);
    (cov * 255.0 + 0.5).floor() as u8
}

/// Core layout & outline extraction engine (callable from both WASM FFI and Rust unit tests).
#[allow(clippy::too_many_arguments)]
fn layout_text_internal(
    state: &mut EngineState,
    slot: usize,
    text: &str,
    ppem_css: f32,
    dpr_scale: f32,
    wght: f32,
    mode: u32,
    strength: f32,
    fg_y_lin: f32,
    max_width_px: f32,
    rtl_hint: u32,
) -> i32 {
    let Some(loaded) = state.fonts.get(slot).and_then(|f| f.as_ref()) else {
        return -1;
    };
    let Ok(font_ref) = FontRef::new(&loaded.bytes) else {
        return -2;
    };

    let scale_clamped = if dpr_scale.is_finite() && dpr_scale > 0.25 {
        dpr_scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let eff_ppem = (ppem_css.clamp(6.0, 160.0)) * scale_clamped;
    let wght_clamped = if loaded.meta.has_wght != 0 {
        wght.clamp(loaded.meta.wght_min, loaded.meta.wght_max)
    } else {
        400.0
    };

    // Normalized variation coordinates for Skrifa
    let location = if loaded.meta.has_wght != 0 {
        font_ref.axes().location([(Tag::new(b"wght"), wght_clamped)])
    } else {
        skrifa::instance::Location::default()
    };
    let coords: &[NormalizedCoord] = location.coords();

    // Varied HarfRust font for OpenType shaping
    let hr_instance = if loaded.meta.has_wght != 0 {
        loaded
            .hr_font
            .instance_builder()
            .variations([(harfrust::Tag::new(b"wght"), wght_clamped)])
            .build()
    } else {
        loaded.hr_font.clone()
    };
    let shaper_font = ShaperFont::new(&hr_instance);
    let upem = f32::from(loaded.meta.units_per_em.max(1) as u16);
    let px_per_unit = eff_ppem / upem;

    // Metrics
    let sk_size = Size::new(eff_ppem);
    let sk_loc = LocationRef::new(coords);
    let metrics = font_ref.metrics(sk_size, sk_loc);
    let ascender = if metrics.ascent > 0.0 {
        metrics.ascent
    } else {
        eff_ppem * 0.82
    };
    let descender = if metrics.descent < 0.0 {
        metrics.descent
    } else {
        -eff_ppem * 0.22
    };
    let leading = metrics.leading.max(0.0);
    let line_height = ((ascender - descender + leading).max(eff_ppem * 1.28)).ceil();

    // Strike-level pixel-grid detection
    let (is_pixel_grid, mean_f_grid) =
        detect_face_pixel_grid(&font_ref, eff_ppem, coords, &mut state.scratch);

    // Construct PgocParams for selected mode:
    // 0 = Off, 1 = Unified Auto sRGB, 2 = PGOC custom, 3 = Hydraulic custom, 4 = Linear_HDR_Unified
    let strength_f64 = f64::from(strength.clamp(0.0, 2.0));
    let mut pgoc_params = match mode {
        1 => PgocParams::auto_scaled(strength_f64).with_ppem(f64::from(eff_ppem)),
        2 => PgocParams::new(PgocMode::Pgoc, strength_f64).with_ppem(f64::from(eff_ppem)),
        3 => PgocParams::hydraulic(strength_f64).with_ppem(f64::from(eff_ppem)),
        4 => {
            let hdr = LinearHdrParams::default();
            let mut p = linear_hdr_outline_params(
                f64::from(fg_y_lin.clamp(0.0, 4.0)),
                1.0,
                f64::from(eff_ppem),
                &hdr,
            );
            // Allow strength slider scaling in Linear HDR mode as well (default 1.0)
            if p.mode != PgocMode::Off && (strength_f64 - 1.0).abs() > 1e-4 {
                p.strength = (p.strength * strength_f64).clamp(0.0, 2.0);
            }
            p
        }
        _ => PgocParams::new(PgocMode::Off, 0.0),
    };
    pgoc_params.pixel_grid_bypass = is_pixel_grid;

    let use_linear_hdr_stage2 = mode == 4;

    // Reset output buffers (keeping allocated capacity)
    state.segments.clear();
    state.tiles.clear();
    state.blocks.clear();
    state.quads.clear();
    state.diags.clear();

    let mut packer = ShelfPacker::new(ATLAS_WIDTH, ATLAS_MAX_HEIGHT);
    let outlines = font_ref.outline_glyphs();

    // Cache key: (glyph_id, subpixel_phase 0..4) -> (stock_tile_idx, cs_tile_idx, diag_idx, left, top, w, h)
    let mut tile_cache: HashMap<(u32, u8), (u32, u32, u32, i32, i32, u32, u32)> =
        HashMap::with_capacity(128);

    let pad_x = (32.0 * scale_clamped).round();
    let pad_y = (48.0 * scale_clamped).round();
    let wrap_limit = (max_width_px - 2.0 * pad_x).max(eff_ppem * 4.0);

    let mut cursor_y = pad_y + ascender.ceil();
    let mut line_count: u32 = 0;

    // Split text into explicit paragraphs, then wrap words on whitespace
    for raw_para in text.split('\n') {
        let is_rtl = match rtl_hint {
            1 => true,
            2 => false,
            _ => has_rtl_chars(raw_para),
        };

        if raw_para.is_empty() {
            cursor_y += line_height;
            line_count += 1;
            continue;
        }

        // Greedy word wrapping using harfrust line width measurement
        let mut wrapped_lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for token in split_keep_spaces(raw_para) {
            if current.is_empty() {
                current.push_str(token);
                continue;
            }
            let candidate = format!("{current}{token}");
            let w_px = measure_run_width(&shaper_font, &candidate, px_per_unit, is_rtl);
            if w_px > wrap_limit && !token.trim().is_empty() {
                wrapped_lines.push(current.trim_end().to_string());
                current.clear();
                current.push_str(token.trim_start());
            } else {
                current = candidate;
            }
        }
        if !current.is_empty() {
            wrapped_lines.push(current);
        }

        for line in wrapped_lines {
            let mut buf = HrBuffer::new();
            buf.push_str(&line);
            buf.set_direction(if is_rtl {
                HrDirection::RightToLeft
            } else {
                HrDirection::LeftToRight
            });
            buf.guess_segment_properties();
            if harfrust::shape(&shaper_font, &mut buf, ShapeOptions::default()).is_err() {
                cursor_y += line_height;
                line_count += 1;
                continue;
            }

            let infos = buf.glyph_infos();
            let positions = buf.glyph_positions();
            let line_width_px: f32 = positions
                .iter()
                .map(|p| p.x_advance as f32 * px_per_unit)
                .sum();

            let mut pen_x = if is_rtl {
                (max_width_px - pad_x - line_width_px).max(pad_x)
            } else {
                pad_x
            };
            let baseline_y = cursor_y.round();

            for (info, pos) in infos.iter().zip(positions.iter()) {
                let gid_u32 = info.glyph_id;
                let gx = pen_x + (pos.x_offset as f32) * px_per_unit;
                let gy = baseline_y - (pos.y_offset as f32) * px_per_unit;
                pen_x += (pos.x_advance as f32) * px_per_unit;

                // Map byte cluster back to first char for inspector display
                let cp = line
                    .get(info.cluster as usize..)
                    .and_then(|s| s.chars().next())
                    .map(|c| c as u32)
                    .unwrap_or(0);

                // Quantize X to 4 subpixel phases (0.00, 0.25, 0.50, 0.75)
                let gx_floor = gx.floor();
                let frac = gx - gx_floor;
                let phase = ((frac * 4.0).floor() as i32).clamp(0, 3) as u8;
                let subpx = f32::from(phase) * 0.25;

                let cache_key = (gid_u32, phase);
                let cached = if let Some(&entry) = tile_cache.get(&cache_key) {
                    Some(entry)
                } else if let Some(og) = outlines.get(GlyphId::new(gid_u32)) {
                    // 1. Extract Stock (unmodified) outline
                    let mut stock_pen = FlattenPen::new();
                    let _ = og.draw(DrawSettings::unhinted(sk_size, sk_loc), &mut stock_pen);
                    stock_pen.finish_open();

                    // 2. Extract Clearstem-compensated outline + PGOC diagnostics
                    let cs_pen_flat = FlattenPen::new();
                    let mut pgoc_pen = PgocPen::new(cs_pen_flat, pgoc_params, &mut state.scratch);
                    let _ = og.draw(DrawSettings::unhinted(sk_size, sk_loc), &mut pgoc_pen);
                    let (mut cs_pen, pgoc_res) = match pgoc_pen.finish() {
                        Ok(pair) => pair,
                        Err(_) => (FlattenPen::new(), PgocResult::default()),
                    };
                    cs_pen.finish_open();

                    if stock_pen.segs.is_empty() && cs_pen.segs.is_empty() {
                        None
                    } else {
                        // Shared integer bbox covering BOTH stock & clearstem outlines (+1px AA margin)
                        let min_x = stock_pen.min_x.min(cs_pen.min_x) + subpx;
                        let max_x = stock_pen.max_x.max(cs_pen.max_x) + subpx;
                        let min_y = stock_pen.min_y.min(cs_pen.min_y);
                        let max_y = stock_pen.max_y.max(cs_pen.max_y);

                        let left = min_x.floor() as i32 - 1;
                        let right = max_x.ceil() as i32 + 1;
                        let top = max_y.ceil() as i32 + 1;
                        let bottom = min_y.floor() as i32 - 1;

                        let w = (right - left).clamp(0, MAX_TILE_DIM as i32) as u32;
                        let h = (top - bottom).clamp(0, MAX_TILE_DIM as i32) as u32;

                        if w == 0 || h == 0 {
                            None
                        } else if let (Some((s_ax, s_ay)), Some((c_ax, c_ay))) =
                            (packer.alloc(w, h), packer.alloc(w, h))
                        {
                            // Transform stock segments into tile-local Y-down coords
                            let s_seg_start = state.segments.len() as u32;
                            for s in &stock_pen.segs {
                                state.segments.push(Segment {
                                    x0: (s.x0 + subpx) - left as f32,
                                    y0: top as f32 - s.y0,
                                    x1: (s.x1 + subpx) - left as f32,
                                    y1: top as f32 - s.y1,
                                });
                            }
                            let s_seg_count = (state.segments.len() as u32) - s_seg_start;

                            let stock_tile_idx = state.tiles.len() as u32;
                            state.tiles.push(TileMeta {
                                atlas_x: s_ax,
                                atlas_y: s_ay,
                                w,
                                h,
                                seg_start: s_seg_start,
                                seg_count: s_seg_count,
                                eff_q8: 0,
                                flags: 0, // Stock tile: no Stage 2 polish
                            });
                            push_tile_blocks(&mut state.blocks, stock_tile_idx, w, h);

                            // Transform clearstem segments into tile-local Y-down coords
                            let c_seg_start = state.segments.len() as u32;
                            for s in &cs_pen.segs {
                                state.segments.push(Segment {
                                    x0: (s.x0 + subpx) - left as f32,
                                    y0: top as f32 - s.y0,
                                    x1: (s.x1 + subpx) - left as f32,
                                    y1: top as f32 - s.y1,
                                });
                            }
                            let c_seg_count = (state.segments.len() as u32) - c_seg_start;

                            let eff_q8 = if pgoc_params.mode == PgocMode::Auto
                                && !use_linear_hdr_stage2
                                && pgoc_params.coverage_beta > 0.0
                                && pgoc_params.strength > 0.0
                            {
                                compute_eff_q8(
                                    (pgoc_params.coverage_beta * pgoc_params.strength) as f32,
                                    pgoc_res.coverage_auth,
                                )
                            } else {
                                0
                            };

                            let mut cs_flags: u32 = 1; // is_clearstem
                            if use_linear_hdr_stage2 && !is_pixel_grid && eff_ppem < 56.0 {
                                cs_flags |= 1 << 1;
                            }
                            cs_flags |= u32::from(pgoc_res.coverage_auth) << 8;

                            let cs_tile_idx = state.tiles.len() as u32;
                            state.tiles.push(TileMeta {
                                atlas_x: c_ax,
                                atlas_y: c_ay,
                                w,
                                h,
                                seg_start: c_seg_start,
                                seg_count: c_seg_count,
                                eff_q8,
                                flags: cs_flags,
                            });
                            push_tile_blocks(&mut state.blocks, cs_tile_idx, w, h);

                            let mut diag_flags = 0u32;
                            if pgoc_res.bypassed {
                                diag_flags |= 1 << 0;
                            }
                            if is_pixel_grid {
                                diag_flags |= 1 << 1;
                            }
                            if pgoc_res.fallback_hydraulic {
                                diag_flags |= 1 << 2;
                            }
                            if pgoc_res.scratch_overflow {
                                diag_flags |= 1 << 3;
                            }

                            let diag_idx = state.diags.len() as u32;
                            state.diags.push(GlyphDiag {
                                glyph_id: gid_u32,
                                codepoint: cp,
                                stock_tile_idx,
                                cs_tile_idx,
                                w_x: pgoc_res.w_x as f32,
                                w_y: pgoc_res.w_y as f32,
                                w_hyd: pgoc_res.w_hyd as f32,
                                c_eff: pgoc_res.c_eff as f32,
                                dx_px: pgoc_res.dx_px as f32,
                                dy_px: pgoc_res.dy_px as f32,
                                f_grid: pgoc_res.f_grid as f32,
                                ppem: eff_ppem,
                                coverage_auth: u32::from(pgoc_res.coverage_auth),
                                eff_q8,
                                flags: diag_flags,
                                tile_w_h: (w << 16) | (h & 0xFFFF),
                            });

                            let entry = (stock_tile_idx, cs_tile_idx, diag_idx, left, top, w, h);
                            tile_cache.insert(cache_key, entry);
                            Some(entry)
                        } else {
                            None
                        }
                    }
                } else {
                    None
                };

                if let Some((stock_tile_idx, cs_tile_idx, diag_idx, left, top, w, h)) = cached {
                    let s_tile = state.tiles[stock_tile_idx as usize];
                    let c_tile = state.tiles[cs_tile_idx as usize];
                    state.quads.push(QuadInstance {
                        x: gx_floor + left as f32,
                        y: gy.round() - top as f32,
                        w: w as f32,
                        h: h as f32,
                        stock_ax: s_tile.atlas_x,
                        stock_ay: s_tile.atlas_y,
                        cs_ax: c_tile.atlas_x,
                        cs_ay: c_tile.atlas_y,
                        diag_idx,
                        codepoint: cp,
                        stock_tile_idx,
                        cs_tile_idx,
                    });
                }
            }

            cursor_y += line_height;
            line_count += 1;
        }
    }

    let atlas_h = packer.used_height();
    let content_height_px = (cursor_y - ascender.ceil() + pad_y).max(line_height + 2.0 * pad_y);

    state.summary = LayoutSummary {
        atlas_w: ATLAS_WIDTH,
        atlas_h,
        tile_count: state.tiles.len() as u32,
        block_count: state.blocks.len() as u32,
        segment_count: state.segments.len() as u32,
        quad_count: state.quads.len() as u32,
        diag_count: state.diags.len() as u32,
        pixel_grid_strike: u32::from(is_pixel_grid),
        content_height_px,
        mean_f_grid: mean_f_grid as f32,
        line_count,
        mode,
        ascender_px: ascender,
        descender_px: descender,
        line_height_px: line_height,
        reserved: 0,
    };

    state.quads.len() as i32
}

fn push_tile_blocks(blocks: &mut Vec<TileBlock>, tile_idx: u32, w: u32, h: u32) {
    let bx_count = w.div_ceil(8);
    let by_count = h.div_ceil(8);
    for by in 0..by_count {
        for bx in 0..bx_count {
            blocks.push(TileBlock {
                tile_idx,
                block_x: bx * 8,
                block_y: by * 8,
                _pad: 0,
            });
        }
    }
}

fn split_keep_spaces(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut in_space = false;
    for (idx, ch) in s.char_indices() {
        let is_sp = ch == ' ' || ch == '\t';
        if idx > start && is_sp != in_space {
            out.push(&s[start..idx]);
            start = idx;
        }
        in_space = is_sp;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn measure_run_width(font: &ShaperFont<'_, '_>, s: &str, px_per_unit: f32, is_rtl: bool) -> f32 {
    let mut buf = HrBuffer::new();
    buf.push_str(s);
    buf.set_direction(if is_rtl {
        HrDirection::RightToLeft
    } else {
        HrDirection::LeftToRight
    });
    buf.guess_segment_properties();
    if harfrust::shape(font, &mut buf, ShapeOptions::default()).is_err() {
        return 0.0;
    }
    buf.glyph_positions()
        .iter()
        .map(|p| p.x_advance as f32 * px_per_unit)
        .sum()
}

/// CPU fallback rasterizer & Stage 2 polish (exact pixel-for-pixel reference for the WGSL compute
/// shaders; used both for non-WebGPU browsers and for CPU-vs-GPU parity verification).
fn cpu_rasterize_and_polish_internal(
    state: &mut EngineState,
    fg_y_lin: f32,
    strength: f32,
) -> usize {
    let aw = state.summary.atlas_w as usize;
    let ah = state.summary.atlas_h as usize;
    let total = aw * ah;
    state.cpu_raw_atlas.clear();
    state.cpu_raw_atlas.resize(total, 0u8);
    state.cpu_polished_atlas.clear();
    state.cpu_polished_atlas.resize(total, 0u8);

    let auto_params = PgocParams::auto_scaled(f64::from(strength.clamp(0.0, 2.0)));
    let hdr_params = LinearHdrParams::default();
    let mut tile_buf = Vec::<u8>::new();
    let mut tile_dst = Vec::<u8>::new();

    for tile in &state.tiles {
        let w = tile.w as usize;
        let h = tile.h as usize;
        if w == 0 || h == 0 {
            continue;
        }
        let segs = &state.segments[tile.seg_start as usize..(tile.seg_start + tile.seg_count) as usize];
        tile_buf.clear();
        tile_buf.resize(w * h, 0u8);
        for y in 0..h {
            let py = y as f32;
            for x in 0..w {
                let cov = analytic_pixel_coverage(segs, x as f32, py);
                tile_buf[y * w + x] = cov;
                state.cpu_raw_atlas[(tile.atlas_y as usize + y) * aw + (tile.atlas_x as usize + x)] = cov;
            }
        }

        let is_linear_hdr = (tile.flags & (1 << 1)) != 0;
        let auth = ((tile.flags >> 8) & 0xFF) as u8;

        if tile.eff_q8 > 0 && auth > 0 {
            polish_grayscale_bitmap(&mut tile_buf, w, h, w, &auto_params, auth, &mut state.scratch);
            for y in 0..h {
                let dst_off = (tile.atlas_y as usize + y) * aw + tile.atlas_x as usize;
                state.cpu_polished_atlas[dst_off..dst_off + w]
                    .copy_from_slice(&tile_buf[y * w..(y + 1) * w]);
            }
        } else if is_linear_hdr {
            tile_dst.clear();
            tile_dst.resize(w * h, 0u8);
            condition_linear_hdr_mask_with_mode(
                &tile_buf,
                &mut tile_dst,
                w,
                h,
                w,
                f64::from(fg_y_lin.clamp(0.0, 4.0)),
                1.0,
                &hdr_params,
                LinearHdrCacheMode::DrawTimeShader,
                false,
            );
            for y in 0..h {
                let dst_off = (tile.atlas_y as usize + y) * aw + tile.atlas_x as usize;
                state.cpu_polished_atlas[dst_off..dst_off + w]
                    .copy_from_slice(&tile_dst[y * w..(y + 1) * w]);
            }
        } else {
            for y in 0..h {
                let dst_off = (tile.atlas_y as usize + y) * aw + tile.atlas_x as usize;
                state.cpu_polished_atlas[dst_off..dst_off + w]
                    .copy_from_slice(&tile_buf[y * w..(y + 1) * w]);
            }
        }
    }

    total
}

// ============================================================================
// Raw C-ABI WebAssembly Exports (zero wasm-bindgen dependency required)
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[unsafe(no_mangle)]
pub extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        // SAFETY: paired with `alloc(len)` using the exact capacity `len`.
        unsafe {
            let _ = Vec::from_raw_parts(ptr, 0, len);
        }
    }
}

/// Load a TTF/OTF/Variable font into `slot` (`0..8`). Returns `num_glyphs` on success, `< 0` on error.
#[unsafe(no_mangle)]
pub extern "C" fn load_font(slot: u32, ptr: *const u8, len: usize) -> i32 {
    if (slot as usize) >= MAX_FONT_SLOTS || ptr.is_null() || len < 16 {
        return -1;
    }
    // SAFETY: caller allocated `ptr..ptr+len` in WASM linear memory and copied font bytes.
    let bytes = unsafe { slice::from_raw_parts(ptr, len) }.to_vec();
    let Ok(font_ref) = FontRef::new(&bytes) else {
        return -2;
    };
    let Some(hr_font) = HrFont::new(bytes.clone(), 0) else {
        return -3;
    };

    let mut has_wght = 0u32;
    let mut wght_min = 400.0f32;
    let mut wght_def = 400.0f32;
    let mut wght_max = 400.0f32;
    for axis in font_ref.axes().iter() {
        if axis.tag() == Tag::new(b"wght") {
            has_wght = 1;
            wght_min = axis.min_value();
            wght_def = axis.default_value();
            wght_max = axis.max_value();
            break;
        }
    }

    let is_cff = u32::from(
        matches!(
            font_ref.outline_glyphs().format(),
            Some(skrifa::outline::OutlineGlyphFormat::Cff | skrifa::outline::OutlineGlyphFormat::Cff2)
        ),
    );

    let meta = FontMeta {
        num_glyphs: u32::from(font_ref.metrics(Size::unscaled(), LocationRef::default()).units_per_em)
            .min(0)
            .wrapping_add(hr_font.num_glyphs()),
        units_per_em: u32::from(hr_font.units_per_em()),
        has_wght,
        wght_min,
        wght_def,
        wght_max,
        is_cff,
        valid: 1,
    };

    ENGINE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.font_meta = meta;
        st.fonts[slot as usize] = Some(LoadedFont {
            bytes,
            hr_font,
            meta,
        });
    });

    meta.num_glyphs as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn font_meta_ptr() -> *const FontMeta {
    ENGINE.with(|cell| {
        let st = cell.borrow();
        &st.font_meta as *const FontMeta
    })
}

/// Shape UTF-8 text, extract paired Stock + Clearstem PGOC outlines, pack atlas tiles & GPU blocks.
#[unsafe(no_mangle)]
pub extern "C" fn layout_text(
    slot: u32,
    text_ptr: *const u8,
    text_len: usize,
    ppem_css: f32,
    dpr_scale: f32,
    wght: f32,
    mode: u32,
    strength: f32,
    fg_y_lin: f32,
    max_width_px: f32,
    rtl_hint: u32,
) -> i32 {
    if text_ptr.is_null() {
        return -1;
    }
    // SAFETY: caller copied valid UTF-8 into `text_ptr..text_ptr+text_len`.
    let raw = unsafe { slice::from_raw_parts(text_ptr, text_len) };
    let text = String::from_utf8_lossy(raw);
    ENGINE.with(|cell| {
        let mut st = cell.borrow_mut();
        layout_text_internal(
            &mut st,
            slot as usize,
            &text,
            ppem_css,
            dpr_scale,
            wght,
            mode,
            strength,
            fg_y_lin,
            max_width_px,
            rtl_hint,
        )
    })
}

/// Execute CPU fallback rasterization + Stage 2 polish over the current layout's tiles.
#[unsafe(no_mangle)]
pub extern "C" fn cpu_rasterize_and_polish(fg_y_lin: f32, strength: f32) -> usize {
    ENGINE.with(|cell| {
        let mut st = cell.borrow_mut();
        cpu_rasterize_and_polish_internal(&mut st, fg_y_lin, strength)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn summary_ptr() -> *const LayoutSummary {
    ENGINE.with(|cell| {
        let st = cell.borrow();
        &st.summary as *const LayoutSummary
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn segments_ptr() -> *const Segment {
    ENGINE.with(|cell| cell.borrow().segments.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn segments_byte_len() -> usize {
    ENGINE.with(|cell| cell.borrow().segments.len() * std::mem::size_of::<Segment>())
}

#[unsafe(no_mangle)]
pub extern "C" fn tiles_ptr() -> *const TileMeta {
    ENGINE.with(|cell| cell.borrow().tiles.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn tiles_byte_len() -> usize {
    ENGINE.with(|cell| cell.borrow().tiles.len() * std::mem::size_of::<TileMeta>())
}

#[unsafe(no_mangle)]
pub extern "C" fn blocks_ptr() -> *const TileBlock {
    ENGINE.with(|cell| cell.borrow().blocks.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn blocks_byte_len() -> usize {
    ENGINE.with(|cell| cell.borrow().blocks.len() * std::mem::size_of::<TileBlock>())
}

#[unsafe(no_mangle)]
pub extern "C" fn quads_ptr() -> *const QuadInstance {
    ENGINE.with(|cell| cell.borrow().quads.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn quads_byte_len() -> usize {
    ENGINE.with(|cell| cell.borrow().quads.len() * std::mem::size_of::<QuadInstance>())
}

#[unsafe(no_mangle)]
pub extern "C" fn diags_ptr() -> *const GlyphDiag {
    ENGINE.with(|cell| cell.borrow().diags.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn diags_byte_len() -> usize {
    ENGINE.with(|cell| cell.borrow().diags.len() * std::mem::size_of::<GlyphDiag>())
}

#[unsafe(no_mangle)]
pub extern "C" fn cpu_raw_atlas_ptr() -> *const u8 {
    ENGINE.with(|cell| cell.borrow().cpu_raw_atlas.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn cpu_polished_atlas_ptr() -> *const u8 {
    ENGINE.with(|cell| cell.borrow().cpu_polished_atlas.as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytic_coverage_exact_on_unit_square_and_half_pixel() {
        // 2x2 square at [1, 3] x [1, 3]
        let square = [
            Segment { x0: 1.0, y0: 1.0, x1: 3.0, y1: 1.0 },
            Segment { x0: 3.0, y0: 1.0, x1: 3.0, y1: 3.0 },
            Segment { x0: 3.0, y0: 3.0, x1: 1.0, y1: 3.0 },
            Segment { x0: 1.0, y0: 3.0, x1: 1.0, y1: 1.0 },
        ];
        assert_eq!(analytic_pixel_coverage(&square, 0.0, 1.0), 0);
        assert_eq!(analytic_pixel_coverage(&square, 1.0, 1.0), 255);
        assert_eq!(analytic_pixel_coverage(&square, 2.0, 2.0), 255);
        assert_eq!(analytic_pixel_coverage(&square, 3.0, 2.0), 0);

        // Half-pixel shifted square [1.5, 3.5] x [1.0, 3.0]
        let half = [
            Segment { x0: 1.5, y0: 1.0, x1: 3.5, y1: 1.0 },
            Segment { x0: 3.5, y0: 1.0, x1: 3.5, y1: 3.0 },
            Segment { x0: 3.5, y0: 3.0, x1: 1.5, y1: 3.0 },
            Segment { x0: 1.5, y0: 3.0, x1: 1.5, y1: 1.0 },
        ];
        assert_eq!(analytic_pixel_coverage(&half, 1.0, 1.0), 128);
        assert_eq!(analytic_pixel_coverage(&half, 2.0, 1.0), 255);
        assert_eq!(analytic_pixel_coverage(&half, 3.0, 1.0), 128);
    }

    #[test]
    fn wasm_layout_and_cpu_polish_end_to_end_on_inter_variable() {
        let path = "/usr/share/fonts/inter/InterVariable.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let n = load_font(0, bytes.as_ptr(), bytes.len());
        assert!(n > 500, "expected InterVariable glyphs, got {n}");

        // 15px Auto mode -> non-zero diff vs stock, positive coverage_auth
        let q = layout_text(
            0,
            b"Clearstem Hamburgefonstiv 0123".as_ptr(),
            29,
            15.0,
            1.0,
            400.0,
            1, // Auto
            1.0,
            0.0,
            640.0,
            0,
        );
        assert!(q > 20, "expected shaped quads, got {q}");
        let total = cpu_rasterize_and_polish(0.0, 1.0);
        assert!(total > 0);

        ENGINE.with(|cell| {
            let st = cell.borrow();
            assert_eq!(st.summary.pixel_grid_strike, 0);
            assert!(st.diags.iter().any(|d| d.dx_px > 0.01 && d.coverage_auth > 100));
            // Verify Stock vs Clearstem tiles differ on 15px Auto
            let d = &st.diags[0];
            let s_tile = st.tiles[d.stock_tile_idx as usize];
            let c_tile = st.tiles[d.cs_tile_idx as usize];
            let aw = st.summary.atlas_w as usize;
            let mut diff_sum: u32 = 0;
            for y in 0..s_tile.h as usize {
                for x in 0..s_tile.w as usize {
                    let sv = st.cpu_raw_atlas[(s_tile.atlas_y as usize + y) * aw + (s_tile.atlas_x as usize + x)];
                    let cv = st.cpu_polished_atlas[(c_tile.atlas_y as usize + y) * aw + (c_tile.atlas_x as usize + x)];
                    diff_sum += sv.abs_diff(cv) as u32;
                }
            }
            assert!(diff_sum > 0, "15px Auto should differ from Stock");
        });

        // 58px Auto mode -> exact 0 diff (display-size bypass!)
        let q58 = layout_text(
            0,
            b"Huge 58px".as_ptr(),
            9,
            58.0,
            1.0,
            400.0,
            1, // Auto
            1.0,
            0.0,
            800.0,
            0,
        );
        assert!(q58 >= 8);
        cpu_rasterize_and_polish(0.0, 1.0);
        ENGINE.with(|cell| {
            let st = cell.borrow();
            for d in &st.diags {
                assert_eq!(d.dx_px, 0.0, "58px Auto must bypass geometry dilation");
                assert_eq!(d.coverage_auth, 0, "58px Auto must bypass Stage 2 polish");
            }
        });
    }
}
