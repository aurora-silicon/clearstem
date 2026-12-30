//! Objective 1x / 2x (Retina 20-32 ppem) / 3x Integer-Scaling Evaluation of Frozen Unified Auto.
//!
//! Compares Unified Auto Font Smoothing ON vs OFF at identical logical font sizes (10..16 px)
//! directly rasterized at integer scales 1x (10..16 ppem), 2x (20..32 ppem), and 3x (30..48 ppem)
//! with ZERO framebuffer resampling.
//!
//! Outputs:
//! - `experiments/pgoc/retina_study/metrics.csv`
//! - `experiments/pgoc/retina_study/metrics_summary.json`
//! - Native-resolution 2x Retina blinded A/B PNG stimuli + 1x/2x/3x visual contact sheets.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use clearstem::mode::srgb_to_linear;
use clearstem::pgoc::{
    PgocMode, PgocParams, PgocPen, PgocResult, PgocScratch, detect_face_pixel_grid,
    polish_grayscale_bitmap,
};
use harfrust::{Buffer as HrBuffer, Direction as HrDirection, Font as HrFont, ShapeOptions, ShaperFont};
use skrifa::instance::{Location, LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::Tag;
use skrifa::{FontRef, GlyphId, MetadataProvider};

const FLATTEN_TOL_PX: f64 = 0.025;

#[derive(Clone, Copy)]
struct Seg {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

struct FlattenPen {
    segs: Vec<Seg>,
    cx: f64,
    cy: f64,
    sx: f64,
    sy: f64,
    open: bool,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl FlattenPen {
    fn new() -> Self {
        Self {
            segs: Vec::with_capacity(64),
            cx: 0.0,
            cy: 0.0,
            sx: 0.0,
            sy: 0.0,
            open: false,
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        }
    }

    #[inline]
    fn inc(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.min_x = self.min_x.min(x);
            self.min_y = self.min_y.min(y);
            self.max_x = self.max_x.max(x);
            self.max_y = self.max_y.max(y);
        }
    }

    #[inline]
    fn push(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        if (x1 - x0).abs() > 1e-7 || (y1 - y0).abs() > 1e-7 {
            self.inc(x0, y0);
            self.inc(x1, y1);
            self.segs.push(Seg { x0, y0, x1, y1 });
        }
    }

    fn quad(&mut self, x0: f64, y0: f64, cx: f64, cy: f64, x1: f64, y1: f64, depth: u8) {
        let mx = 0.5 * (x0 + x1);
        let my = 0.5 * (y0 + y1);
        let dx = cx - mx;
        let dy = cy - my;
        if depth >= 8 || (dx * dx + dy * dy) <= (2.0 * FLATTEN_TOL_PX).powi(2) {
            self.push(x0, y0, x1, y1);
            return;
        }
        let q0x = 0.5 * (x0 + cx);
        let q0y = 0.5 * (y0 + cy);
        let q1x = 0.5 * (cx + x1);
        let q1y = 0.5 * (cy + y1);
        let rx = 0.5 * (q0x + q1x);
        let ry = 0.5 * (q0y + q1y);
        self.quad(x0, y0, q0x, q0y, rx, ry, depth + 1);
        self.quad(rx, ry, q1x, q1y, x1, y1, depth + 1);
    }

    #[allow(clippy::too_many_arguments)]
    fn cubic(
        &mut self,
        x0: f64,
        y0: f64,
        c1x: f64,
        c1y: f64,
        c2x: f64,
        c2y: f64,
        x1: f64,
        y1: f64,
        depth: u8,
    ) {
        let d1x = 3.0 * c1x - 2.0 * x0 - x1;
        let d1y = 3.0 * c1y - 2.0 * y0 - y1;
        let d2x = 3.0 * c2x - x0 - 2.0 * x1;
        let d2y = 3.0 * c2y - y0 - 2.0 * y1;
        let err = (d1x * d1x + d1y * d1y).max(d2x * d2x + d2y * d2y);
        if depth >= 8 || err <= 16.0 * FLATTEN_TOL_PX * FLATTEN_TOL_PX {
            self.push(x0, y0, x1, y1);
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
        self.cubic(x0, y0, m01x, m01y, m012x, m012y, rx, ry, depth + 1);
        self.cubic(rx, ry, m123x, m123y, m23x, m23y, x1, y1, depth + 1);
    }

    fn finish_open(&mut self) {
        if self.open {
            self.push(self.cx, self.cy, self.sx, self.sy);
            self.open = false;
        }
    }
}

impl OutlinePen for FlattenPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_open();
        self.cx = f64::from(x);
        self.cy = f64::from(y);
        self.sx = self.cx;
        self.sy = self.cy;
        self.open = true;
        self.inc(self.cx, self.cy);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let nx = f64::from(x);
        let ny = f64::from(y);
        self.push(self.cx, self.cy, nx, ny);
        self.cx = nx;
        self.cy = ny;
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let nx = f64::from(x);
        let ny = f64::from(y);
        self.quad(self.cx, self.cy, f64::from(cx0), f64::from(cy0), nx, ny, 0);
        self.cx = nx;
        self.cy = ny;
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let nx = f64::from(x);
        let ny = f64::from(y);
        self.cubic(
            self.cx,
            self.cy,
            f64::from(cx0),
            f64::from(cy0),
            f64::from(cx1),
            f64::from(cy1),
            nx,
            ny,
            0,
        );
        self.cx = nx;
        self.cy = ny;
    }
    fn close(&mut self) {
        self.finish_open();
    }
}

/// Exact analytical signed horizontal trapezoid-area coverage in `[0.0, 1.0]`.
#[inline]
fn analytic_cov_f64(segs: &[Seg], px: f64, py: f64) -> f64 {
    let mut area = 0.0f64;
    let py1 = py + 1.0;
    for s in segs {
        let (xa, ya, xb, yb, dir) = if s.y1 > s.y0 {
            (s.x0, s.y0, s.x1, s.y1, 1.0)
        } else if s.y0 > s.y1 {
            (s.x1, s.y1, s.x0, s.y0, -1.0)
        } else {
            continue;
        };
        if yb <= py || ya >= py1 {
            continue;
        }
        let dy_full = yb - ya;
        if dy_full <= 1e-9 {
            continue;
        }
        let cy0 = ya.max(py);
        let cy1 = yb.min(py1);
        let h = cy1 - cy0;
        if h <= 1e-9 {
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
            if span <= 1e-9 {
                h * (1.0 - 0.5 * (rx0 + rx1)).clamp(0.0, 1.0)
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
    area.abs().clamp(0.0, 1.0)
}

/// CIE 1976 perceptual lightness `L*` in `[0.0, 1.0]` from linear luminance `Y ∈ [0, 1]`.
#[inline]
fn cie_lstar_norm(y: f64) -> f64 {
    let yc = y.clamp(0.0, 1.0);
    let f = if yc > 0.008856 {
        yc.cbrt()
    } else {
        7.787 * yc + 16.0 / 116.0
    };
    ((116.0 * f - 16.0) / 100.0).clamp(0.0, 1.0)
}

/// Given an 8-bit coverage `q` composited in sRGB space over `(fg_srgb, bg_srgb)`,
/// return `(k_lin, k_lstar)`:
/// - `k_lin`: normalized physical linear-light ink contrast `|Y - Y_bg| / |Y_fg - Y_bg|`
/// - `k_lstar`: normalized CIE L* perceptual ink contrast `|L* - L*_bg| / |L*_fg - L*_bg|`
#[inline]
fn composite_srgb_metrics(alpha: f64, fg_srgb: f64, bg_srgb: f64) -> (f64, f64) {
    let i_srgb = bg_srgb + (fg_srgb - bg_srgb) * alpha.clamp(0.0, 1.0);
    let y_obs = srgb_to_linear(i_srgb);
    let y_fg = srgb_to_linear(fg_srgb);
    let y_bg = srgb_to_linear(bg_srgb);
    let k_lin = ((y_obs - y_bg).abs() / (y_fg - y_bg).abs().max(1e-9)).clamp(0.0, 1.0);

    let l_obs = cie_lstar_norm(y_obs);
    let l_fg = cie_lstar_norm(y_fg);
    let l_bg = cie_lstar_norm(y_bg);
    let k_lstar = ((l_obs - l_bg).abs() / (l_fg - l_bg).abs().max(1e-9)).clamp(0.0, 1.0);
    (k_lin, k_lstar)
}

/// Ideal physical ground truth for a continuous area coverage `alpha_gt` (infinite-resolution
/// physical linear-light pixel integration):
/// - In linear light, `Y_gt = Y_bg + (Y_fg - Y_bg) * alpha_gt`, so `k_lin_gt == alpha_gt`.
/// - In CIE L*, `k_lstar_gt = |L*(Y_gt) - L*(Y_bg)| / |L*(Y_fg) - L*(Y_bg)|`.
#[inline]
fn ground_truth_metrics(alpha_gt: f64, fg_srgb: f64, bg_srgb: f64) -> (f64, f64) {
    let y_fg = srgb_to_linear(fg_srgb);
    let y_bg = srgb_to_linear(bg_srgb);
    let y_gt = y_bg + (y_fg - y_bg) * alpha_gt.clamp(0.0, 1.0);
    let l_gt = cie_lstar_norm(y_gt);
    let l_fg = cie_lstar_norm(y_fg);
    let l_bg = cie_lstar_norm(y_bg);
    let k_lstar_gt = ((l_gt - l_bg).abs() / (l_fg - l_bg).abs().max(1e-9)).clamp(0.0, 1.0);
    (alpha_gt.clamp(0.0, 1.0), k_lstar_gt)
}

struct FontSpec {
    id: &'static str,
    label: &'static str,
    path: &'static str,
    ttc_index: u32,
    wght: Option<f32>,
    probes: &'static [char],
    counter_probes: &'static [char],
    stem_probes: &'static [char],
    sample_text: &'static str,
}

const LATIN_PROBES: &[char] = &[
    'H', 'n', 'm', 'i', 'l', 'o', 'e', 'a', 's', 'g', 'c', 'v', 'w', 'x', '8', '0', 'E', 'T', 'f',
    'r', '1', '3',
];
const LATIN_COUNTERS: &[char] = &['e', 'a', 's', 'o', '8', 'g', 'c'];
const LATIN_STEMS: &[char] = &['H', 'n', 'm', 'i', 'l', 'o', 'e'];

const CJK_PROBES: &[char] = &[
    '永', '電', '語', '機', '響', '鬱', '議', '識', '鷹', '驚', 'あ', 'の', 'を', '漢', '字', '題',
];
const CJK_COUNTERS: &[char] = &['電', '語', '機', '響', '鬱', '議', '識'];
const CJK_STEMS: &[char] = &['永', '電', '語', '機', '漢', '字'];

const FONTS: &[FontSpec] = &[
    FontSpec {
        id: "sans_regular",
        label: "Regular Sans (Inter 400)",
        path: "/usr/share/fonts/inter/InterVariable.ttf",
        ttc_index: 0,
        wght: Some(400.0),
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        stem_probes: LATIN_STEMS,
        sample_text: "Hamburgefonstiv — Clearstem Retina evaluation 0123456789.\nThe quick brown fox jumps over lazy dogs; e, a, s, g, 8, o.",
    },
    FontSpec {
        id: "serif_high_contrast",
        label: "High-Contrast Serif (Source Serif 4)",
        path: "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
        ttc_index: 0,
        wght: None,
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        stem_probes: LATIN_STEMS,
        sample_text: "Typography exists to honor content — fine serifs & hairlines.\nHamburgefonstiv 0123456789; delicate crossbars in e, H, E, T.",
    },
    FontSpec {
        id: "mono_regular",
        label: "Monospace (Noto Sans Mono)",
        path: "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
        ttc_index: 0,
        wght: None,
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        stem_probes: LATIN_STEMS,
        sample_text: "let boost = (eff_q8 * ((gv * gc) >> 8) * conc) >> 16;\nfor (i = 0; i < n; i++) { assert(m[i] == g[i]); } // 0O1lI",
    },
    FontSpec {
        id: "thin_200",
        label: "Thin Weight (Inter 200)",
        path: "/usr/share/fonts/inter/InterVariable.ttf",
        ttc_index: 0,
        wght: Some(200.0),
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        stem_probes: LATIN_STEMS,
        sample_text: "Ultra-light thin strokes test subpixel phase ripple & stability.\nHamburgefonstiv 0123456789 — delicate stems across 20–32 ppem.",
    },
    FontSpec {
        id: "bold_700",
        label: "Bold Weight (Inter 700)",
        path: "/usr/share/fonts/inter/InterVariable.ttf",
        ttc_index: 0,
        wght: Some(700.0),
        probes: LATIN_PROBES,
        counter_probes: LATIN_COUNTERS,
        stem_probes: LATIN_STEMS,
        sample_text: "Bold weight already carries multi-pixel stems at 2× Retina.\nHamburgefonstiv 0123456789 — check counter openness in e, a, 8.",
    },
    FontSpec {
        id: "cjk_dense",
        label: "Dense CJK (Noto Sans CJK)",
        path: "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ttc_index: 0,
        wght: None,
        probes: CJK_PROBES,
        counter_probes: CJK_COUNTERS,
        stem_probes: CJK_STEMS,
        sample_text: "永電機響鬱議識鷹驚 — 高解像度Retina表示における漢字の可読性。\n日本語の複雑な画数と細い横画・空間の保持を検証します。",
    },
];

/// Extract paired Stock + Frozen Auto rasterized tiles on the exact same pixel grid.
struct GlyphRender {
    w: usize,
    h: usize,
    gt_cov: Vec<f64>,   // exact continuous area integral (∞x∞ supersampled ground truth)
    stock_u8: Vec<u8>,  // 8-bit stock coverage
    auto_u8: Vec<u8>,   // 8-bit frozen Unified Auto coverage (Stage 1 + Stage 2)
    res: PgocResult,
}

fn render_glyph_pair(
    font: &FontRef<'_>,
    gid: GlyphId,
    ppem: f32,
    coords: &[NormalizedCoord],
    sub_dx: f64,
    sub_dy: f64,
    auto_params: &PgocParams,
    scratch: &mut PgocScratch,
) -> Option<GlyphRender> {
    let outlines = font.outline_glyphs();
    let og = outlines.get(gid)?;
    let size = Size::new(ppem);
    let loc = LocationRef::new(coords);

    let mut stock_pen = FlattenPen::new();
    og.draw(DrawSettings::unhinted(size, loc), &mut stock_pen).ok()?;
    stock_pen.finish_open();

    let cs_flat = FlattenPen::new();
    let mut pgoc_pen = PgocPen::new(cs_flat, *auto_params, scratch);
    og.draw(DrawSettings::unhinted(size, loc), &mut pgoc_pen).ok()?;
    let (mut auto_pen, res) = pgoc_pen.finish().ok()?;
    auto_pen.finish_open();

    if stock_pen.segs.is_empty() {
        return None;
    }

    let min_x = stock_pen.min_x.min(auto_pen.min_x) + sub_dx;
    let max_x = stock_pen.max_x.max(auto_pen.max_x) + sub_dx;
    let min_y = stock_pen.min_y.min(auto_pen.min_y) + sub_dy;
    let max_y = stock_pen.max_y.max(auto_pen.max_y) + sub_dy;

    let left = min_x.floor() as i32 - 1;
    let right = max_x.ceil() as i32 + 1;
    let top = max_y.ceil() as i32 + 1;
    let bottom = min_y.floor() as i32 - 1;
    let w = (right - left).max(1) as usize;
    let h = (top - bottom).max(1) as usize;

    let s_segs: Vec<Seg> = stock_pen
        .segs
        .iter()
        .map(|s| Seg {
            x0: (s.x0 + sub_dx) - left as f64,
            y0: top as f64 - (s.y0 + sub_dy),
            x1: (s.x1 + sub_dx) - left as f64,
            y1: top as f64 - (s.y1 + sub_dy),
        })
        .collect();
    let a_segs: Vec<Seg> = auto_pen
        .segs
        .iter()
        .map(|s| Seg {
            x0: (s.x0 + sub_dx) - left as f64,
            y0: top as f64 - (s.y0 + sub_dy),
            x1: (s.x1 + sub_dx) - left as f64,
            y1: top as f64 - (s.y1 + sub_dy),
        })
        .collect();

    let mut gt_cov = vec![0.0f64; w * h];
    let mut stock_u8 = vec![0u8; w * h];
    let mut auto_u8 = vec![0u8; w * h];

    for y in 0..h {
        let py = y as f64;
        for x in 0..w {
            let px = x as f64;
            let gs = analytic_cov_f64(&s_segs, px, py);
            let ga = analytic_cov_f64(&a_segs, px, py);
            gt_cov[y * w + x] = gs;
            stock_u8[y * w + x] = (gs * 255.0 + 0.5).floor() as u8;
            auto_u8[y * w + x] = (ga * 255.0 + 0.5).floor() as u8;
        }
    }

    // Apply exact frozen Stage 2 coverage polish
    polish_grayscale_bitmap(&mut auto_u8, w, h, w, auto_params, res.coverage_auth, scratch);

    Some(GlyphRender {
        w,
        h,
        gt_cov,
        stock_u8,
        auto_u8,
        res,
    })
}

/// Measure horizontal 1D stroke FWHM (width in pixels where ink >= 0.5 * row_max) averaged over
/// middle rows of a glyph's ink map `k` (values in `[0, 1]`).
fn measure_vertical_stem_fwhm(k: &[f64], w: usize, h: usize) -> Option<f64> {
    if w < 3 || h < 4 {
        return None;
    }
    let y0 = h / 4;
    let y1 = (h * 3) / 4;
    let mut widths = Vec::new();
    for y in y0..y1 {
        let row = &k[y * w..(y + 1) * w];
        let mut x = 0usize;
        while x < w {
            if row[x] >= 0.35 {
                let start = x;
                let mut peak = row[x];
                while x < w && row[x] >= 0.15 {
                    peak = peak.max(row[x]);
                    x += 1;
                }
                let end = x;
                if peak >= 0.45 && (end - start) <= (w * 2) / 3 {
                    // Integrated area divided by peak gives smooth subpixel effective width
                    let sum: f64 = row[start..end].iter().sum();
                    widths.push(sum / peak);
                }
            } else {
                x += 1;
            }
        }
    }
    if widths.is_empty() {
        return None;
    }
    widths.sort_by(|a, b| a.total_cmp(b));
    Some(widths[widths.len() / 2])
}

/// Measure mean interior counter/valley ink level `K_valley` (lower = more open white counter).
/// Finds local minima surrounded on left+right (or top+bottom) by strong ink strokes (>= 0.6).
fn measure_counter_valley_ink(k: &[f64], w: usize, h: usize) -> Option<f64> {
    if w < 5 || h < 5 {
        return None;
    }
    let mut valleys = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let c = k[y * w + x];
            // Check if enclosed horizontally by ink walls on both left and right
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
            // Pixel sits inside a counter or semi-enclosed aperture
            if max_l >= 0.60 && max_r >= 0.60 && (max_t >= 0.60 || max_b >= 0.60) && c < 0.55 {
                valleys.push(c);
            }
        }
    }
    if valleys.is_empty() {
        return None;
    }
    // Mean of the deepest 35% of interior valley pixels (captures counter floor)
    valleys.sort_by(|a, b| a.total_cmp(b));
    let take = (valleys.len() / 3).max(1);
    Some(valleys[..take].iter().sum::<f64>() / take as f64)
}

/// Measure horizontal crossbar / hairline thickness vs vertical stem thickness on `H`, `E`, `T`.
fn measure_hv_stroke_contrast(k: &[f64], w: usize, h: usize) -> Option<f64> {
    let v_stem = measure_vertical_stem_fwhm(k, w, h)?;
    // Transpose to measure horizontal stroke FWHM
    let mut kt = vec![0.0f64; w * h];
    for y in 0..h {
        for x in 0..w {
            kt[x * h + y] = k[y * w + x];
        }
    }
    let h_stem = measure_vertical_stem_fwhm(&kt, h, w)?;
    if h_stem <= 0.1 {
        return None;
    }
    Some(v_stem / h_stem)
}

fn measure_edge_gradient(k: &[f64], w: usize, h: usize) -> f64 {
    let mut sum = 0.0;
    let mut cnt = 0usize;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let gx = 0.5 * (k[y * w + x + 1] - k[y * w + x - 1]);
            let gy = 0.5 * (k[(y + 1) * w + x] - k[(y - 1) * w + x]);
            let g = (gx * gx + gy * gy).sqrt();
            if g > 0.08 {
                sum += g;
                cnt += 1;
            }
        }
    }
    if cnt == 0 { 0.0 } else { sum / cnt as f64 }
}

fn centroid(k: &[f64], w: usize, h: usize) -> (f64, f64, f64) {
    let mut sum = 0.0;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for y in 0..h {
        for x in 0..w {
            let v = k[y * w + x];
            sum += v;
            sx += (x as f64 + 0.5) * v;
            sy += (y as f64 + 0.5) * v;
        }
    }
    if sum <= 1e-9 {
        (0.0, 0.0, 0.0)
    } else {
        (sx / sum, sy / sum, sum)
    }
}

#[derive(Default)]
struct CellStats {
    font_id: String,
    scale: u32,
    logical_px: u32,
    ppem: f64,
    // PGOC activity
    mean_dx: f64,
    mean_dy: f64,
    mean_w_x: f64,
    mean_auth: f64,
    changed_pix_pct: f64,
    // Phase stability across 16 (dx, dy) subpixel phases (CIE L* perceptual ink, BoW & WoB avg)
    phase_peak_cv_stock: f64,
    phase_peak_cv_auto: f64,
    phase_mass_cv_stock: f64,
    phase_mass_cv_auto: f64,
    phase_ripple_stock: f64,
    phase_ripple_auto: f64,
    // Edge clarity & stroke-weight consistency
    stem_cv_stock: f64,
    stem_cv_auto: f64,
    edge_grad_ratio_stock: f64,
    edge_grad_ratio_auto: f64,
    wob_bow_ratio_stock: f64,
    wob_bow_ratio_auto: f64,
    // Hairlines, counters, apertures, relative contrast
    counter_ink_gt: f64,
    counter_ink_stock: f64,
    counter_ink_auto: f64,
    contrast_err_pct_stock: f64,
    contrast_err_pct_auto: f64,
    // Centroid stability
    centroid_shift_px: f64,
    centroid_jitter_stock: f64,
    centroid_jitter_auto: f64,
    // Fidelity vs 16x/exact continuous physical linear-light & CIE L* reference
    mass_ratio_bow_lin_stock: f64,
    mass_ratio_bow_lin_auto: f64,
    mass_ratio_wob_lin_stock: f64,
    mass_ratio_wob_lin_auto: f64,
    mass_ratio_cov_stock: f64,
    mass_ratio_cov_auto: f64,
    rmse_bow_lstar_stock: f64,
    rmse_bow_lstar_auto: f64,
    rmse_wob_lstar_stock: f64,
    rmse_wob_lstar_auto: f64,
    rmse_cov_stock: f64,
    rmse_cov_auto: f64,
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

fn eval_cell(
    spec: &FontSpec,
    font: &FontRef<'_>,
    coords: &[NormalizedCoord],
    scale: u32,
    logical_px: u32,
    scratch: &mut PgocScratch,
) -> CellStats {
    let ppem = (logical_px * scale) as f64;
    let (is_grid, _) = detect_face_pixel_grid(font, ppem as f32, coords, scratch);
    let mut auto_params = PgocParams::auto().with_ppem(ppem);
    auto_params.pixel_grid_bypass = is_grid;

    let charmap = font.charmap();
    let phases: [f64; 4] = [0.0, 0.25, 0.50, 0.75];

    // BoW: #111111 (0.0667) on #FFFFFF (1.0); WoB: #EDEDED (0.9294) on #12141A (0.0784)
    let bow_fg = 17.0 / 255.0;
    let bow_bg = 1.0;
    let wob_fg = 237.0 / 255.0;
    let wob_bg = 20.0 / 255.0;

    let mut sum_dx = 0.0;
    let mut sum_dy = 0.0;
    let mut sum_wx = 0.0;
    let mut sum_auth = 0.0;
    let mut cnt_glyph = 0usize;
    let mut changed_px = 0usize;
    let mut total_nz_px = 0usize;

    let mut phase_peak_cv_s = Vec::new();
    let mut phase_peak_cv_a = Vec::new();
    let mut phase_mass_cv_s = Vec::new();
    let mut phase_mass_cv_a = Vec::new();
    let mut phase_rip_s = Vec::new();
    let mut phase_rip_a = Vec::new();
    let mut c_jit_s = Vec::new();
    let mut c_jit_a = Vec::new();
    let mut c_shifts = Vec::new();

    let mut stem_w_s = Vec::new();
    let mut stem_w_a = Vec::new();
    let mut grad_r_s = Vec::new();
    let mut grad_r_a = Vec::new();

    let mut counter_gt = Vec::new();
    let mut counter_s = Vec::new();
    let mut counter_a = Vec::new();
    let mut contrast_err_s = Vec::new();
    let mut contrast_err_a = Vec::new();

    let mut mass_gt_bow_lin = 0.0;
    let mut mass_s_bow_lin = 0.0;
    let mut mass_a_bow_lin = 0.0;
    let mut mass_gt_wob_lin = 0.0;
    let mut mass_s_wob_lin = 0.0;
    let mut mass_a_wob_lin = 0.0;
    let mut mass_gt_cov = 0.0;
    let mut mass_s_cov = 0.0;
    let mut mass_a_cov = 0.0;

    let mut sq_bow_lstar_s = 0.0;
    let mut sq_bow_lstar_a = 0.0;
    let mut sq_wob_lstar_s = 0.0;
    let mut sq_wob_lstar_a = 0.0;
    let mut sq_cov_s = 0.0;
    let mut sq_cov_a = 0.0;
    let mut n_pix_err = 0usize;

    for &ch in spec.probes {
        let Some(gid) = charmap.map(ch) else { continue; };

        let mut peaks_s = Vec::with_capacity(16);
        let mut peaks_a = Vec::with_capacity(16);
        let mut masses_s = Vec::with_capacity(16);
        let mut masses_a = Vec::with_capacity(16);
        let mut cx_err_s = Vec::with_capacity(16);
        let mut cx_err_a = Vec::with_capacity(16);

        let mut base_cx_s = None;
        let mut base_cx_a = None;

        for &dy in &phases {
            for &dx in &phases {
                let Some(gr) = render_glyph_pair(font, gid, ppem as f32, coords, dx, dy, &auto_params, scratch) else {
                    continue;
                };
                let n = gr.w * gr.h;

                let mut k_bow_lin_gt = vec![0.0; n];
                let mut k_bow_lstar_gt = vec![0.0; n];
                let mut k_bow_lin_s = vec![0.0; n];
                let mut k_bow_lstar_s = vec![0.0; n];
                let mut k_bow_lin_a = vec![0.0; n];
                let mut k_bow_lstar_a = vec![0.0; n];

                let mut k_wob_lin_s = vec![0.0; n];
                let mut k_wob_lstar_s = vec![0.0; n];
                let mut k_wob_lin_a = vec![0.0; n];
                let mut k_wob_lstar_a = vec![0.0; n];
                let mut k_wob_lstar_gt = vec![0.0; n];

                let mut peak_s = 0.0f64;
                let mut peak_a = 0.0f64;
                let mut mass_lstar_s = 0.0;
                let mut mass_lstar_a = 0.0;

                for i in 0..n {
                    let agt = gr.gt_cov[i];
                    let as_ = f64::from(gr.stock_u8[i]) / 255.0;
                    let aa = f64::from(gr.auto_u8[i]) / 255.0;

                    let (blg, bpg) = ground_truth_metrics(agt, bow_fg, bow_bg);
                    let (bls, bps) = composite_srgb_metrics(as_, bow_fg, bow_bg);
                    let (bla, bpa) = composite_srgb_metrics(aa, bow_fg, bow_bg);

                    let (wlg, wpg) = ground_truth_metrics(agt, wob_fg, wob_bg);
                    let (wls, wps) = composite_srgb_metrics(as_, wob_fg, wob_bg);
                    let (wla, wpa) = composite_srgb_metrics(aa, wob_fg, wob_bg);

                    k_bow_lin_gt[i] = blg;
                    k_bow_lstar_gt[i] = bpg;
                    k_bow_lin_s[i] = bls;
                    k_bow_lstar_s[i] = bps;
                    k_bow_lin_a[i] = bla;
                    k_bow_lstar_a[i] = bpa;

                    k_wob_lin_s[i] = wls;
                    k_wob_lstar_s[i] = wps;
                    k_wob_lin_a[i] = wla;
                    k_wob_lstar_a[i] = wpa;
                    k_wob_lstar_gt[i] = wpg;

                    peak_s = peak_s.max(bps);
                    peak_a = peak_a.max(bpa);
                    mass_lstar_s += bps;
                    mass_lstar_a += bpa;

                    if dx == 0.0 && dy == 0.0 {
                        mass_gt_bow_lin += blg;
                        mass_s_bow_lin += bls;
                        mass_a_bow_lin += bla;
                        mass_gt_wob_lin += wlg;
                        mass_s_wob_lin += wls;
                        mass_a_wob_lin += wla;
                        mass_gt_cov += agt;
                        mass_s_cov += as_;
                        mass_a_cov += aa;

                        sq_bow_lstar_s += (bps - bpg).powi(2);
                        sq_bow_lstar_a += (bpa - bpg).powi(2);
                        sq_wob_lstar_s += (wps - wpg).powi(2);
                        sq_wob_lstar_a += (wpa - wpg).powi(2);
                        sq_cov_s += (as_ - agt).powi(2);
                        sq_cov_a += (aa - agt).powi(2);
                        n_pix_err += 1;

                        if gr.stock_u8[i] > 0 || gr.auto_u8[i] > 0 {
                            total_nz_px += 1;
                            if gr.stock_u8[i] != gr.auto_u8[i] {
                                changed_px += 1;
                            }
                        }
                    }
                }

                peaks_s.push(peak_s);
                peaks_a.push(peak_a);
                masses_s.push(mass_lstar_s);
                masses_a.push(mass_lstar_a);

                let (cxs, cys, _) = centroid(&k_bow_lstar_s, gr.w, gr.h);
                let (cxa, cya, _) = centroid(&k_bow_lstar_a, gr.w, gr.h);
                if base_cx_s.is_none() {
                    base_cx_s = Some(cxs - dx);
                    base_cx_a = Some(cxa - dx);
                }
                if let (Some(b0s), Some(b0a)) = (base_cx_s, base_cx_a) {
                    cx_err_s.push((cxs - dx) - b0s);
                    cx_err_a.push((cxa - dx) - b0a);
                }

                if dx == 0.0 && dy == 0.0 {
                    sum_dx += gr.res.dx_px;
                    sum_dy += gr.res.dy_px;
                    sum_wx += gr.res.w_x;
                    sum_auth += f64::from(gr.res.coverage_auth);
                    cnt_glyph += 1;

                    c_shifts.push(((cxa - cxs).powi(2) + (cya - cys).powi(2)).sqrt());

                    let g_gt = measure_edge_gradient(&k_bow_lstar_gt, gr.w, gr.h);
                    if g_gt > 0.05 {
                        grad_r_s.push(measure_edge_gradient(&k_bow_lstar_s, gr.w, gr.h) / g_gt);
                        grad_r_a.push(measure_edge_gradient(&k_bow_lstar_a, gr.w, gr.h) / g_gt);
                    }

                    if spec.stem_probes.contains(&ch) {
                        if let Some(ws) = measure_vertical_stem_fwhm(&k_bow_lstar_s, gr.w, gr.h) {
                            stem_w_s.push(ws);
                        }
                        if let Some(wa) = measure_vertical_stem_fwhm(&k_bow_lstar_a, gr.w, gr.h) {
                            stem_w_a.push(wa);
                        }
                    }

                    if spec.counter_probes.contains(&ch) {
                        if let (Some(vg), Some(vs), Some(va)) = (
                            measure_counter_valley_ink(&k_bow_lstar_gt, gr.w, gr.h),
                            measure_counter_valley_ink(&k_bow_lstar_s, gr.w, gr.h),
                            measure_counter_valley_ink(&k_bow_lstar_a, gr.w, gr.h),
                        ) {
                            counter_gt.push(vg);
                            counter_s.push(vs);
                            counter_a.push(va);
                        }
                    }

                    if matches!(ch, 'H' | 'E' | 'T' | 'e' | 'a' | '電' | '語') {
                        if let (Some(cg), Some(cs), Some(ca)) = (
                            measure_hv_stroke_contrast(&k_bow_lstar_gt, gr.w, gr.h),
                            measure_hv_stroke_contrast(&k_bow_lstar_s, gr.w, gr.h),
                            measure_hv_stroke_contrast(&k_bow_lstar_a, gr.w, gr.h),
                        ) {
                            contrast_err_s.push(((cs - cg).abs() / cg.max(0.1)) * 100.0);
                            contrast_err_a.push(((ca - cg).abs() / cg.max(0.1)) * 100.0);
                        }
                    }
                }
            }
        }

        if peaks_s.len() >= 4 {
            phase_peak_cv_s.push(cv_pct(&peaks_s));
            phase_peak_cv_a.push(cv_pct(&peaks_a));
            phase_mass_cv_s.push(cv_pct(&masses_s));
            phase_mass_cv_a.push(cv_pct(&masses_a));
            let rs = peaks_s.iter().copied().fold(0.0f64, f64::max)
                - peaks_s.iter().copied().fold(1.0f64, f64::min);
            let ra = peaks_a.iter().copied().fold(0.0f64, f64::max)
                - peaks_a.iter().copied().fold(1.0f64, f64::min);
            phase_rip_s.push(rs);
            phase_rip_a.push(ra);
            let std_of = |v: &[f64]| {
                let m = v.iter().sum::<f64>() / v.len() as f64;
                (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
            };
            c_jit_s.push(std_of(&cx_err_s));
            c_jit_a.push(std_of(&cx_err_a));
        }
    }

    let mean = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
    let n_err = n_pix_err.max(1) as f64;

    CellStats {
        font_id: spec.id.to_string(),
        scale,
        logical_px,
        ppem,
        mean_dx: sum_dx / cnt_glyph.max(1) as f64,
        mean_dy: sum_dy / cnt_glyph.max(1) as f64,
        mean_w_x: sum_wx / cnt_glyph.max(1) as f64,
        mean_auth: sum_auth / cnt_glyph.max(1) as f64,
        changed_pix_pct: (changed_px as f64 / total_nz_px.max(1) as f64) * 100.0,
        phase_peak_cv_stock: mean(&phase_peak_cv_s),
        phase_peak_cv_auto: mean(&phase_peak_cv_a),
        phase_mass_cv_stock: mean(&phase_mass_cv_s),
        phase_mass_cv_auto: mean(&phase_mass_cv_a),
        phase_ripple_stock: mean(&phase_rip_s),
        phase_ripple_auto: mean(&phase_rip_a),
        stem_cv_stock: cv_pct(&stem_w_s),
        stem_cv_auto: cv_pct(&stem_w_a),
        edge_grad_ratio_stock: mean(&grad_r_s),
        edge_grad_ratio_auto: mean(&grad_r_a),
        wob_bow_ratio_stock: mass_s_wob_lin / mass_s_bow_lin.max(1e-9),
        wob_bow_ratio_auto: mass_a_wob_lin / mass_a_bow_lin.max(1e-9),
        counter_ink_gt: mean(&counter_gt),
        counter_ink_stock: mean(&counter_s),
        counter_ink_auto: mean(&counter_a),
        contrast_err_pct_stock: mean(&contrast_err_s),
        contrast_err_pct_auto: mean(&contrast_err_a),
        centroid_shift_px: mean(&c_shifts),
        centroid_jitter_stock: mean(&c_jit_s),
        centroid_jitter_auto: mean(&c_jit_a),
        mass_ratio_bow_lin_stock: mass_s_bow_lin / mass_gt_bow_lin.max(1e-9),
        mass_ratio_bow_lin_auto: mass_a_bow_lin / mass_gt_bow_lin.max(1e-9),
        mass_ratio_wob_lin_stock: mass_s_wob_lin / mass_gt_wob_lin.max(1e-9),
        mass_ratio_wob_lin_auto: mass_a_wob_lin / mass_gt_wob_lin.max(1e-9),
        mass_ratio_cov_stock: mass_s_cov / mass_gt_cov.max(1e-9),
        mass_ratio_cov_auto: mass_a_cov / mass_gt_cov.max(1e-9),
        rmse_bow_lstar_stock: (sq_bow_lstar_s / n_err).sqrt(),
        rmse_bow_lstar_auto: (sq_bow_lstar_a / n_err).sqrt(),
        rmse_wob_lstar_stock: (sq_wob_lstar_s / n_err).sqrt(),
        rmse_wob_lstar_auto: (sq_wob_lstar_a / n_err).sqrt(),
        rmse_cov_stock: (sq_cov_s / n_err).sqrt(),
        rmse_cov_auto: (sq_cov_a / n_err).sqrt(),
    }
}

/// Render shaped multi-line text directly at native physical `ppem` (ZERO resampling!) into RGB PNG.
#[allow(clippy::too_many_arguments)]
fn render_native_text_png(
    bytes: &[u8],
    ttc_index: u32,
    wght: Option<f32>,
    text: &str,
    ppem: f32,
    enable_auto: bool,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    width: usize,
    height: usize,
    scratch: &mut PgocScratch,
) -> Vec<u8> {
    let font_ref = FontRef::from_index(bytes, ttc_index).expect("valid font");
    let hr_base = HrFont::new(bytes.to_vec(), ttc_index).expect("valid harfrust font");
    let location = if let Some(w) = wght {
        font_ref.axes().location([(Tag::new(b"wght"), w)])
    } else {
        Location::default()
    };
    let coords = location.coords();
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
    let px_per_unit = ppem / upem;

    let metrics = font_ref.metrics(Size::new(ppem), LocationRef::new(coords));
    let asc = if metrics.ascent > 0.0 { metrics.ascent } else { ppem * 0.82 };
    let desc = if metrics.descent < 0.0 { metrics.descent } else { -ppem * 0.22 };
    let line_h = ((asc - desc + metrics.leading.max(0.0)).max(ppem * 1.38)).ceil();

    let (is_grid, _) = detect_face_pixel_grid(&font_ref, ppem, coords, scratch);
    let mut params = if enable_auto {
        PgocParams::auto().with_ppem(f64::from(ppem))
    } else {
        PgocParams::new(PgocMode::Off, 0.0)
    };
    params.pixel_grid_bypass = is_grid;

    let mut rgb = vec![0u8; width * height * 3];
    for i in 0..width * height {
        rgb[i * 3] = bg_rgb[0];
        rgb[i * 3 + 1] = bg_rgb[1];
        rgb[i * 3 + 2] = bg_rgb[2];
    }

    let pad_x = (ppem * 1.1).round().max(16.0);
    let mut baseline_y = (ppem * 1.2).round().max(18.0) + asc.ceil();

    for line in text.split('\n') {
        let mut buf = HrBuffer::new();
        buf.push_str(line);
        buf.set_direction(HrDirection::LeftToRight);
        buf.guess_segment_properties();
        let _ = harfrust::shape(&shaper, &mut buf, ShapeOptions::default());

        let mut pen_x = pad_x;
        for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions().iter()) {
            let gx = pen_x + pos.x_offset as f32 * px_per_unit;
            let gy = baseline_y - pos.y_offset as f32 * px_per_unit;
            pen_x += pos.x_advance as f32 * px_per_unit;

            let gx_floor = gx.floor();
            let sub_dx = f64::from(gx - gx_floor);

            let Some(og) = font_ref.outline_glyphs().get(GlyphId::new(info.glyph_id)) else {
                continue;
            };
            let flat = FlattenPen::new();
            let mut pen = PgocPen::new(flat, params, scratch);
            if og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(coords)), &mut pen).is_err() {
                continue;
            }
            let Ok((mut out_pen, res)) = pen.finish() else { continue; };
            out_pen.finish_open();
            if out_pen.segs.is_empty() {
                continue;
            }

            let left = (out_pen.min_x + sub_dx).floor() as i32 - 1;
            let right = (out_pen.max_x + sub_dx).ceil() as i32 + 1;
            let top = out_pen.max_y.ceil() as i32 + 1;
            let bottom = out_pen.min_y.floor() as i32 - 1;
            let tw = (right - left).max(1) as usize;
            let th = (top - bottom).max(1) as usize;

            let segs: Vec<Seg> = out_pen
                .segs
                .iter()
                .map(|s| Seg {
                    x0: (s.x0 + sub_dx) - left as f64,
                    y0: top as f64 - s.y0,
                    x1: (s.x1 + sub_dx) - left as f64,
                    y1: top as f64 - s.y1,
                })
                .collect();

            let mut cov = vec![0u8; tw * th];
            for y in 0..th {
                for x in 0..tw {
                    let a = analytic_cov_f64(&segs, x as f64, y as f64);
                    cov[y * tw + x] = (a * 255.0 + 0.5).floor() as u8;
                }
            }
            if enable_auto {
                polish_grayscale_bitmap(&mut cov, tw, th, tw, &params, res.coverage_auth, scratch);
            }

            let ox = gx_floor as i32 + left;
            let oy = gy.round() as i32 - top;
            for y in 0..th {
                let sy = oy + y as i32;
                if sy < 0 || sy >= height as i32 {
                    continue;
                }
                for x in 0..tw {
                    let sx = ox + x as i32;
                    if sx < 0 || sx >= width as i32 {
                        continue;
                    }
                    let a = f32::from(cov[y * tw + x]) / 255.0;
                    if a <= 0.0 {
                        continue;
                    }
                    let o = (sy as usize * width + sx as usize) * 3;
                    for c in 0..3 {
                        let dst = f32::from(rgb[o + c]);
                        let src = f32::from(fg_rgb[c]);
                        rgb[o + c] = (dst + (src - dst) * a).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        baseline_y += line_h;
    }

    rgb
}

fn write_png(path: &Path, w: u32, h: u32, rgb: &[u8]) {
    let file = File::create(path).expect("create png");
    let bw = BufWriter::new(file);
    let mut enc = png::Encoder::new(bw, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(rgb).expect("png write");
}

fn blit_rgb(dst: &mut [u8], dw: usize, src: &[u8], sw: usize, sh: usize, ox: usize, oy: usize) {
    for y in 0..sh {
        let doff = ((oy + y) * dw + ox) * 3;
        let soff = y * sw * 3;
        dst[doff..doff + sw * 3].copy_from_slice(&src[soff..soff + sw * 3]);
    }
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "../../experiments/pgoc/retina_study".to_string()),
    );
    let stim_dir = out_dir.join("stimuli");
    fs::create_dir_all(&stim_dir).expect("create retina_study dirs");

    let mut scratch = PgocScratch::default();
    let logical_sizes: [u32; 7] = [10, 11, 12, 13, 14, 15, 16];
    let scales: [u32; 3] = [1, 2, 3];

    let mut all_rows: Vec<CellStats> = Vec::new();
    let mut font_bytes_cache: Vec<Vec<u8>> = Vec::new();

    for spec in FONTS {
        let bytes = fs::read(spec.path).unwrap_or_else(|e| panic!("failed reading {}: {e}", spec.path));
        let font = FontRef::from_index(&bytes, spec.ttc_index).expect("parse font");
        let location = if let Some(w) = spec.wght {
            font.axes().location([(Tag::new(b"wght"), w)])
        } else {
            Location::default()
        };
        let coords = location.coords();

        for &scale in &scales {
            for &lpx in &logical_sizes {
                let st = eval_cell(spec, &font, coords, scale, lpx, &mut scratch);
                all_rows.push(st);
            }
        }
        font_bytes_cache.push(bytes);
    }

    // 1. Write metrics.csv
    let csv_path = out_dir.join("metrics.csv");
    let mut csv = BufWriter::new(File::create(&csv_path).expect("create csv"));
    writeln!(
        csv,
        "font,scale,logical_px,ppem,mean_dx,mean_dy,mean_w_x,mean_auth,changed_pix_pct,\
         phase_peak_cv_stock,phase_peak_cv_auto,phase_mass_cv_stock,phase_mass_cv_auto,\
         phase_ripple_stock,phase_ripple_auto,stem_cv_stock,stem_cv_auto,\
         edge_grad_ratio_stock,edge_grad_ratio_auto,wob_bow_ratio_stock,wob_bow_ratio_auto,\
         counter_ink_gt,counter_ink_stock,counter_ink_auto,contrast_err_pct_stock,contrast_err_pct_auto,\
         centroid_shift_px,centroid_jitter_stock,centroid_jitter_auto,\
         mass_ratio_bow_lin_stock,mass_ratio_bow_lin_auto,mass_ratio_wob_lin_stock,mass_ratio_wob_lin_auto,\
         mass_ratio_cov_stock,mass_ratio_cov_auto,rmse_bow_lstar_stock,rmse_bow_lstar_auto,\
         rmse_wob_lstar_stock,rmse_wob_lstar_auto,rmse_cov_stock,rmse_cov_auto"
    )
    .unwrap();
    for r in &all_rows {
        writeln!(
            csv,
            "{},{},{},{:.1},{:.4},{:.4},{:.3},{:.1},{:.2},{:.3},{:.3},{:.3},{:.3},{:.4},{:.4},\
             {:.3},{:.3},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.2},{:.2},{:.4},{:.4},{:.4},\
             {:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5}",
            r.font_id, r.scale, r.logical_px, r.ppem, r.mean_dx, r.mean_dy, r.mean_w_x, r.mean_auth,
            r.changed_pix_pct, r.phase_peak_cv_stock, r.phase_peak_cv_auto, r.phase_mass_cv_stock,
            r.phase_mass_cv_auto, r.phase_ripple_stock, r.phase_ripple_auto, r.stem_cv_stock,
            r.stem_cv_auto, r.edge_grad_ratio_stock, r.edge_grad_ratio_auto, r.wob_bow_ratio_stock,
            r.wob_bow_ratio_auto, r.counter_ink_gt, r.counter_ink_stock, r.counter_ink_auto,
            r.contrast_err_pct_stock, r.contrast_err_pct_auto, r.centroid_shift_px,
            r.centroid_jitter_stock, r.centroid_jitter_auto, r.mass_ratio_bow_lin_stock,
            r.mass_ratio_bow_lin_auto, r.mass_ratio_wob_lin_stock, r.mass_ratio_wob_lin_auto,
            r.mass_ratio_cov_stock, r.mass_ratio_cov_auto, r.rmse_bow_lstar_stock,
            r.rmse_bow_lstar_auto, r.rmse_wob_lstar_stock, r.rmse_wob_lstar_auto,
            r.rmse_cov_stock, r.rmse_cov_auto
        )
        .unwrap();
    }
    csv.flush().unwrap();

    // 2. Generate 18 native-resolution 2x Retina blinded stimuli pairs (ZERO resampling!)
    //    Covering all 6 typefaces across 20, 24, 28, 32 ppem on Light & Dark surfaces.
    struct BlindStim {
        id: String,
        font_idx: usize,
        logical_px: u32,
        ppem: u32,
        polarity: &'static str,
        fg: [u8; 3],
        bg: [u8; 3],
    }
    let stims: Vec<BlindStim> = vec![
        // Light (#111111 on #FFFFFF) across all 6 typefaces & 20..32 ppem
        BlindStim { id: "r2x_sans_20_light".into(), font_idx: 0, logical_px: 10, ppem: 20, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_sans_24_light".into(), font_idx: 0, logical_px: 12, ppem: 24, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_sans_28_light".into(), font_idx: 0, logical_px: 14, ppem: 28, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_sans_32_light".into(), font_idx: 0, logical_px: 16, ppem: 32, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_serif_24_light".into(), font_idx: 1, logical_px: 12, ppem: 24, polarity: "Light", fg: [28,25,23], bg: [250,248,243] },
        BlindStim { id: "r2x_serif_30_light".into(), font_idx: 1, logical_px: 15, ppem: 30, polarity: "Light", fg: [28,25,23], bg: [250,248,243] },
        BlindStim { id: "r2x_mono_24_light".into(), font_idx: 2, logical_px: 12, ppem: 24, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_thin_24_light".into(), font_idx: 3, logical_px: 12, ppem: 24, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_bold_28_light".into(), font_idx: 4, logical_px: 14, ppem: 28, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        BlindStim { id: "r2x_cjk_24_light".into(), font_idx: 5, logical_px: 12, ppem: 24, polarity: "Light", fg: [17,17,17], bg: [255,255,255] },
        // Dark (#EDEDED on #12141A) across all 6 typefaces & 20..32 ppem
        BlindStim { id: "r2x_sans_24_dark".into(), font_idx: 0, logical_px: 12, ppem: 24, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
        BlindStim { id: "r2x_sans_28_dark".into(), font_idx: 0, logical_px: 14, ppem: 28, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
        BlindStim { id: "r2x_serif_26_dark".into(), font_idx: 1, logical_px: 13, ppem: 26, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
        BlindStim { id: "r2x_mono_24_dark".into(), font_idx: 2, logical_px: 12, ppem: 24, polarity: "Dark", fg: [228,228,231], bg: [15,18,24] },
        BlindStim { id: "r2x_thin_24_dark".into(), font_idx: 3, logical_px: 12, ppem: 24, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
        BlindStim { id: "r2x_thin_32_dark".into(), font_idx: 3, logical_px: 16, ppem: 32, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
        BlindStim { id: "r2x_bold_28_dark".into(), font_idx: 4, logical_px: 14, ppem: 28, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
        BlindStim { id: "r2x_cjk_28_dark".into(), font_idx: 5, logical_px: 14, ppem: 28, polarity: "Dark", fg: [237,237,237], bg: [18,20,26] },
    ];

    let mut manifest_entries = Vec::new();
    let tile_w = 960usize;
    let tile_h = 152usize;

    for st in &stims {
        let spec = &FONTS[st.font_idx];
        let bytes = &font_bytes_cache[st.font_idx];
        let stock_rgb = render_native_text_png(
            bytes, spec.ttc_index, spec.wght, spec.sample_text, st.ppem as f32,
            false, st.fg, st.bg, tile_w, tile_h, &mut scratch,
        );
        let auto_rgb = render_native_text_png(
            bytes, spec.ttc_index, spec.wght, spec.sample_text, st.ppem as f32,
            true, st.fg, st.bg, tile_w, tile_h, &mut scratch,
        );
        write_png(&stim_dir.join(format!("{}_off.png", st.id)), tile_w as u32, tile_h as u32, &stock_rgb);
        write_png(&stim_dir.join(format!("{}_on.png", st.id)), tile_w as u32, tile_h as u32, &auto_rgb);
        manifest_entries.push(format!(
            "  {{\"id\":\"{}\",\"label\":\"{} · {} px @ 2x ({} ppem) · {}\",\"font\":\"{}\",\"logical_px\":{},\"ppem\":{},\"polarity\":\"{}\",\"off\":\"stimuli/{}_off.png\",\"on\":\"stimuli/{}_on.png\",\"w\":{},\"h\":{}}}",
            st.id, spec.label, st.logical_px, st.ppem, st.polarity, spec.id, st.logical_px, st.ppem, st.polarity, st.id, st.id, tile_w, tile_h
        ));
    }

    fs::write(
        out_dir.join("stimuli_manifest.json"),
        format!("[\n{}\n]\n", manifest_entries.join(",\n")),
    )
    .unwrap();

    // 3. Build native-resolution 2x Retina side-by-side contact sheets (OFF left | ON right, 1:1 native pixels!)
    let sheet_w = tile_w * 2 + 4;
    let build_sheet = |indices: &[usize], bg: [u8; 3], fg: [u8; 3], ppem: f32, name: &str, bytes_cache: &[Vec<u8>], sc: &mut PgocScratch| {
        let sh = indices.len() * (tile_h + 2);
        let mut sheet = vec![128u8; sheet_w * sh * 3];
        for (row_i, &fi) in indices.iter().enumerate() {
            let spec = &FONTS[fi];
            let s_rgb = render_native_text_png(&bytes_cache[fi], spec.ttc_index, spec.wght, spec.sample_text, ppem, false, fg, bg, tile_w, tile_h, sc);
            let a_rgb = render_native_text_png(&bytes_cache[fi], spec.ttc_index, spec.wght, spec.sample_text, ppem, true, fg, bg, tile_w, tile_h, sc);
            let oy = row_i * (tile_h + 2);
            blit_rgb(&mut sheet, sheet_w, &s_rgb, tile_w, tile_h, 0, oy);
            blit_rgb(&mut sheet, sheet_w, &a_rgb, tile_w, tile_h, tile_w + 4, oy);
        }
        write_png(&out_dir.join(name), sheet_w as u32, sh as u32, &sheet);
    };

    let all_idx = [0usize, 1, 2, 3, 4, 5];
    build_sheet(&all_idx, [255, 255, 255], [17, 17, 17], 24.0, "sheet_retina_2x_24ppem_light.png", &font_bytes_cache, &mut scratch);
    build_sheet(&all_idx, [18, 20, 26], [237, 237, 237], 24.0, "sheet_retina_2x_24ppem_dark.png", &font_bytes_cache, &mut scratch);
    build_sheet(&all_idx, [255, 255, 255], [17, 17, 17], 28.0, "sheet_retina_2x_28ppem_light.png", &font_bytes_cache, &mut scratch);

    println!("Retina evaluation complete: {} cells written to {}", all_rows.len(), csv_path.display());
}
