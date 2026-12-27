//! Phase 1 & 2 Evaluator: Saturation-Free 16-Phase Local-Hairline, Edge-Stability,
//! Physical-Linear vs Perceptual-L* Benchmark across Native 1x / 2x / 3x Scales.
//!
//! Improvements over `retina_eval.rs`:
//! 1. Eliminates global-max peak-contrast saturation by probing exact local stroke
//!    centerlines (computed by inward normal ray-casting from the true outline),
//!    separating actual local hairlines (`w_local <= 1.5 px` or bottom quartile)
//!    from well-resolved thick stems (`w_local >= 2.0 px`).
//! 2. Evaluates ALL fidelity, edge-stability, counter, contrast, and centroid metrics
//!    across all 16 fractional `(dx, dy) in {0, 0.25, 0.50, 0.75}^2` subpixel phases.
//! 3. Strictly separates Physical Linear-Light fidelity (both sRGB-blended and
//!    linear-light-blended) from Perceptual CIE L* fidelity and structural metrics.
//! 4. Measures actual local hairline width distributions (`w_p10`, `w_p25`, `w_p50`,
//!    `w_p90`, and `hairline_frac_sub15`) directly from outline geometry.
//! 5. Compares Stock (Off), Frozen Unified Auto (`PgocMode::Auto`), and optional
//!    experimental need-aware candidate (`PgocMode::AutoNeed` when enabled).

use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use clearstem::pgoc::{
    PgocMode, PgocParams, PgocPen, PgocResult, PgocScratch, auto_need_compositing_scale,
    detect_face_pixel_grid, polish_grayscale_bitmap,
};
use harfrust::{Buffer as HrBuffer, Direction as HrDirection, Font as HrFont, ShapeOptions, ShaperFont};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

// ============================================================================
// Exact analytical outline rasterizer (matches clearstem-wasm & retina_eval)
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct Seg {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

struct FlattenPen {
    segs: Vec<Seg>,
    contours: Vec<(usize, usize)>,
    c_start: usize,
    cur: (f64, f64),
    start: (f64, f64),
    has_start: bool,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

impl FlattenPen {
    fn new() -> Self {
        Self {
            segs: Vec::with_capacity(256),
            contours: Vec::with_capacity(16),
            c_start: 0,
            cur: (0.0, 0.0),
            start: (0.0, 0.0),
            has_start: false,
            min_x: 1e12,
            max_x: -1e12,
            min_y: 1e12,
            max_y: -1e12,
        }
    }

    fn note(&mut self, x: f64, y: f64) {
        self.min_x = self.min_x.min(x);
        self.max_x = self.max_x.max(x);
        self.min_y = self.min_y.min(y);
        self.max_y = self.max_y.max(y);
    }

    fn push_seg(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        if (x1 - x0).abs() > 1e-9 || (y1 - y0).abs() > 1e-9 {
            self.segs.push(Seg { x0, y0, x1, y1 });
            self.note(x0, y0);
            self.note(x1, y1);
        }
    }

    fn flat_quad(&mut self, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), depth: u8) {
        let mx = 0.25 * p0.0 + 0.5 * p1.0 + 0.25 * p2.0;
        let my = 0.25 * p0.1 + 0.5 * p1.1 + 0.25 * p2.1;
        let lx = 0.5 * (p0.0 + p2.0);
        let ly = 0.5 * (p0.1 + p2.1);
        if depth >= 9 || (mx - lx).hypot(my - ly) <= 0.015 {
            self.push_seg(p0.0, p0.1, p2.0, p2.1);
            return;
        }
        let q0 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let q1 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
        self.flat_quad(p0, q0, (mx, my), depth + 1);
        self.flat_quad((mx, my), q1, p2, depth + 1);
    }

    fn flat_cubic(
        &mut self,
        p0: (f64, f64),
        p1: (f64, f64),
        p2: (f64, f64),
        p3: (f64, f64),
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
        if depth >= 9 || d1.max(d2) <= 0.015 {
            self.push_seg(p0.0, p0.1, p3.0, p3.1);
            return;
        }
        let p01 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let p12 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
        let p23 = (0.5 * (p2.0 + p3.0), 0.5 * (p2.1 + p3.1));
        let p012 = (0.5 * (p01.0 + p12.0), 0.5 * (p01.1 + p12.1));
        let p123 = (0.5 * (p12.0 + p23.0), 0.5 * (p12.1 + p23.1));
        let p0123 = (0.5 * (p012.0 + p123.0), 0.5 * (p012.1 + p123.1));
        self.flat_cubic(p0, p01, p012, p0123, depth + 1);
        self.flat_cubic(p0123, p123, p23, p3, depth + 1);
    }

    fn finish_open(&mut self) {
        if self.has_start {
            if (self.cur.0 - self.start.0).abs() > 1e-6
                || (self.cur.1 - self.start.1).abs() > 1e-6
            {
                self.push_seg(self.cur.0, self.cur.1, self.start.0, self.start.1);
            }
            if self.segs.len() > self.c_start {
                self.contours.push((self.c_start, self.segs.len()));
            }
            self.c_start = self.segs.len();
            self.has_start = false;
        }
    }
}

impl OutlinePen for FlattenPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_open();
        self.c_start = self.segs.len();
        self.cur = (f64::from(x), f64::from(y));
        self.start = self.cur;
        self.has_start = true;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = (f64::from(x), f64::from(y));
        self.push_seg(self.cur.0, self.cur.1, p.0, p.1);
        self.cur = p;
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let p1 = (f64::from(cx), f64::from(cy));
        let p2 = (f64::from(x), f64::from(y));
        self.flat_quad(self.cur, p1, p2, 0);
        self.cur = p2;
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        let p1 = (f64::from(c1x), f64::from(c1y));
        let p2 = (f64::from(c2x), f64::from(c2y));
        let p3 = (f64::from(x), f64::from(y));
        self.flat_cubic(self.cur, p1, p2, p3, 0);
        self.cur = p3;
    }
    fn close(&mut self) {
        self.finish_open();
    }
}

#[inline]
fn analytic_cov_f64(segs: &[Seg], px: f64, py: f64) -> f64 {
    let y_top = py;
    let y_bot = py + 1.0;
    let x_left = px;
    let x_right = px + 1.0;
    let mut area = 0.0f64;

    for s in segs {
        let mut x0 = s.x0;
        let mut y0 = s.y0;
        let mut x1 = s.x1;
        let mut y1 = s.y1;
        if (y1 - y0).abs() < 1e-12 {
            continue;
        }
        let dir = if y1 > y0 { 1.0 } else { -1.0 };
        if dir < 0.0 {
            std::mem::swap(&mut x0, &mut x1);
            std::mem::swap(&mut y0, &mut y1);
        }
        if y1 <= y_top || y0 >= y_bot {
            continue;
        }
        let dy = y1 - y0;
        let inv_dy = 1.0 / dy;
        let mut cy0 = y0;
        let mut cx0 = x0;
        if cy0 < y_top {
            cx0 = x0 + (y_top - y0) * (x1 - x0) * inv_dy;
            cy0 = y_top;
        }
        let mut cy1 = y1;
        let mut cx1 = x1;
        if cy1 > y_bot {
            cx1 = x0 + (y_bot - y0) * (x1 - x0) * inv_dy;
            cy1 = y_bot;
        }
        let h = cy1 - cy0;
        if h <= 1e-12 {
            continue;
        }
        if cx0 <= x_left && cx1 <= x_left {
            area += dir * h;
        } else if cx0 >= x_right && cx1 >= x_right {
            continue;
        } else {
            let mut tx0 = 0.0f64;
            let mut tx1 = 1.0f64;
            let dx = cx1 - cx0;
            if dx.abs() > 1e-12 {
                let t_l = (x_left - cx0) / dx;
                let t_r = (x_right - cx0) / dx;
                let t_min = t_l.min(t_r);
                let t_max = t_l.max(t_r);
                tx0 = t_min.clamp(0.0, 1.0);
                tx1 = t_max.clamp(0.0, 1.0);
            }
            if tx0 > 0.0 {
                let x_mid = cx0 + 0.5 * tx0 * dx;
                if x_mid <= x_left {
                    area += dir * h * tx0;
                }
            }
            if tx1 > tx0 {
                let xm0 = cx0 + tx0 * dx;
                let xm1 = cx0 + tx1 * dx;
                let mid_x = 0.5 * (xm0 + xm1);
                area += dir * h * (tx1 - tx0) * (x_right - mid_x).clamp(0.0, 1.0);
            }
            if tx1 < 1.0 {
                let x_mid = cx0 + 0.5 * (tx1 + 1.0) * dx;
                if x_mid <= x_left {
                    area += dir * h * (1.0 - tx1);
                }
            }
        }
    }
    area.abs().min(1.0)
}

// ============================================================================
// Exact sRGB / Physical Linear-Light / CIE L* colorimetry
// ============================================================================

#[inline]
fn srgb_to_linear(v: f64) -> f64 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn cie_lstar_norm(y: f64) -> f64 {
    let yc = y.max(0.0);
    let f = if yc > 0.008856 {
        yc.cbrt()
    } else {
        7.787 * yc + 16.0 / 116.0
    };
    ((116.0 * f - 16.0) / 100.0).clamp(0.0, 1.0)
}

/// Composite coverage `alpha` in sRGB space; return (physical_linear_ink, perceptual_lstar_ink).
#[inline]
fn composite_srgb(alpha: f64, fg_srgb: f64, bg_srgb: f64) -> (f64, f64) {
    let a = alpha.clamp(0.0, 1.0);
    let s_out = bg_srgb + a * (fg_srgb - bg_srgb);
    let y_out = srgb_to_linear(s_out);
    let y_fg = srgb_to_linear(fg_srgb);
    let y_bg = srgb_to_linear(bg_srgb);
    let k_lin = ((y_out - y_bg).abs() / (y_fg - y_bg).abs().max(1e-9)).clamp(0.0, 1.0);
    let l_out = cie_lstar_norm(y_out);
    let l_fg = cie_lstar_norm(y_fg);
    let l_bg = cie_lstar_norm(y_bg);
    let k_lstar = ((l_out - l_bg).abs() / (l_fg - l_bg).abs().max(1e-9)).clamp(0.0, 1.0);
    (k_lin, k_lstar)
}

/// Composite coverage `alpha` in true physical linear light; return (physical_linear_ink, perceptual_lstar_ink).
#[inline]
fn composite_linear(alpha: f64, fg_srgb: f64, bg_srgb: f64) -> (f64, f64) {
    let a = alpha.clamp(0.0, 1.0);
    let y_fg = srgb_to_linear(fg_srgb);
    let y_bg = srgb_to_linear(bg_srgb);
    let y_out = y_bg + a * (y_fg - y_bg);
    let l_out = cie_lstar_norm(y_out);
    let l_fg = cie_lstar_norm(y_fg);
    let l_bg = cie_lstar_norm(y_bg);
    let k_lstar = ((l_out - l_bg).abs() / (l_fg - l_bg).abs().max(1e-9)).clamp(0.0, 1.0);
    (a, k_lstar)
}

// ============================================================================
// Exact Local Outline Stroke-Width & Centerline Probe Extraction
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct LocalStrokeProbe {
    /// Centerline position in glyph space (y-up, unshifted)
    cx: f64,
    cy: f64,
    /// Unit normal perpendicular to stroke
    nx: f64,
    ny: f64,
    /// Exact local perpendicular stroke width in device pixels
    width_px: f64,
    /// Outline edge-length weight of this sample
    weight: f64,
}

/// Compute exact local stroke thickness at every flattened outline segment by casting an inward
/// ray from the segment midpoint to the nearest opposing outline edge.
fn extract_local_stroke_probes(pen: &FlattenPen) -> Vec<LocalStrokeProbe> {
    if pen.segs.len() < 3 {
        return Vec::new();
    }
    // Determine total signed area to know inward winding direction.
    let mut total_area2 = 0.0f64;
    for s in &pen.segs {
        total_area2 += s.x0 * s.y1 - s.x1 * s.y0;
    }
    if total_area2.abs() < 1e-5 {
        return Vec::new();
    }
    // For CCW positive area (y-up), interior lies to the LEFT of edge (dx, dy): (-dy, dx).
    // For CW negative area, interior lies to the RIGHT: (dy, -dx).
    let sign = if total_area2 > 0.0 { 1.0 } else { -1.0 };

    let bbox_diag = (pen.max_x - pen.min_x).hypot(pen.max_y - pen.min_y).max(1.0);
    let max_t = 0.55 * bbox_diag;

    let mut probes = Vec::with_capacity(pen.segs.len());
    for (i, si) in pen.segs.iter().enumerate() {
        let dx = si.x1 - si.x0;
        let dy = si.y1 - si.y0;
        let len = dx.hypot(dy);
        if len < 0.08 {
            continue;
        }
        let nx = sign * (-dy / len);
        let ny = sign * (dx / len);
        let mx = 0.5 * (si.x0 + si.x1);
        let my = 0.5 * (si.y0 + si.y1);

        let mut best_t = f64::INFINITY;
        for (j, sj) in pen.segs.iter().enumerate() {
            if i == j {
                continue;
            }
            let ex = sj.x1 - sj.x0;
            let ey = sj.y1 - sj.y0;
            // Require opposing edge (inward normal dot opposing inward normal < -0.25)
            let elen = ex.hypot(ey);
            if elen < 1e-6 {
                continue;
            }
            let enx = sign * (-ey / elen);
            let eny = sign * (ex / elen);
            if nx * enx + ny * eny > -0.25 {
                continue;
            }
            // Solve m + t * n = s0 + u * e, t > 0.05, u in [0, 1]
            let denom = nx * ey - ny * ex;
            if denom.abs() < 1e-9 {
                continue;
            }
            let rx = sj.x0 - mx;
            let ry = sj.y0 - my;
            let t = (rx * ey - ry * ex) / denom;
            if t <= 0.05 || t >= best_t || t > max_t {
                continue;
            }
            let u = (rx * ny - ry * nx) / denom;
            if (-0.01..=1.01).contains(&u) {
                best_t = t;
            }
        }

        if best_t.is_finite() {
            probes.push(LocalStrokeProbe {
                cx: mx + 0.5 * best_t * nx,
                cy: my + 0.5 * best_t * ny,
                nx,
                ny,
                width_px: best_t,
                weight: len,
            });
        }
    }
    probes
}

fn weighted_quantile(samples: &mut [(f64, f64)], q: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_w: f64 = samples.iter().map(|s| s.1).sum();
    if total_w <= 1e-9 {
        return samples[samples.len() / 2].0;
    }
    let target = q.clamp(0.0, 1.0) * total_w;
    let mut acc = 0.0;
    for &(v, w) in samples.iter() {
        acc += w;
        if acc >= target {
            return v;
        }
    }
    samples.last().unwrap().0
}

// ============================================================================
// Typeface Corpus (same 6 representative typefaces as retina_eval)
// ============================================================================

struct FontSpec {
    id: &'static str,
    label: &'static str,
    path: &'static str,
    ttc_index: u32,
    wght: Option<f32>,
    probes: &'static [char],
    counter_probes: &'static [char],
    sample_text: &'static str,
}

const LATIN_PROBES: &[char] = &[
    'H', 'n', 'm', 'i', 'l', 'o', 'e', 'a', 's', 'g', 'c', 'v', 'w', 'x', '8', '0', 'E', 'T', 'f',
    'r', '1', '3',
];
const LATIN_COUNTERS: &[char] = &['e', 'a', 's', 'o', '8', 'g', 'c'];

const CJK_PROBES: &[char] = &[
    '永', '電', '語', '機', '響', '鬱', '議', '識', '鷹', '驚', 'あ', 'の', 'を', '漢', '字', '題',
];
const CJK_COUNTERS: &[char] = &['電', '語', '機', '響', '鬱', '議', '識'];

const FONTS: &[FontSpec] = &[
    FontSpec {
        id: "sans_regular",
        label: "Regular Sans (Inter 400)",
        path: "/usr/share/fonts/inter/InterVariable.ttf",
        ttc_index: 0,
        wght: Some(400.0),
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        sample_text: "Hamburgefonstiv — Clearstem evaluation 0123456789.\nThe quick brown fox jumps over lazy dogs; e, a, s, g, 8.",
    },
    FontSpec {
        id: "serif_high_contrast",
        label: "High-Contrast Serif (Source Serif 4)",
        path: "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
        ttc_index: 0,
        wght: None,
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        sample_text: "Typography exists to honor content — fine serifs.\nHamburgefonstiv 0123456789; hairlines in e, H, E, T.",
    },
    FontSpec {
        id: "mono_regular",
        label: "Monospace (Noto Sans Mono)",
        path: "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
        ttc_index: 0,
        wght: None,
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        sample_text: "let boost = (eff_q8 * ((gv * gc) >> 8) * conc) >> 16;\nfor (i = 0; i < n; i++) { assert(m[i] == g[i]); } // 0O1",
    },
    FontSpec {
        id: "thin_200",
        label: "Thin Weight (Inter 200)",
        path: "/usr/share/fonts/inter/InterVariable.ttf",
        ttc_index: 0,
        wght: Some(200.0),
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        sample_text: "Ultra-light thin strokes test phase ripple & stability.\nHamburgefonstiv 0123456789 — delicate stems at 1×–3×.",
    },
    FontSpec {
        id: "bold_700",
        label: "Bold Weight (Inter 700)",
        path: "/usr/share/fonts/inter/InterVariable.ttf",
        ttc_index: 0,
        wght: Some(700.0),
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        sample_text: "Bold weight carries multi-pixel stems at 2× Retina.\nHamburgefonstiv 0123456789 — counter openness e, a, 8.",
    },
    FontSpec {
        id: "cjk_dense",
        label: "Dense CJK (Noto Sans CJK)",
        path: "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ttc_index: 0,
        wght: None,
        probes: CJK_PROBES,
        counter_probes: CJK_COUNTERS,
        sample_text: "永電機響鬱議識鷹驚 — 高解像度Retina漢字の可読性検証。\n複雑な画数と細い横画・空間の保持を比較評価します。",
    },
];

// ============================================================================
// Multi-Mode Rasterization & Saturation-Free Local Measurement
// ============================================================================

struct ModeRender {
    u8_buf: Vec<u8>,
    res: PgocResult,
}

struct PhaseTile {
    w: usize,
    h: usize,
    left: i32,
    top: i32,
    gt_cov: Vec<f64>,
    stock_u8: Vec<u8>,
    modes: Vec<ModeRender>,
}

/// Bilinearly sample a 2D map at continuous pixel coordinates `(x, y)` (pixel center is `(ix+0.5, iy+0.5)`).
#[inline]
fn sample_bilinear(k: &[f64], w: usize, h: usize, x: f64, y: f64) -> f64 {
    let fx = x - 0.5;
    let fy = y - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f64;
    let ty = fy - y0 as f64;
    let get = |ix: i32, iy: i32| -> f64 {
        if ix < 0 || iy < 0 || ix >= w as i32 || iy >= h as i32 {
            0.0
        } else {
            k[iy as usize * w + ix as usize]
        }
    };
    let v00 = get(x0, y0);
    let v10 = get(x0 + 1, y0);
    let v01 = get(x0, y0 + 1);
    let v11 = get(x0 + 1, y0 + 1);
    (v00 * (1.0 - tx) + v10 * tx) * (1.0 - ty) + (v01 * (1.0 - tx) + v11 * tx) * ty
}

/// Probe local stroke centerline peak contrast along a 1D perpendicular transect `[-1.0..+1.0]`
/// in 0.25-px steps around `(cx, cy)` (already mapped into bitmap coordinates).
/// Also returns the local integrated 1D cross-sectional ink (stroke-weight proxy at that probe).
#[inline]
fn probe_local_transect(
    k: &[f64],
    w: usize,
    h: usize,
    bx: f64,
    by: f64,
    nx_bmp: f64,
    ny_bmp: f64,
) -> (f64, f64) {
    let mut peak = 0.0f64;
    let mut mass = 0.0f64;
    // Sample 9 points from -1.0 to +1.0 px perpendicular to the stroke
    for step in -4..=4 {
        let s = step as f64 * 0.25;
        let v = sample_bilinear(k, w, h, bx + s * nx_bmp, by + s * ny_bmp);
        peak = peak.max(v);
        mass += v * 0.25;
    }
    (peak, mass)
}

fn measure_edge_gradient_and_band(k: &[f64], gt: &[f64], w: usize, h: usize) -> (f64, f64) {
    let mut sum_g = 0.0;
    let mut cnt_g = 0usize;
    let mut sum_edge = 0.0;
    let mut cnt_edge = 0usize;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let idx = y * w + x;
            let gx = 0.5 * (k[idx + 1] - k[idx - 1]);
            let gy = 0.5 * (k[(y + 1) * w + x] - k[(y - 1) * w + x]);
            let g = (gx * gx + gy * gy).sqrt();
            if g > 0.08 {
                sum_g += g;
                cnt_g += 1;
            }
            if gt[idx] > 0.05 && gt[idx] < 0.95 {
                sum_edge += k[idx];
                cnt_edge += 1;
            }
        }
    }
    (
        if cnt_g == 0 { 0.0 } else { sum_g / cnt_g as f64 },
        if cnt_edge == 0 { 0.0 } else { sum_edge / cnt_edge as f64 },
    )
}

fn measure_counter_valley_ink(k: &[f64], w: usize, h: usize) -> Option<f64> {
    if w < 5 || h < 5 {
        return None;
    }
    let mut valleys = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let c = k[y * w + x];
            let mut max_l = 0.0f64;
            for lx in 0..x {
                max_l = max_l.max(k[y * w + lx]);
            }
            let mut max_r = 0.0f64;
            for rx in (x + 1)..w {
                max_r = max_r.max(k[y * w + rx]);
            }
            let mut max_t = 0.0f64;
            for ty in 0..y {
                max_t = max_t.max(k[ty * w + x]);
            }
            let mut max_b = 0.0f64;
            for by in (y + 1)..h {
                max_b = max_b.max(k[by * w + x]);
            }
            if max_l >= 0.60 && max_r >= 0.60 && (max_t >= 0.60 || max_b >= 0.60) && c < 0.55 {
                valleys.push(c);
            }
        }
    }
    if valleys.is_empty() {
        return None;
    }
    valleys.sort_by(f64::total_cmp);
    let take = (valleys.len() / 3).max(1);
    Some(valleys[..take].iter().sum::<f64>() / take as f64)
}

fn glyph_space_centroid(k: &[f64], w: usize, h: usize, left: i32, top: i32, dx: f64, dy: f64) -> (f64, f64, f64) {
    let mut sum = 0.0;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for y in 0..h {
        for x in 0..w {
            let v = k[y * w + x];
            sum += v;
            sx += (left as f64 + x as f64 + 0.5 - dx) * v;
            sy += (top as f64 - (y as f64 + 0.5) - dy) * v;
        }
    }
    if sum <= 1e-9 {
        (0.0, 0.0, 0.0)
    } else {
        (sx / sum, sy / sum, sum)
    }
}

fn cv_pct(vals: &[f64]) -> f64 {
    if vals.len() < 2 {
        return 0.0;
    }
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    if mean.abs() <= 1e-9 {
        return 0.0;
    }
    let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / vals.len() as f64;
    (var.sqrt() / mean) * 100.0
}

#[derive(Default, Clone)]
struct ModeMetrics {
    name: String,
    // PGOC activity
    mean_dx: f64,
    mean_dy: f64,
    mean_auth: f64,
    changed_pix_pct: f64,
    // Saturation-free local stroke & edge stability (across 16 phases)
    hairline_peak_cv_bow: f64,
    hairline_peak_cv_wob: f64,
    hairline_min_lstar_bow: f64,
    hairline_min_lstar_wob: f64,
    all_stroke_peak_cv_bow: f64,
    all_stroke_mass_cv_bow: f64,
    edge_grad_phase_cv: f64,
    edge_band_phase_cv: f64,
    // Structural / typographic preservation (16-phase averaged)
    local_contrast_err_pct: f64,
    counter_ink_bow: f64,
    centroid_shift_px: f64,
    centroid_jitter_px: f64,
    // Axis A: Physical Linear-Light Fidelity (16-phase averaged)
    rmse_bow_lin: f64,
    rmse_wob_lin: f64,
    rmse_linblend_lin: f64,
    mass_bow_lin: f64,
    mass_wob_lin: f64,
    wob_bow_lin_parity: f64,
    // Axis B: Perceptual CIE L* Fidelity (16-phase averaged)
    rmse_bow_lstar: f64,
    rmse_wob_lstar: f64,
    rmse_linblend_lstar: f64,
    mass_cov: f64,
}

struct CellReport {
    font: String,
    scale: u32,
    logical_px: u32,
    ppem: f64,
    // True outline local stroke geometry
    w_p10_px: f64,
    w_p25_px: f64,
    w_p50_px: f64,
    w_p90_px: f64,
    hairline_frac_sub15: f64,
    w_x_rep: f64,
    counter_ink_gt: f64,
    modes: Vec<ModeMetrics>,
}

fn render_multi_phase_tile(
    font: &FontRef<'_>,
    gid: GlyphId,
    ppem: f32,
    coords: &[NormalizedCoord],
    sub_dx: f64,
    sub_dy: f64,
    mode_params: &[PgocParams],
    scratch: &mut PgocScratch,
) -> Option<(PhaseTile, Vec<LocalStrokeProbe>)> {
    let outlines = font.outline_glyphs();
    let og = outlines.get(gid)?;
    let size = Size::new(ppem);
    let loc = LocationRef::new(coords);

    let mut stock_pen = FlattenPen::new();
    og.draw(DrawSettings::unhinted(size, loc), &mut stock_pen).ok()?;
    stock_pen.finish_open();
    if stock_pen.segs.is_empty() {
        return None;
    }

    let probes = if sub_dx == 0.0 && sub_dy == 0.0 {
        extract_local_stroke_probes(&stock_pen)
    } else {
        Vec::new()
    };

    let mut min_x = stock_pen.min_x + sub_dx;
    let mut max_x = stock_pen.max_x + sub_dx;
    let mut min_y = stock_pen.min_y + sub_dy;
    let mut max_y = stock_pen.max_y + sub_dy;

    let mut mode_pens = Vec::with_capacity(mode_params.len());
    for params in mode_params {
        let flat = FlattenPen::new();
        let mut pgoc_pen = PgocPen::new(flat, *params, scratch);
        og.draw(DrawSettings::unhinted(size, loc), &mut pgoc_pen).ok()?;
        let (mut out_pen, res) = pgoc_pen.finish().ok()?;
        out_pen.finish_open();
        min_x = min_x.min(out_pen.min_x + sub_dx);
        max_x = max_x.max(out_pen.max_x + sub_dx);
        min_y = min_y.min(out_pen.min_y + sub_dy);
        max_y = max_y.max(out_pen.max_y + sub_dy);
        mode_pens.push((out_pen, res));
    }

    let left = min_x.floor() as i32 - 1;
    let right = max_x.ceil() as i32 + 1;
    let top = max_y.ceil() as i32 + 1;
    let bottom = min_y.floor() as i32 - 1;
    let w = (right - left).max(1) as usize;
    let h = (top - bottom).max(1) as usize;

    let map_segs = |segs: &[Seg]| -> Vec<Seg> {
        segs.iter()
            .map(|s| Seg {
                x0: (s.x0 + sub_dx) - left as f64,
                y0: top as f64 - (s.y0 + sub_dy),
                x1: (s.x1 + sub_dx) - left as f64,
                y1: top as f64 - (s.y1 + sub_dy),
            })
            .collect()
    };

    let s_segs = map_segs(&stock_pen.segs);
    let mut gt_cov = vec![0.0f64; w * h];
    let mut stock_u8 = vec![0u8; w * h];
    for y in 0..h {
        let py = y as f64;
        for x in 0..w {
            let gs = analytic_cov_f64(&s_segs, x as f64, py);
            gt_cov[y * w + x] = gs;
            stock_u8[y * w + x] = (gs * 255.0 + 0.5).floor() as u8;
        }
    }

    let mut modes = Vec::with_capacity(mode_params.len());
    for ((out_pen, res), params) in mode_pens.into_iter().zip(mode_params.iter()) {
        let m_segs = map_segs(&out_pen.segs);
        let mut u8_buf = vec![0u8; w * h];
        for y in 0..h {
            let py = y as f64;
            for x in 0..w {
                let gm = analytic_cov_f64(&m_segs, x as f64, py);
                u8_buf[y * w + x] = (gm * 255.0 + 0.5).floor() as u8;
            }
        }
        polish_grayscale_bitmap(&mut u8_buf, w, h, w, params, res.coverage_auth, scratch);
        modes.push(ModeRender { u8_buf, res });
    }

    Some((
        PhaseTile {
            w,
            h,
            left,
            top,
            gt_cov,
            stock_u8,
            modes,
        },
        probes,
    ))
}

#[derive(Default)]
struct ModeAccum {
    sum_dx: f64,
    sum_dy: f64,
    sum_auth: f64,
    cnt_glyph: usize,
    changed_px: usize,
    total_nz_px: usize,

    hl_peak_cv_bow: Vec<f64>,
    hl_peak_cv_wob: Vec<f64>,
    hl_min_bow: Vec<f64>,
    hl_min_wob: Vec<f64>,
    all_peak_cv_bow: Vec<f64>,
    all_mass_cv_bow: Vec<f64>,
    edge_grad_cv: Vec<f64>,
    edge_band_cv: Vec<f64>,

    contrast_err: Vec<f64>,
    counter_bow: Vec<f64>,
    c_shift: Vec<f64>,
    c_jitter: Vec<f64>,

    sq_bow_lin: f64,
    sq_wob_lin: f64,
    sq_linblend_lin: f64,
    sq_bow_lstar: f64,
    sq_wob_lstar: f64,
    sq_linblend_lstar: f64,
    n_pix: usize,

    mass_bow_lin: f64,
    mass_wob_lin: f64,
    mass_cov: f64,
}

fn eval_cell(
    spec: &FontSpec,
    font: &FontRef<'_>,
    coords: &[NormalizedCoord],
    scale: u32,
    logical_px: u32,
    mode_specs: &[(&str, PgocMode, f64)],
    scratch: &mut PgocScratch,
) -> CellReport {
    let ppem = (logical_px * scale) as f64;
    let (is_grid, _) = detect_face_pixel_grid(font, ppem as f32, coords, scratch);

    let mode_params: Vec<PgocParams> = mode_specs
        .iter()
        .map(|&(_, mode, strength)| {
            let mut p = PgocParams::new(mode, strength).with_ppem(ppem);
            p.pixel_grid_bypass = is_grid;
            p
        })
        .collect();

    // Total modes tracked: index 0 = Stock, indices 1..=mode_specs.len() = configured modes
    let n_total_modes = 1 + mode_specs.len();
    let mut accs: Vec<ModeAccum> = (0..n_total_modes).map(|_| ModeAccum::default()).collect();

    let charmap = font.charmap();
    let phases: [f64; 4] = [0.0, 0.25, 0.50, 0.75];

    let bow_fg = 17.0 / 255.0;
    let bow_bg = 1.0;
    let wob_fg = 237.0 / 255.0;
    let wob_bg = 20.0 / 255.0;

    let mut all_width_samples: Vec<(f64, f64)> = Vec::new();
    let mut sum_wx_rep = 0.0;
    let mut cnt_wx_rep = 0usize;
    let mut counter_gt_vals = Vec::new();

    let mut mass_gt_bow_lin = 0.0;
    let mut mass_gt_wob_lin = 0.0;
    let mut mass_gt_cov = 0.0;

    for &ch in spec.probes {
        let Some(gid) = charmap.map(ch) else { continue; };
        let is_counter = spec.counter_probes.contains(&ch);

        // First render (0, 0) to get exact outline stroke probes for this glyph
        let Some((tile0, raw_probes)) =
            render_multi_phase_tile(font, gid, ppem as f32, coords, 0.0, 0.0, &mode_params, scratch)
        else {
            continue;
        };

        for p in &raw_probes {
            all_width_samples.push((p.width_px, p.weight));
        }

        // Subsample up to 48 representative probes (sorted by width so hairlines & stems are both well represented)
        let mut sorted_probes = raw_probes;
        sorted_probes.sort_by(|a, b| a.width_px.total_cmp(&b.width_px));
        let mut glyph_probes = Vec::new();
        if !sorted_probes.is_empty() {
            let step = (sorted_probes.len() as f64 / 48.0).max(1.0);
            let mut idx = 0.0;
            while (idx as usize) < sorted_probes.len() && glyph_probes.len() < 48 {
                glyph_probes.push(sorted_probes[idx as usize]);
                idx += step;
            }
        }
        // Hairline threshold for this glyph: actual local width <= 1.50 px OR bottom 25% of this glyph
        let q25_glyph = if !sorted_probes.is_empty() {
            sorted_probes[sorted_probes.len() / 4].width_px
        } else {
            1.5
        };
        let q75_glyph = if !sorted_probes.is_empty() {
            sorted_probes[(sorted_probes.len() * 3) / 4].width_px
        } else {
            2.0
        };
        let hl_cut = 1.50f64.min(q25_glyph.max(0.95));
        let is_hl_probe: Vec<bool> = glyph_probes.iter().map(|p| p.width_px <= hl_cut || p.width_px <= 1.35).collect();
        let is_thick_probe: Vec<bool> = glyph_probes.iter().map(|p| p.width_px >= q75_glyph && p.width_px > hl_cut * 1.15).collect();

        let np = glyph_probes.len();
        // Per-mode, per-probe 16-phase arrays
        let mut p_peak_bow: Vec<Vec<Vec<f64>>> = vec![vec![Vec::with_capacity(16); np]; n_total_modes];
        let mut p_peak_wob: Vec<Vec<Vec<f64>>> = vec![vec![Vec::with_capacity(16); np]; n_total_modes];
        let mut p_mass_bow: Vec<Vec<Vec<f64>>> = vec![vec![Vec::with_capacity(16); np]; n_total_modes];
        let mut gt_mass_hl_sum = 0.0;
        let mut gt_mass_th_sum = 0.0;
        let mut m_mass_hl_sum = vec![0.0f64; n_total_modes];
        let mut m_mass_th_sum = vec![0.0f64; n_total_modes];

        let mut grad_16: Vec<Vec<f64>> = vec![Vec::with_capacity(16); n_total_modes];
        let mut band_16: Vec<Vec<f64>> = vec![Vec::with_capacity(16); n_total_modes];
        let mut cx_16: Vec<Vec<f64>> = vec![Vec::with_capacity(16); n_total_modes];
        let mut cy_16: Vec<Vec<f64>> = vec![Vec::with_capacity(16); n_total_modes];

        for (pi, &dy) in phases.iter().enumerate() {
            for (pj, &dx) in phases.iter().enumerate() {
                let tile_owned;
                let tile: &PhaseTile = if pi == 0 && pj == 0 {
                    &tile0
                } else {
                    let Some((t, _)) = render_multi_phase_tile(
                        font, gid, ppem as f32, coords, dx, dy, &mode_params, scratch,
                    ) else {
                        continue;
                    };
                    tile_owned = t;
                    &tile_owned
                };

                let w = tile.w;
                let h = tile.h;
                let n = w * h;

                // Ground truth maps for this exact phase
                let mut k_bow_lin_gt = vec![0.0; n];
                let mut k_bow_lstar_gt = vec![0.0; n];
                let mut k_wob_lin_gt = vec![0.0; n];
                let mut k_wob_lstar_gt = vec![0.0; n];
                for i in 0..n {
                    let agt = tile.gt_cov[i];
                    let (blg, bpg) = composite_linear(agt, bow_fg, bow_bg);
                    let (wlg, wpg) = composite_linear(agt, wob_fg, wob_bg);
                    k_bow_lin_gt[i] = blg;
                    k_bow_lstar_gt[i] = bpg;
                    k_wob_lin_gt[i] = wlg;
                    k_wob_lstar_gt[i] = wpg;
                    mass_gt_bow_lin += blg;
                    mass_gt_wob_lin += wlg;
                    mass_gt_cov += agt;
                }

                if is_counter {
                    if let Some(vg) = measure_counter_valley_ink(&k_bow_lstar_gt, w, h) {
                        counter_gt_vals.push(vg);
                    }
                }

                // GT hairline/thick probe masses for contrast-ratio preservation
                for (k_idx, pr) in glyph_probes.iter().enumerate() {
                    let bx = (pr.cx + dx) - tile.left as f64;
                    let by = tile.top as f64 - (pr.cy + dy);
                    let (_, mg) = probe_local_transect(&k_bow_lstar_gt, w, h, bx, by, pr.nx, -pr.ny);
                    if is_hl_probe[k_idx] {
                        gt_mass_hl_sum += mg;
                    }
                    if is_thick_probe[k_idx] {
                        gt_mass_th_sum += mg;
                    }
                }

                // Track glyph-space centroid of Stock for shift comparison
                let mut stock_c = (0.0, 0.0);

                for m_idx in 0..n_total_modes {
                    let u8_buf: &[u8] = if m_idx == 0 {
                        &tile.stock_u8
                    } else {
                        &tile.modes[m_idx - 1].u8_buf
                    };

                    if pi == 0 && pj == 0 && m_idx > 0 {
                        let res = tile.modes[m_idx - 1].res;
                        accs[m_idx].sum_dx += res.dx_px;
                        accs[m_idx].sum_dy += res.dy_px;
                        accs[m_idx].sum_auth += f64::from(res.coverage_auth);
                        accs[m_idx].cnt_glyph += 1;
                        if m_idx == 1 {
                            sum_wx_rep += res.w_x;
                            cnt_wx_rep += 1;
                        }
                    }

                    let mut k_bow_lstar = vec![0.0; n];
                    let mut k_wob_lstar = vec![0.0; n];

                    let acc = &mut accs[m_idx];
                    for i in 0..n {
                        let a = f64::from(u8_buf[i]) / 255.0;
                        let (bl, bp) = composite_srgb(a, bow_fg, bow_bg);
                        let (wl, wp) = composite_srgb(a, wob_fg, wob_bg);
                        let (ll, lp) = composite_linear(a, bow_fg, bow_bg);

                        k_bow_lstar[i] = bp;
                        k_wob_lstar[i] = wp;

                        acc.sq_bow_lin += (bl - k_bow_lin_gt[i]).powi(2);
                        acc.sq_wob_lin += (wl - k_wob_lin_gt[i]).powi(2);
                        acc.sq_linblend_lin += (ll - k_bow_lin_gt[i]).powi(2);
                        acc.sq_bow_lstar += (bp - k_bow_lstar_gt[i]).powi(2);
                        acc.sq_wob_lstar += (wp - k_wob_lstar_gt[i]).powi(2);
                        acc.sq_linblend_lstar += (lp - k_bow_lstar_gt[i]).powi(2);
                        acc.n_pix += 1;

                        acc.mass_bow_lin += bl;
                        acc.mass_wob_lin += wl;
                        acc.mass_cov += a;

                        if tile.stock_u8[i] > 0 || u8_buf[i] > 0 {
                            acc.total_nz_px += 1;
                            if u8_buf[i] != tile.stock_u8[i] {
                                acc.changed_px += 1;
                            }
                        }
                    }

                    // Local centerline probes (saturation-free!)
                    for (k_idx, pr) in glyph_probes.iter().enumerate() {
                        let bx = (pr.cx + dx) - tile.left as f64;
                        let by = tile.top as f64 - (pr.cy + dy);
                        let (pk_b, ms_b) = probe_local_transect(&k_bow_lstar, w, h, bx, by, pr.nx, -pr.ny);
                        let (pk_w, _) = probe_local_transect(&k_wob_lstar, w, h, bx, by, pr.nx, -pr.ny);
                        p_peak_bow[m_idx][k_idx].push(pk_b);
                        p_peak_wob[m_idx][k_idx].push(pk_w);
                        p_mass_bow[m_idx][k_idx].push(ms_b);
                        if is_hl_probe[k_idx] {
                            m_mass_hl_sum[m_idx] += ms_b;
                        }
                        if is_thick_probe[k_idx] {
                            m_mass_th_sum[m_idx] += ms_b;
                        }
                    }

                    let (eg, eb) = measure_edge_gradient_and_band(&k_bow_lstar, &tile.gt_cov, w, h);
                    if eg > 0.0 {
                        grad_16[m_idx].push(eg);
                    }
                    if eb > 0.0 {
                        band_16[m_idx].push(eb);
                    }

                    if is_counter {
                        if let Some(vm) = measure_counter_valley_ink(&k_bow_lstar, w, h) {
                            acc.counter_bow.push(vm);
                        }
                    }

                    let (cx, cy, csum) = glyph_space_centroid(&k_bow_lstar, w, h, tile.left, tile.top, dx, dy);
                    if csum > 0.1 {
                        cx_16[m_idx].push(cx);
                        cy_16[m_idx].push(cy);
                        if m_idx == 0 {
                            stock_c = (cx, cy);
                        } else {
                            acc.c_shift.push((cx - stock_c.0).hypot(cy - stock_c.1));
                        }
                    }
                }
            }
        }

        // Aggregate 16-phase probe CVs for this glyph
        let gt_ratio = if gt_mass_hl_sum > 1e-6 && gt_mass_th_sum > 1e-6 {
            Some(gt_mass_th_sum / gt_mass_hl_sum)
        } else {
            None
        };

        for m_idx in 0..n_total_modes {
            let acc = &mut accs[m_idx];
            for k_idx in 0..np {
                let cv_pb = cv_pct(&p_peak_bow[m_idx][k_idx]);
                let cv_pw = cv_pct(&p_peak_wob[m_idx][k_idx]);
                let cv_mb = cv_pct(&p_mass_bow[m_idx][k_idx]);
                acc.all_peak_cv_bow.push(cv_pb);
                acc.all_mass_cv_bow.push(cv_mb);
                if is_hl_probe[k_idx] {
                    acc.hl_peak_cv_bow.push(cv_pb);
                    acc.hl_peak_cv_wob.push(cv_pw);
                    let min_b = p_peak_bow[m_idx][k_idx].iter().copied().fold(1.0f64, f64::min);
                    let min_w = p_peak_wob[m_idx][k_idx].iter().copied().fold(1.0f64, f64::min);
                    acc.hl_min_bow.push(min_b);
                    acc.hl_min_wob.push(min_w);
                }
            }
            if grad_16[m_idx].len() >= 4 {
                acc.edge_grad_cv.push(cv_pct(&grad_16[m_idx]));
            }
            if band_16[m_idx].len() >= 4 {
                acc.edge_band_cv.push(cv_pct(&band_16[m_idx]));
            }
            if cx_16[m_idx].len() >= 4 {
                let mx = cx_16[m_idx].iter().sum::<f64>() / cx_16[m_idx].len() as f64;
                let my = cy_16[m_idx].iter().sum::<f64>() / cy_16[m_idx].len() as f64;
                let rms = (cx_16[m_idx]
                    .iter()
                    .zip(cy_16[m_idx].iter())
                    .map(|(x, y)| (x - mx).powi(2) + (y - my).powi(2))
                    .sum::<f64>()
                    / cx_16[m_idx].len() as f64)
                    .sqrt();
                acc.c_jitter.push(rms);
            }
            if let Some(gr) = gt_ratio {
                if m_mass_hl_sum[m_idx] > 1e-6 && m_mass_th_sum[m_idx] > 1e-6 {
                    let mr = m_mass_th_sum[m_idx] / m_mass_hl_sum[m_idx];
                    acc.contrast_err.push(((mr - gr).abs() / gr) * 100.0);
                }
            }
        }
    }

    let avg = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };

    let w_p10_px = weighted_quantile(&mut all_width_samples, 0.10);
    let w_p25_px = weighted_quantile(&mut all_width_samples, 0.25);
    let w_p50_px = weighted_quantile(&mut all_width_samples, 0.50);
    let w_p90_px = weighted_quantile(&mut all_width_samples, 0.90);
    let tot_w: f64 = all_width_samples.iter().map(|s| s.1).sum();
    let sub15_w: f64 = all_width_samples
        .iter()
        .filter(|s| s.0 < 1.50)
        .map(|s| s.1)
        .sum();
    let hairline_frac_sub15 = if tot_w > 1e-9 { (sub15_w / tot_w) * 100.0 } else { 0.0 };

    let mut modes = Vec::with_capacity(n_total_modes);
    for m_idx in 0..n_total_modes {
        let a = &accs[m_idx];
        let name = if m_idx == 0 {
            "stock".to_string()
        } else {
            mode_specs[m_idx - 1].0.to_string()
        };
        let mb = a.mass_bow_lin / mass_gt_bow_lin.max(1e-9);
        let mw = a.mass_wob_lin / mass_gt_wob_lin.max(1e-9);
        modes.push(ModeMetrics {
            name,
            mean_dx: if a.cnt_glyph > 0 { a.sum_dx / a.cnt_glyph as f64 } else { 0.0 },
            mean_dy: if a.cnt_glyph > 0 { a.sum_dy / a.cnt_glyph as f64 } else { 0.0 },
            mean_auth: if a.cnt_glyph > 0 { a.sum_auth / a.cnt_glyph as f64 } else { 0.0 },
            changed_pix_pct: if a.total_nz_px > 0 {
                (a.changed_px as f64 / a.total_nz_px as f64) * 100.0
            } else {
                0.0
            },
            hairline_peak_cv_bow: avg(&a.hl_peak_cv_bow),
            hairline_peak_cv_wob: avg(&a.hl_peak_cv_wob),
            hairline_min_lstar_bow: avg(&a.hl_min_bow),
            hairline_min_lstar_wob: avg(&a.hl_min_wob),
            all_stroke_peak_cv_bow: avg(&a.all_peak_cv_bow),
            all_stroke_mass_cv_bow: avg(&a.all_mass_cv_bow),
            edge_grad_phase_cv: avg(&a.edge_grad_cv),
            edge_band_phase_cv: avg(&a.edge_band_cv),
            local_contrast_err_pct: avg(&a.contrast_err),
            counter_ink_bow: avg(&a.counter_bow),
            centroid_shift_px: avg(&a.c_shift),
            centroid_jitter_px: avg(&a.c_jitter),
            rmse_bow_lin: (a.sq_bow_lin / a.n_pix.max(1) as f64).sqrt(),
            rmse_wob_lin: (a.sq_wob_lin / a.n_pix.max(1) as f64).sqrt(),
            rmse_linblend_lin: (a.sq_linblend_lin / a.n_pix.max(1) as f64).sqrt(),
            mass_bow_lin: mb,
            mass_wob_lin: mw,
            wob_bow_lin_parity: mw / mb.max(1e-9),
            rmse_bow_lstar: (a.sq_bow_lstar / a.n_pix.max(1) as f64).sqrt(),
            rmse_wob_lstar: (a.sq_wob_lstar / a.n_pix.max(1) as f64).sqrt(),
            rmse_linblend_lstar: (a.sq_linblend_lstar / a.n_pix.max(1) as f64).sqrt(),
            mass_cov: a.mass_cov / mass_gt_cov.max(1e-9),
        });
    }

    CellReport {
        font: spec.id.to_string(),
        scale,
        logical_px,
        ppem,
        w_p10_px,
        w_p25_px,
        w_p50_px,
        w_p90_px,
        hairline_frac_sub15,
        w_x_rep: if cnt_wx_rep > 0 { sum_wx_rep / cnt_wx_rep as f64 } else { 0.0 },
        counter_ink_gt: avg(&counter_gt_vals),
        modes,
    }
}

// ============================================================================
// Stimulus Renderer (for Blinded Comparisons & Contact Sheets)
// ============================================================================

fn render_text_png(
    font_bytes: &[u8],
    ttc_index: u32,
    wght: Option<f32>,
    ppem: f32,
    text: &str,
    mode: PgocMode,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    out_w: usize,
    out_h: usize,
    pad_x: f32,
    pad_y: f32,
    scratch: &mut PgocScratch,
) -> Vec<u8> {
    let font = FontRef::from_index(font_bytes, ttc_index).expect("valid font");
    let loc_owned = if let Some(w) = wght {
        font.axes().location([(skrifa::Tag::new(b"wght"), w)])
    } else {
        font.axes().location([] as [(skrifa::Tag, f32); 0])
    };
    let coords: Vec<NormalizedCoord> = loc_owned.coords().to_vec();

    let (is_grid, _) = detect_face_pixel_grid(&font, ppem, &coords, scratch);
    let mut params = PgocParams::new(mode, 1.0).with_ppem(f64::from(ppem));
    params.pixel_grid_bypass = is_grid;

    let hr_base = HrFont::new(font_bytes.to_vec(), ttc_index).expect("hr font");
    let hr_font = if let Some(w) = wght {
        hr_base
            .instance_builder()
            .variations([(harfrust::Tag::new(b"wght"), w)])
            .build()
    } else {
        hr_base
    };
    let shaper = ShaperFont::new(&hr_font);
    let upem = f32::from(hr_font.units_per_em().max(1));
    let scale = ppem / upem;
    let line_height = (ppem * 1.48).round();
    let outlines = font.outline_glyphs();
    let size = Size::new(ppem);
    let loc = LocationRef::new(&coords);

    let mut rgb = vec![0u8; out_w * out_h * 3];
    for p in rgb.chunks_exact_mut(3) {
        p.copy_from_slice(&bg_rgb);
    }

    let mut baseline_y = pad_y + ppem * 0.92;
    for line in text.lines() {
        let mut buf = HrBuffer::new();
        buf.push_str(line);
        buf.set_direction(HrDirection::LeftToRight);
        buf.guess_segment_properties();
        let _ = harfrust::shape(&shaper, &mut buf, ShapeOptions::default());

        let mut pen_x = pad_x;
        for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions().iter()) {
            let gid = GlyphId::from(info.glyph_id);
            let gx = pen_x + pos.x_offset as f32 * scale;
            let gy = baseline_y - pos.y_offset as f32 * scale;
            pen_x += pos.x_advance as f32 * scale;

            let Some(og) = outlines.get(gid) else { continue; };
            let sub_dx = f64::from(gx - gx.floor());
            let sub_dy = f64::from(gy.floor() - gy);

            let (mut flat_pen, res) = if mode != PgocMode::Off {
                let mut pgoc_pen = PgocPen::new(FlattenPen::new(), params, scratch);
                if og.draw(DrawSettings::unhinted(size, loc), &mut pgoc_pen).is_err() {
                    continue;
                }
                let Ok(pair) = pgoc_pen.finish() else { continue; };
                pair
            } else {
                let mut fp = FlattenPen::new();
                if og.draw(DrawSettings::unhinted(size, loc), &mut fp).is_err() {
                    continue;
                }
                (fp, PgocResult::default())
            };
            flat_pen.finish_open();
            if flat_pen.segs.is_empty() {
                continue;
            }

            let left = (flat_pen.min_x + sub_dx).floor() as i32 - 1;
            let right = (flat_pen.max_x + sub_dx).ceil() as i32 + 1;
            let top = (flat_pen.max_y + sub_dy).ceil() as i32 + 1;
            let bottom = (flat_pen.min_y + sub_dy).floor() as i32 - 1;
            let gw = (right - left).max(1) as usize;
            let gh = (top - bottom).max(1) as usize;

            let segs: Vec<Seg> = flat_pen
                .segs
                .iter()
                .map(|s| Seg {
                    x0: (s.x0 + sub_dx) - left as f64,
                    y0: top as f64 - (s.y0 + sub_dy),
                    x1: (s.x1 + sub_dx) - left as f64,
                    y1: top as f64 - (s.y1 + sub_dy),
                })
                .collect();

            let mut cov = vec![0u8; gw * gh];
            for y in 0..gh {
                for x in 0..gw {
                    let a = analytic_cov_f64(&segs, x as f64, y as f64);
                    cov[y * gw + x] = (a * 255.0 + 0.5).floor() as u8;
                }
            }
            if mode != PgocMode::Off {
                polish_grayscale_bitmap(&mut cov, gw, gh, gw, &params, res.coverage_auth, scratch);
            }

            let dst_x0 = gx.floor() as i32 + left;
            let dst_y0 = gy.floor() as i32 - top;
            for y in 0..gh {
                let dy_i = dst_y0 + y as i32;
                if dy_i < 0 || dy_i >= out_h as i32 {
                    continue;
                }
                for x in 0..gw {
                    let dx_i = dst_x0 + x as i32;
                    if dx_i < 0 || dx_i >= out_w as i32 {
                        continue;
                    }
                    let a = f32::from(cov[y * gw + x]) / 255.0;
                    if a <= 0.0 {
                        continue;
                    }
                    let off = (dy_i as usize * out_w + dx_i as usize) * 3;
                    for c in 0..3 {
                        let dst = f32::from(rgb[off + c]);
                        let src = f32::from(fg_rgb[c]);
                        rgb[off + c] = (dst + a * (src - dst)).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        baseline_y += line_height;
    }
    rgb
}

fn save_rgb_png(path: &Path, w: usize, h: usize, rgb: &[u8]) {
    let file = File::create(path).expect("create png");
    let bw = BufWriter::new(file);
    let mut enc = png::Encoder::new(bw, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(rgb).expect("png data");
}

fn build_three_col_sheet(
    font_bytes: &[Vec<u8>],
    ppem: f32,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    border_rgb: [u8; 3],
    out_path: &Path,
    scratch: &mut PgocScratch,
) {
    let col_w = ((ppem * 35.5).round() as usize).clamp(500, 1280);
    let row_h = ((ppem * 4.5).round() as usize).clamp(76, 176);
    let pad_x = (ppem * 0.85).round().max(14.0);
    let pad_y = (ppem * 0.70).round().max(12.0);
    let total_w = col_w * 3 + 4;
    let total_h = row_h * FONTS.len() + (FONTS.len() - 1);
    let mut sheet = vec![0u8; total_w * total_h * 3];
    for p in sheet.chunks_exact_mut(3) {
        p.copy_from_slice(&border_rgb);
    }

    let modes = [PgocMode::Off, PgocMode::Auto, PgocMode::AutoNeed];
    for (fi, spec) in FONTS.iter().enumerate() {
        let y0 = fi * (row_h + 1);
        for (ci, &mode) in modes.iter().enumerate() {
            let x0 = ci * (col_w + 2);
            let tile = render_text_png(
                &font_bytes[fi],
                spec.ttc_index,
                spec.wght,
                ppem,
                spec.sample_text,
                mode,
                fg_rgb,
                bg_rgb,
                col_w,
                row_h,
                pad_x,
                pad_y,
                scratch,
            );
            for y in 0..row_h {
                let dst = ((y0 + y) * total_w + x0) * 3;
                let src = (y * col_w) * 3;
                sheet[dst..dst + col_w * 3].copy_from_slice(&tile[src..src + col_w * 3]);
            }
        }
    }
    save_rgb_png(out_path, total_w, total_h, &sheet);
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let out_dir = PathBuf::from(
        args.get(1)
            .map(String::as_str)
            .unwrap_or("experiments/pgoc/need_aware_study"),
    );
    let stim_dir = out_dir.join("stimuli");
    fs::create_dir_all(&stim_dir).expect("create stim_dir");

    let bow_comp = auto_need_compositing_scale(17.0 / 255.0, 1.0, false);
    let wob_comp = auto_need_compositing_scale(237.0 / 255.0, 20.0 / 255.0, false);

    let mode_specs: &[(&str, PgocMode, f64)] = &[
        ("frozen_auto", PgocMode::Auto, 1.0),
        ("auto_need", PgocMode::AutoNeed, 1.0),
        ("auto_need_bow_comp", PgocMode::AutoNeed, bow_comp),
        ("auto_need_wob_comp", PgocMode::AutoNeed, wob_comp),
    ];

    let mut font_bytes_cache: Vec<Vec<u8>> = Vec::new();
    for spec in FONTS {
        font_bytes_cache.push(fs::read(spec.path).unwrap_or_else(|e| panic!("read {}: {e}", spec.path)));
    }

    let logical_sizes: &[u32] = &[10, 12, 14, 16];
    let scales: &[u32] = &[1, 2, 3];
    let mut scratch = PgocScratch::new();

    let csv_path = out_dir.join("metrics_16phase_comparison.csv");
    let mut csv = BufWriter::new(File::create(&csv_path).expect("create csv"));
    writeln!(
        csv,
        "font,scale,logical_px,ppem,mode,w_p10_px,w_p25_px,w_p50_px,w_p90_px,hairline_frac_sub15,w_x_rep,counter_gt,\
         mean_dx,mean_dy,mean_auth,changed_pix_pct,\
         hl_peak_cv_bow,hl_peak_cv_wob,hl_min_lstar_bow,hl_min_lstar_wob,\
         all_peak_cv_bow,all_mass_cv_bow,edge_grad_phase_cv,edge_band_phase_cv,\
         local_contrast_err_pct,counter_ink_bow,centroid_shift_px,centroid_jitter_px,\
         rmse_bow_lin,rmse_wob_lin,rmse_linblend_lin,mass_bow_lin,mass_wob_lin,wob_bow_lin_parity,\
         rmse_bow_lstar,rmse_wob_lstar,rmse_linblend_lstar,mass_cov"
    )
    .unwrap();

    for (fi, spec) in FONTS.iter().enumerate() {
        let font = FontRef::from_index(&font_bytes_cache[fi], spec.ttc_index).expect("valid font");
        let loc_owned = if let Some(w) = spec.wght {
            font.axes().location([(skrifa::Tag::new(b"wght"), w)])
        } else {
            font.axes().location([] as [(skrifa::Tag, f32); 0])
        };
        let coords: Vec<NormalizedCoord> = loc_owned.coords().to_vec();

        for &scale in scales {
            for &lpx in logical_sizes {
                let rep = eval_cell(spec, &font, &coords, scale, lpx, mode_specs, &mut scratch);
                for m in &rep.modes {
                    writeln!(
                        csv,
                        "{},{},{},{:.1},{},{:.3},{:.3},{:.3},{:.3},{:.1},{:.3},{:.5},\
                         {:.4},{:.4},{:.1},{:.2},\
                         {:.3},{:.3},{:.4},{:.4},\
                         {:.3},{:.3},{:.3},{:.3},\
                         {:.3},{:.5},{:.4},{:.4},\
                         {:.5},{:.5},{:.5},{:.4},{:.4},{:.4},\
                         {:.5},{:.5},{:.5},{:.4}",
                        rep.font,
                        rep.scale,
                        rep.logical_px,
                        rep.ppem,
                        m.name,
                        rep.w_p10_px,
                        rep.w_p25_px,
                        rep.w_p50_px,
                        rep.w_p90_px,
                        rep.hairline_frac_sub15,
                        rep.w_x_rep,
                        rep.counter_ink_gt,
                        m.mean_dx,
                        m.mean_dy,
                        m.mean_auth,
                        m.changed_pix_pct,
                        m.hairline_peak_cv_bow,
                        m.hairline_peak_cv_wob,
                        m.hairline_min_lstar_bow,
                        m.hairline_min_lstar_wob,
                        m.all_stroke_peak_cv_bow,
                        m.all_stroke_mass_cv_bow,
                        m.edge_grad_phase_cv,
                        m.edge_band_phase_cv,
                        m.local_contrast_err_pct,
                        m.counter_ink_bow,
                        m.centroid_shift_px,
                        m.centroid_jitter_px,
                        m.rmse_bow_lin,
                        m.rmse_wob_lin,
                        m.rmse_linblend_lin,
                        m.mass_bow_lin,
                        m.mass_wob_lin,
                        m.wob_bow_lin_parity,
                        m.rmse_bow_lstar,
                        m.rmse_wob_lstar,
                        m.rmse_linblend_lstar,
                        m.mass_cov,
                    )
                    .unwrap();
                }
            }
        }
    }
    csv.flush().unwrap();

    // Generate 3-column native-resolution contact sheets: Left = Stock | Middle = Frozen Auto | Right = AutoNeed
    let bow_fg = [17u8, 17, 17];
    let bow_bg = [255u8, 255, 255];
    let bow_border = [212u8, 212, 216];
    let wob_fg = [237u8, 237, 237];
    let wob_bg = [18u8, 20, 26];
    let wob_border = [52u8, 56, 66];

    build_three_col_sheet(&font_bytes_cache, 14.0, bow_fg, bow_bg, bow_border, &out_dir.join("sheet_1x_14ppem_light.png"), &mut scratch);
    build_three_col_sheet(&font_bytes_cache, 14.0, wob_fg, wob_bg, wob_border, &out_dir.join("sheet_1x_14ppem_dark.png"), &mut scratch);
    build_three_col_sheet(&font_bytes_cache, 24.0, bow_fg, bow_bg, bow_border, &out_dir.join("sheet_2x_24ppem_light.png"), &mut scratch);
    build_three_col_sheet(&font_bytes_cache, 24.0, wob_fg, wob_bg, wob_border, &out_dir.join("sheet_2x_24ppem_dark.png"), &mut scratch);
    build_three_col_sheet(&font_bytes_cache, 28.0, bow_fg, bow_bg, bow_border, &out_dir.join("sheet_2x_28ppem_light.png"), &mut scratch);
    build_three_col_sheet(&font_bytes_cache, 36.0, bow_fg, bow_bg, bow_border, &out_dir.join("sheet_3x_36ppem_light.png"), &mut scratch);

    // Generate 18 native-resolution blinded comparison pairs (AutoNeed vs Frozen Auto AND AutoNeed vs Stock)
    // Tuple: (id, font_idx, scale, logical_px, is_dark, mode_a_name, mode_a, mode_b_name, mode_b)
    let trials: &[(&str, usize, u32, u32, bool, &str, PgocMode, &str, PgocMode)] = &[
        // 1x aesthetic preservation (Frozen Auto vs AutoNeed)
        ("t01_1x_sans_14_light", 0, 1, 14, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t02_1x_sans_14_dark", 0, 1, 14, true, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t03_1x_serif_14_light", 1, 1, 14, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t04_1x_mono_13_dark", 2, 1, 13, true, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        // 2x Retina: Frozen Auto vs AutoNeed (core comparison!)
        ("t05_2x_sans_24_light", 0, 2, 12, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t06_2x_sans_24_dark", 0, 2, 12, true, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t07_2x_sans_28_light", 0, 2, 14, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t08_2x_serif_24_light", 1, 2, 12, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t09_2x_serif_26_dark", 1, 2, 13, true, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t10_2x_mono_24_light", 2, 2, 12, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t11_2x_thin_24_light", 3, 2, 12, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t12_2x_thin_24_dark", 3, 2, 12, true, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t13_2x_bold_28_light", 4, 2, 14, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        ("t14_2x_cjk_24_light", 5, 2, 12, false, "frozen_auto", PgocMode::Auto, "auto_need", PgocMode::AutoNeed),
        // 2x & 3x: Stock vs AutoNeed (verifying delicate stroke benefits & well-resolved cleanliness)
        ("t15_2x_sans_28_light_vs_stock", 0, 2, 14, false, "stock", PgocMode::Off, "auto_need", PgocMode::AutoNeed),
        ("t16_2x_serif_24_light_vs_stock", 1, 2, 12, false, "stock", PgocMode::Off, "auto_need", PgocMode::AutoNeed),
        ("t17_2x_thin_24_dark_vs_stock", 3, 2, 12, true, "stock", PgocMode::Off, "auto_need", PgocMode::AutoNeed),
        ("t18_3x_thin_36_dark_vs_stock", 3, 3, 12, true, "stock", PgocMode::Off, "auto_need", PgocMode::AutoNeed),
    ];

    let mut manifest = String::from("[\n");
    for (ti, &(tid, fi, sc, lpx, is_dark, m_a_name, m_a, m_b_name, m_b)) in trials.iter().enumerate() {
        let spec = &FONTS[fi];
        let ppem = (lpx * sc) as f32;
        let (fg, bg) = if is_dark { (wob_fg, wob_bg) } else { (bow_fg, bow_bg) };
        let w = ((ppem * 35.5).round() as usize).clamp(500, 1280);
        let h = ((ppem * 4.5).round() as usize).clamp(80, 190);
        let pad_x = (ppem * 0.9).round().max(14.0);
        let pad_y = (ppem * 0.72).round().max(12.0);

        let img_a = render_text_png(&font_bytes_cache[fi], spec.ttc_index, spec.wght, ppem, spec.sample_text, m_a, fg, bg, w, h, pad_x, pad_y, &mut scratch);
        let img_b = render_text_png(&font_bytes_cache[fi], spec.ttc_index, spec.wght, ppem, spec.sample_text, m_b, fg, bg, w, h, pad_x, pad_y, &mut scratch);
        let fa = format!("{tid}_a.png");
        let fb = format!("{tid}_b.png");
        save_rgb_png(&stim_dir.join(&fa), w, h, &img_a);
        save_rgb_png(&stim_dir.join(&fb), w, h, &img_b);

        let comma = if ti + 1 < trials.len() { "," } else { "" };
        manifest.push_str(&format!(
            "  {{\"id\":\"{tid}\",\"font\":\"{}\",\"label\":\"{}\",\"scale\":{sc},\"logical_px\":{lpx},\"ppem\":{ppem:.0},\"polarity\":\"{}\",\"width\":{w},\"height\":{h},\"mode_a\":\"{m_a_name}\",\"mode_b\":\"{m_b_name}\",\"file_a\":\"{fa}\",\"file_b\":\"{fb}\"}}{comma}\n",
            spec.id,
            spec.label,
            if is_dark { "dark" } else { "light" },
        ));
    }
    manifest.push_str("]\n");
    fs::write(out_dir.join("stimuli_manifest.json"), manifest).expect("write manifest");

    println!(
        "Wrote 16-phase comparison CSV ({}), 6 three-column contact sheets, and 18 blinded pairs to {}",
        csv_path.display(),
        out_dir.display()
    );
}
