//! Production-Readiness Engineering Audit for Experimental `PgocMode::AutoNeed`.
//!
//! Strictly read-only relative to `PgocMode::Auto` and `PgocMode::AutoNeed`: both frozen
//! algorithms remain 100% bit-for-bit untouched for the blinded visual evaluation.
//!
//! Covers all five production-engineering investigations:
//!   1. Complete Stage 1 (outline geometry) + Stage 2 (bitmap coverage polish) CPU cost
//!      benchmark across Latin, Serif, Mono, Arabic, Devanagari, Dense CJK Sans, and
//!      Ultra-Complex CJK Serif (mean, p50, p95, p99, max, ns/pixel, 500-glyph page budget).
//!   2. Standalone Stage 1 ray-cast acceleration prototypes (SoA precomputed normals + AABB,
//!      exact uniform-grid Amanatides-Woo DDA, and 1-ray vs 3-ray ablation) plus Stage 2
//!      integer/LUT fast-path benchmark, measuring exact speedup & fidelity vs reference.
//!   3. Empirical validation of the discrete 4-direction cross-section width estimator
//!      (`measure_cross_section_width` + `polish_grayscale_bitmap_auto_need`) across all
//!      16 fractional `(dx, dy)` phases and angles `0..90 deg` on synthetic bars + real glyphs.
//!   4. Geometry edge-case audit: complex-outline subsampling (`stride = pts / 240`), acute
//!      corners (self-hit & miter amplification), 2-pass contour smoothing (clearance-cap
//!      leakage & serif-to-stem bleed), and off-curve control-point clearance.
//!   5. Compositor-aware dark-mode enhancement vs single-mask caching & Porter-Duff
//!      transparent composition (`dst_alpha < 1`), plus diagnostic PNG contact sheets.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use clearstem::darken::{ContourCmd, signed_area};
use clearstem::pgoc::{
    PgocMode, PgocParams, PgocPen, PgocScratch, auto_need_compositing_scale,
    auto_need_local_necessity, polish_grayscale_bitmap,
};
use harfrust::{Buffer as HrBuffer, Direction as HrDirection, Font as HrFont, ShapeOptions, ShaperFont};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

// ============================================================================
// Exact analytical outline rasterizer (matches need_eval.rs & clearstem-wasm)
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
        if depth >= 8 || (mx - lx).hypot(my - ly) <= 0.02 {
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
        if depth >= 8 || d1.max(d2) <= 0.02 {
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

struct NullPen {
    count: usize,
}
impl OutlinePen for NullPen {
    fn move_to(&mut self, _x: f32, _y: f32) { self.count += 1; }
    fn line_to(&mut self, _x: f32, _y: f32) { self.count += 1; }
    fn quad_to(&mut self, _cx: f32, _cy: f32, _x: f32, _y: f32) { self.count += 1; }
    fn curve_to(&mut self, _c1x: f32, _c1y: f32, _c2x: f32, _c2y: f32, _x: f32, _y: f32) { self.count += 1; }
    fn close(&mut self) { self.count += 1; }
}

struct CollectCmdPen {
    cmds: Vec<ContourCmd>,
    contours: Vec<(usize, usize)>,
    cur_start: usize,
}
impl CollectCmdPen {
    fn new() -> Self {
        Self {
            cmds: Vec::with_capacity(256),
            contours: Vec::with_capacity(32),
            cur_start: 0,
        }
    }
    fn flush(&mut self) {
        let end = self.cmds.len();
        if end > self.cur_start {
            self.contours.push((self.cur_start, end));
            self.cur_start = end;
        }
    }
}
impl OutlinePen for CollectCmdPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.flush();
        self.cur_start = self.cmds.len();
        self.cmds.push(ContourCmd::MoveTo(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.cmds.push(ContourCmd::LineTo(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.cmds.push(ContourCmd::QuadTo(cx, cy, x, y));
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.cmds.push(ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y));
    }
    fn close(&mut self) {
        self.cmds.push(ContourCmd::Close);
        self.flush();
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
            core::mem::swap(&mut x0, &mut x1);
            core::mem::swap(&mut y0, &mut y1);
        }
        if y1 <= y_top || y0 >= y_bot {
            continue;
        }
        let inv_dy = 1.0 / (y1 - y0);
        let t0 = ((y_top - y0) * inv_dy).clamp(0.0, 1.0);
        let t1 = ((y_bot - y0) * inv_dy).clamp(0.0, 1.0);
        if t1 <= t0 {
            continue;
        }
        let ya = y0 + (y1 - y0) * t0;
        let yb = y0 + (y1 - y0) * t1;
        let xa = x0 + (x1 - x0) * t0;
        let xb = x0 + (x1 - x0) * t1;
        let dy = yb - ya;

        let x_min = xa.min(xb);
        let x_max = xa.max(xb);
        if x_max <= x_left {
            area += dir * dy;
        } else if x_min >= x_right {
            continue;
        } else if (xb - xa).abs() < 1e-12 {
            area += dir * dy * (x_right - xa).clamp(0.0, 1.0);
        } else {
            let slope_y_per_x = (yb - ya) / (xb - xa);
            let xl = x_min.max(x_left);
            let xr = x_max.min(x_right);
            if x_min < x_left {
                let y_at_l = ya + (x_left - xa) * slope_y_per_x;
                let dy_left = if xa < xb { y_at_l - ya } else { yb - y_at_l };
                area += dir * dy_left.max(0.0);
            }
            if xr > xl {
                let y_at_xl = ya + (xl - xa) * slope_y_per_x;
                let y_at_xr = ya + (xr - xa) * slope_y_per_x;
                let dy_mid = (y_at_xr - y_at_xl).abs();
                let avg_x = 0.5 * (xl + xr);
                area += dir * dy_mid * (x_right - avg_x).clamp(0.0, 1.0);
            }
        }
    }
    area.abs().clamp(0.0, 1.0)
}

#[derive(Clone)]
struct GlyphBmp {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    cov: Vec<u8>,
}

fn rasterize_segs(segs: &[Seg], x0: i32, y0: i32, w: usize, h: usize, dx: f64, dy: f64) -> GlyphBmp {
    let mut cov = vec![0u8; w * h];
    let shifted: Vec<Seg> = if dx != 0.0 || dy != 0.0 {
        segs.iter()
            .map(|s| Seg {
                x0: s.x0 + dx,
                y0: s.y0 + dy,
                x1: s.x1 + dx,
                y1: s.y1 + dy,
            })
            .collect()
    } else {
        segs.to_vec()
    };
    for row in 0..h {
        let py = (y0 + row as i32) as f64;
        for col in 0..w {
            let px = (x0 + col as i32) as f64;
            let a = analytic_cov_f64(&shifted, px, py);
            cov[row * w + col] = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    GlyphBmp { x0, y0, w, h, cov }
}

fn rasterize_glyph(
    font: &FontRef<'_>,
    gid: GlyphId,
    ppem: f32,
    coords: &[NormalizedCoord],
    mode: PgocMode,
    dx: f64,
    dy: f64,
    scratch: &mut PgocScratch,
) -> (GlyphBmp, u8) {
    let outlines = font.outline_glyphs();
    let Some(og) = outlines.get(gid) else {
        return (GlyphBmp { x0: 0, y0: 0, w: 0, h: 0, cov: Vec::new() }, 0);
    };
    let size = Size::new(ppem);
    let loc = LocationRef::new(coords);
    let mut pen = FlattenPen::new();
    let mut auth = 0u8;
    if mode == PgocMode::Off {
        let _ = og.draw(DrawSettings::unhinted(size, loc), &mut pen);
    } else {
        let params = match mode {
            PgocMode::Auto => PgocParams::auto().with_ppem(f64::from(ppem)),
            PgocMode::AutoNeed => PgocParams::auto_need().with_ppem(f64::from(ppem)),
            _ => PgocParams::new(mode, 1.0).with_ppem(f64::from(ppem)),
        };
        let mut pgoc_pen = PgocPen::new(pen, params, scratch);
        let _ = og.draw(DrawSettings::unhinted(size, loc), &mut pgoc_pen);
        let (p_out, res) = pgoc_pen.finish().expect("pgoc finish");
        pen = p_out;
        auth = res.coverage_auth;
    }
    pen.finish_open();
    if pen.segs.is_empty() {
        return (GlyphBmp { x0: 0, y0: 0, w: 0, h: 0, cov: Vec::new() }, 0);
    }
    // Flip Y to screen-down coordinates
    let segs_down: Vec<Seg> = pen
        .segs
        .iter()
        .map(|s| Seg { x0: s.x0, y0: -s.y0, x1: s.x1, y1: -s.y1 })
        .collect();
    let min_x = segs_down.iter().fold(1e12f64, |a, s| a.min(s.x0).min(s.x1));
    let max_x = segs_down.iter().fold(-1e12f64, |a, s| a.max(s.x0).max(s.x1));
    let min_y = segs_down.iter().fold(1e12f64, |a, s| a.min(s.y0).min(s.y1));
    let max_y = segs_down.iter().fold(-1e12f64, |a, s| a.max(s.y0).max(s.y1));
    let x0 = (min_x.floor() as i32) - 2;
    let y0 = (min_y.floor() as i32) - 2;
    let x1 = (max_x.ceil() as i32) + 2;
    let y1 = (max_y.ceil() as i32) + 2;
    let w = (x1 - x0).max(1) as usize;
    let h = (y1 - y0).max(1) as usize;
    let mut bmp = rasterize_segs(&segs_down, x0, y0, w, h, dx, dy);
    if (mode == PgocMode::Auto || mode == PgocMode::AutoNeed) && auth > 0 {
        let params = match mode {
            PgocMode::Auto => PgocParams::auto().with_ppem(f64::from(ppem)),
            PgocMode::AutoNeed => PgocParams::auto_need().with_ppem(f64::from(ppem)),
            _ => unreachable!(),
        };
        polish_grayscale_bitmap(&mut bmp.cov, bmp.w, bmp.h, bmp.w, &params, auth, scratch);
    }
    (bmp, auth)
}

#[inline]
fn srgb_to_lin(v: f64) -> f64 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn lin_to_lstar(y: f64) -> f64 {
    let yc = y.max(0.0);
    let f = if yc > 0.008856 { yc.cbrt() } else { 7.787 * yc + 16.0 / 116.0 };
    ((116.0 * f - 16.0) / 100.0).clamp(0.0, 1.0)
}

fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn write_rgb_png(path: &Path, w: usize, h: usize, rgb: &[u8]) {
    let f = File::create(path).expect("create png");
    let bw = BufWriter::new(f);
    let mut enc = png::Encoder::new(bw, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(rgb).expect("png data");
}

// ============================================================================
// Font Loading Helper & Multilingual Corpora
// ============================================================================

struct LoadedFont {
    _name: &'static str,
    bytes: Vec<u8>,
    index: u32,
    wght: Option<f32>,
}

impl LoadedFont {
    fn load(name: &'static str, path: &str, index: u32, wght: Option<f32>) -> Self {
        let bytes = fs::read(path).unwrap_or_else(|e| panic!("failed to read {path}: {e}"));
        Self { _name: name, bytes, index, wght }
    }

    fn font_ref(&self) -> FontRef<'_> {
        FontRef::from_index(&self.bytes, self.index).expect("font ref")
    }

    fn coords(&self) -> Vec<NormalizedCoord> {
        let f = self.font_ref();
        match self.wght {
            Some(w) => f.axes().location([("wght", w)]).coords().to_vec(),
            None => Vec::new(),
        }
    }
}

const LATIN_CHARS: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,;:!?()[]{}<>+-=*/%&@#$~";

const ARABIC_TEXT: &str =
    "العربية لغة جميلة ومهمة للتواصل العلمي والأدبي في جميع أنحاء العالم المعاصر. نختبر جودة عرض الحروف العربية المتصلة والمنفصلة والنقاط والتشكيل بدقة عالية ٠١٢٣٤٥٦٧٨٩.";

const DEVANAGARI_TEXT: &str =
    "हिन्दी भारत की प्रमुख भाषा है। हम जटिल संयुक्ताक्षर, मात्राओं और सूक्ष्म रेखाओं की स्पष्टता का परीक्षण कर रहे हैं। क्ष त्र ज्ञ श्र द्व द्ध प्र क्र स्म स्त ०१२३४५६७८९।";

const CJK_200_CHARS: &str = concat!(
    "一二三四五六七八九十上下左右中大小人口手目耳口日月木火水金土山川田禾竹米糸言貝車門雨",
    "永電機響鬱議鷹驚龍龜鐵讀灣變體學國語文字標準高解像度漢字可讀性檢證複雜畫數細橫空間保持",
    "比較評價設計開發系統程式語言編譯器效能最佳化演算法幾何光學補償輪廓渲染像素對齊網格微調",
    "東京大阪京都橫濱名古屋札幌福岡神戶廣島仙台千葉埼玉靜岡新潟熊本鹿兒島沖繩北海道九州本州",
    "鸞齉鑿麤籲灪靐飍龘轟驫鱻羴毳蠱囊鬱驟鬮鰱鶴齡龐龍廳灣讚鑰鑑鑄鑽鑑鑲鑼鑿響顧顯飄飛饒"
);

const DENSE_CJK_TOP15: &str = "鬱鸞齉鑿麤響議鷹驚龍龜灣讀鐵變";

fn collect_gids_from_chars(font: &FontRef<'_>, chars: &str) -> Vec<(char, GlyphId)> {
    let cm = font.charmap();
    let outlines = font.outline_glyphs();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for ch in chars.chars() {
        if let Some(gid) = cm.map(ch) {
            if gid != GlyphId::NOTDEF && seen.insert(gid) && outlines.get(gid).is_some() {
                out.push((ch, gid));
            }
        }
    }
    out
}

fn collect_gids_shaped(font_bytes: &[u8], index: u32, text: &str, rtl: bool) -> Vec<(char, GlyphId)> {
    let face = FontRef::from_index(font_bytes, index).expect("font ref");
    let outlines = face.outline_glyphs();
    let hr_font = HrFont::new(font_bytes.to_vec(), index).expect("hr font");
    let shaper = ShaperFont::new(&hr_font);
    let mut buf = HrBuffer::new();
    buf.push_str(text);
    buf.set_direction(if rtl { HrDirection::RightToLeft } else { HrDirection::LeftToRight });
    buf.guess_segment_properties();
    let _ = harfrust::shape(&shaper, &mut buf, ShapeOptions::default());
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for info in buf.glyph_infos() {
        let gid = GlyphId::new(info.glyph_id);
        if gid != GlyphId::NOTDEF && seen.insert(gid) && outlines.get(gid).is_some() {
            out.push(('?', gid));
        }
    }
    out
}

// ============================================================================
// Standalone Exact Stage-1 Geometry Representation for Audits & Acceleration
// (Mirrors pgoc.rs flattening & winding EXACTLY without touching pgoc.rs!)
// ============================================================================

struct FlatOutline {
    // Raw outline points & on-curve flags per contour
    emb_pts: Vec<(f32, f32)>,
    emb_on_curve: Vec<bool>,
    emb_pt_ranges: Vec<(usize, usize)>,
    // Flattened polygon matching pgoc.rs `analyze_scratch_input` (tol = 0.04, max_depth = 7)
    pts: Vec<(f64, f64)>,
    c_ranges: Vec<(usize, usize)>,
    main_sign: f64,
    max_t: f64,
    w_hyd: f64,
    bbox: (f64, f64, f64, f64),
}

fn flat_quad_pgoc(pts: &mut Vec<(f64, f64)>, c_start: usize, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), depth: u8) {
    let mx = 0.25 * p0.0 + 0.5 * p1.0 + 0.25 * p2.0;
    let my = 0.25 * p0.1 + 0.5 * p1.1 + 0.25 * p2.1;
    let lx = 0.5 * (p0.0 + p2.0);
    let ly = 0.5 * (p0.1 + p2.1);
    if depth >= 7 || (mx - lx).hypot(my - ly) <= 0.04 {
        if pts.len() == c_start || (pts.last().unwrap().0 - p2.0).abs() >= 1e-6 || (pts.last().unwrap().1 - p2.1).abs() >= 1e-6 {
            pts.push(p2);
        }
        return;
    }
    let q0 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
    let q1 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
    flat_quad_pgoc(pts, c_start, p0, q0, (mx, my), depth + 1);
    flat_quad_pgoc(pts, c_start, (mx, my), q1, p2, depth + 1);
}

fn flat_cubic_pgoc(
    pts: &mut Vec<(f64, f64)>,
    c_start: usize,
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
    if depth >= 7 || d1.max(d2) <= 0.04 {
        if pts.len() == c_start || (pts.last().unwrap().0 - p3.0).abs() >= 1e-6 || (pts.last().unwrap().1 - p3.1).abs() >= 1e-6 {
            pts.push(p3);
        }
        return;
    }
    let p01 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
    let p12 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
    let p23 = (0.5 * (p2.0 + p3.0), 0.5 * (p2.1 + p3.1));
    let p012 = (0.5 * (p01.0 + p12.0), 0.5 * (p01.1 + p12.1));
    let p123 = (0.5 * (p12.0 + p23.0), 0.5 * (p12.1 + p23.1));
    let p0123 = (0.5 * (p012.0 + p123.0), 0.5 * (p012.1 + p123.1));
    flat_cubic_pgoc(pts, c_start, p0, p01, p012, p0123, depth + 1);
    flat_cubic_pgoc(pts, c_start, p0123, p123, p23, p3, depth + 1);
}

fn extract_flat_outline(
    font: &FontRef<'_>,
    gid: GlyphId,
    ppem: f32,
    coords: &[NormalizedCoord],
) -> Option<FlatOutline> {
    let og = font.outline_glyphs().get(gid)?;
    let mut cp = CollectCmdPen::new();
    og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(coords)), &mut cp).ok()?;
    cp.flush();
    if cp.contours.is_empty() {
        return None;
    }

    let mut emb_pts = Vec::with_capacity(cp.cmds.len() * 2);
    let mut emb_on_curve = Vec::with_capacity(cp.cmds.len() * 2);
    let mut emb_pt_ranges = Vec::with_capacity(cp.contours.len());
    let mut pts = Vec::with_capacity(cp.cmds.len() * 3);
    let mut c_ranges = Vec::with_capacity(cp.contours.len());
    let mut total_area = 0.0f32;
    let (mut gx0, mut gx1, mut gy0, mut gy1) = (1e12f64, -1e12f64, 1e12f64, -1e12f64);

    for &(cs, ce) in &cp.contours {
        let p_start = emb_pts.len();
        let f_start = pts.len();
        let mut cur = (0.0f64, 0.0f64);
        let mut start = (0.0f64, 0.0f64);
        let mut has_cur = false;

        for &cmd in &cp.cmds[cs..ce] {
            match cmd {
                ContourCmd::MoveTo(x, y) => {
                    emb_pts.push((x, y));
                    emb_on_curve.push(true);
                    let p = (f64::from(x), f64::from(y));
                    pts.push(p);
                    cur = p;
                    start = p;
                    has_cur = true;
                    gx0 = gx0.min(p.0); gx1 = gx1.max(p.0);
                    gy0 = gy0.min(p.1); gy1 = gy1.max(p.1);
                }
                ContourCmd::LineTo(x, y) => {
                    emb_pts.push((x, y));
                    emb_on_curve.push(true);
                    let p = (f64::from(x), f64::from(y));
                    if pts.len() == f_start || (pts.last().unwrap().0 - p.0).abs() >= 1e-6 || (pts.last().unwrap().1 - p.1).abs() >= 1e-6 {
                        pts.push(p);
                    }
                    cur = p;
                    gx0 = gx0.min(p.0); gx1 = gx1.max(p.0);
                    gy0 = gy0.min(p.1); gy1 = gy1.max(p.1);
                }
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    emb_pts.push((cx, cy));
                    emb_on_curve.push(false);
                    emb_pts.push((x, y));
                    emb_on_curve.push(true);
                    let p1 = (f64::from(cx), f64::from(cy));
                    let p2 = (f64::from(x), f64::from(y));
                    if has_cur {
                        flat_quad_pgoc(&mut pts, f_start, cur, p1, p2, 0);
                    }
                    cur = p2;
                    gx0 = gx0.min(p2.0); gx1 = gx1.max(p2.0);
                    gy0 = gy0.min(p2.1); gy1 = gy1.max(p2.1);
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    emb_pts.push((c1x, c1y));
                    emb_on_curve.push(false);
                    emb_pts.push((c2x, c2y));
                    emb_on_curve.push(false);
                    emb_pts.push((x, y));
                    emb_on_curve.push(true);
                    let p1 = (f64::from(c1x), f64::from(c1y));
                    let p2 = (f64::from(c2x), f64::from(c2y));
                    let p3 = (f64::from(x), f64::from(y));
                    if has_cur {
                        flat_cubic_pgoc(&mut pts, f_start, cur, p1, p2, p3, 0);
                    }
                    cur = p3;
                    gx0 = gx0.min(p3.0); gx1 = gx1.max(p3.0);
                    gy0 = gy0.min(p3.1); gy1 = gy1.max(p3.1);
                }
                ContourCmd::Close => {
                    if has_cur && pts.len() > f_start {
                        let last = *pts.last().unwrap();
                        if (last.0 - start.0).abs() < 1e-6 && (last.1 - start.1).abs() < 1e-6 {
                            pts.pop();
                        }
                    }
                }
            }
        }
        let p_end = emb_pts.len();
        total_area += signed_area(&emb_pts[p_start..p_end]);
        emb_pt_ranges.push((p_start, p_end));
        let f_end = pts.len();
        if f_end - f_start >= 2 {
            c_ranges.push((f_start, f_end));
        }
    }

    if total_area.abs() < 1e-5 || c_ranges.is_empty() {
        return None;
    }

    // Compute exact polygon area & perimeter for w_hyd
    let mut poly_area = 0.0f64;
    let mut poly_perim = 0.0f64;
    for &(s, e) in &c_ranges {
        let n = e - s;
        for i in 0..n {
            let a = pts[s + i];
            let b = pts[s + (i + 1) % n];
            poly_area += a.0 * b.1 - b.0 * a.1;
            poly_perim += (b.0 - a.0).hypot(b.1 - a.1);
        }
    }
    let w_hyd = if poly_perim > 1e-6 { poly_area.abs() / poly_perim } else { 1.0 };
    let main_sign = if total_area > 0.0 { 1.0 } else { -1.0 };
    let max_t = 0.60 * (gx1 - gx0).hypot(gy1 - gy0).max(1.0);

    Some(FlatOutline {
        emb_pts,
        emb_on_curve,
        emb_pt_ranges,
        pts,
        c_ranges,
        main_sign,
        max_t,
        w_hyd,
        bbox: (gx0, gy0, gx1, gy1),
    })
}

#[inline]
fn normalize_f32(x: f32, y: f32) -> Option<(f32, f32)> {
    let l = x.hypot(y);
    if l > 1e-6 { Some((x / l, y / l)) } else { None }
}

// ============================================================================
// Ray-Cast Variants for Module 2 Acceleration & Module 4 Subsampling Audit
// ============================================================================

#[derive(Clone, Copy)]
struct PrecompSeg {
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
}

fn build_precomp_segs(fo: &FlatOutline) -> Vec<PrecompSeg> {
    let mut out = Vec::with_capacity(fo.pts.len());
    for &(s, e) in &fo.c_ranges {
        let n = e - s;
        if n < 2 { continue; }
        for k in 0..n {
            let p0 = fo.pts[s + k];
            let p1 = fo.pts[s + (k + 1) % n];
            let ex = p1.0 - p0.0;
            let ey = p1.1 - p0.1;
            let elen = ex.hypot(ey);
            if elen < 1e-6 { continue; }
            let inv = 1.0 / elen;
            // Pad AABB by 0.015 * segment extent to match u in [-0.01, 1.01] endpoint tolerance!
            let pad_x = 0.015 * ex.abs() + 1e-4;
            let pad_y = 0.015 * ey.abs() + 1e-4;
            out.push(PrecompSeg {
                x0: p0.0,
                y0: p0.1,
                ex,
                ey,
                out_nx: fo.main_sign * ey * inv,
                out_ny: -fo.main_sign * ex * inv,
                min_x: p0.0.min(p1.0) - pad_x,
                max_x: p0.0.max(p1.0) + pad_x,
                min_y: p0.1.min(p1.1) - pad_y,
                max_y: p0.1.max(p1.1) + pad_y,
            });
        }
    }
    out
}

/// Uniform spatial grid with zero-allocation CSR/linked-list layout & exact DDA traversal.
struct UniformGrid {
    nx: usize,
    ny: usize,
    x0: f64,
    y0: f64,
    inv_dx: f64,
    inv_dy: f64,
    dx: f64,
    dy: f64,
    cell_offsets: Vec<u32>,
    cell_segs: Vec<u32>,
    segs: Vec<PrecompSeg>,
}

impl UniformGrid {
    fn build(fo: &FlatOutline, grid_dim: usize) -> Self {
        let segs = build_precomp_segs(fo);
        let nx = grid_dim;
        let ny = grid_dim;
        let (mut gx0, mut gy0, mut gx1, mut gy1) = fo.bbox;
        for seg in &segs {
            gx0 = gx0.min(seg.min_x);
            gy0 = gy0.min(seg.min_y);
            gx1 = gx1.max(seg.max_x);
            gy1 = gy1.max(seg.max_y);
        }
        let pad = 1e-3;
        let x0 = gx0 - pad;
        let y0 = gy0 - pad;
        let w = (gx1 - gx0 + 2.0 * pad).max(1e-3);
        let h = (gy1 - gy0 + 2.0 * pad).max(1e-3);
        let dx = w / nx as f64;
        let dy = h / ny as f64;
        let inv_dx = 1.0 / dx;
        let inv_dy = 1.0 / dy;

        let n_cells = nx * ny;
        let mut counts = vec![0u32; n_cells];
        for seg in &segs {
            let cx0 = (((seg.min_x - x0) * inv_dx).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let cx1 = (((seg.max_x - x0) * inv_dx).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let cy0 = (((seg.min_y - y0) * inv_dy).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let cy1 = (((seg.max_y - y0) * inv_dy).floor() as isize).clamp(0, ny as isize - 1) as usize;
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    counts[cy * nx + cx] += 1;
                }
            }
        }
        let mut cell_offsets = vec![0u32; n_cells + 1];
        for i in 0..n_cells {
            cell_offsets[i + 1] = cell_offsets[i] + counts[i];
        }
        let total = cell_offsets[n_cells] as usize;
        let mut cell_segs = vec![0u32; total];
        let mut cursor = cell_offsets[..n_cells].to_vec();
        for (si, seg) in segs.iter().enumerate() {
            let cx0 = (((seg.min_x - x0) * inv_dx).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let cx1 = (((seg.max_x - x0) * inv_dx).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let cy0 = (((seg.min_y - y0) * inv_dy).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let cy1 = (((seg.max_y - y0) * inv_dy).floor() as isize).clamp(0, ny as isize - 1) as usize;
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let c = cy * nx + cx;
                    cell_segs[cursor[c] as usize] = si as u32;
                    cursor[c] += 1;
                }
            }
        }
        Self { nx, ny, x0, y0, inv_dx, inv_dy, dx, dy, cell_offsets, cell_segs, segs }
    }

    /// Exact Amanatides-Woo DDA single-ray cast: guaranteed bit-exact identical hit to brute force!
    #[inline]
    fn cast_single_ray(&self, ox: f64, oy: f64, drx: f64, dry: f64, inward: bool, max_t: f64) -> f64 {
        let mut cx = ((ox - self.x0) * self.inv_dx).floor() as isize;
        let mut cy = ((oy - self.y0) * self.inv_dy).floor() as isize;
        let nx = self.nx as isize;
        let ny = self.ny as isize;

        // Clamp start into grid if just on boundary
        cx = cx.clamp(0, nx - 1);
        cy = cy.clamp(0, ny - 1);

        let (step_x, mut t_max_x, t_delta_x) = if drx > 1e-12 {
            let next_bx = self.x0 + (cx + 1) as f64 * self.dx;
            (1isize, (next_bx - ox) / drx, self.dx / drx)
        } else if drx < -1e-12 {
            let next_bx = self.x0 + cx as f64 * self.dx;
            (-1isize, (next_bx - ox) / drx, -self.dx / drx)
        } else {
            (0isize, f64::INFINITY, f64::INFINITY)
        };

        let (step_y, mut t_max_y, t_delta_y) = if dry > 1e-12 {
            let next_by = self.y0 + (cy + 1) as f64 * self.dy;
            (1isize, (next_by - oy) / dry, self.dy / dry)
        } else if dry < -1e-12 {
            let next_by = self.y0 + cy as f64 * self.dy;
            (-1isize, (next_by - oy) / dry, -self.dy / dry)
        } else {
            (0isize, f64::INFINITY, f64::INFINITY)
        };

        let mut best_t = f64::INFINITY;

        loop {
            let cell = (cy as usize) * self.nx + (cx as usize);
            let s0 = self.cell_offsets[cell] as usize;
            let s1 = self.cell_offsets[cell + 1] as usize;
            for &si in &self.cell_segs[s0..s1] {
                let seg = &self.segs[si as usize];
                let ndot = drx * seg.out_nx + dry * seg.out_ny;
                if inward {
                    if ndot <= 0.20 { continue; }
                } else if ndot >= -0.20 {
                    continue;
                }
                let denom = drx * seg.ey - dry * seg.ex;
                if denom.abs() < 1e-9 { continue; }
                let ax = seg.x0 - ox;
                let ay = seg.y0 - oy;
                let t = (ax * seg.ey - ay * seg.ex) / denom;
                if t <= 0.04 || t >= best_t || t > max_t { continue; }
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
                if cx < 0 || cx >= nx { break; }
            } else {
                t_cur = t_max_y;
                t_max_y += t_delta_y;
                cy += step_y;
                if cy < 0 || cy >= ny { break; }
            }
            if t_cur > max_t { break; }
        }
        best_t
    }

    #[inline]
    fn cast_fan(&self, ox: f64, oy: f64, rx: f64, ry: f64, inward: bool, max_t: f64, three_ray: bool) -> Option<f64> {
        const C12: f64 = 0.9781476;
        const S12: f64 = 0.2079117;
        let mut best = self.cast_single_ray(ox, oy, rx, ry, inward, max_t);
        if three_ray {
            let cap = best.min(max_t);
            let t1 = self.cast_single_ray(ox, oy, rx * C12 - ry * S12, rx * S12 + ry * C12, inward, cap);
            if t1 < best { best = t1; }
            let cap2 = best.min(max_t);
            let t2 = self.cast_single_ray(ox, oy, rx * C12 + ry * S12, -rx * S12 + ry * C12, inward, cap2);
            if t2 < best { best = t2; }
        }
        if best.is_finite() { Some(best) } else { None }
    }
}

fn cast_brute_current(fo: &FlatOutline, ox: f64, oy: f64, rx: f64, ry: f64, inward: bool, subsampled: bool) -> Option<f64> {
    const C12: f64 = 0.9781476;
    const S12: f64 = 0.2079117;
    let dirs = [
        (rx, ry),
        (rx * C12 - ry * S12, rx * S12 + ry * C12),
        (rx * C12 + ry * S12, -rx * S12 + ry * C12),
    ];
    let mut best_t = f64::INFINITY;
    let stride = if subsampled { (fo.pts.len() / 240).max(1) } else { 1 };
    for &(s, e) in &fo.c_ranges {
        let n = e - s;
        if n < 2 { continue; }
        let mut k = 0usize;
        while k < n {
            let p0 = fo.pts[s + k];
            let p1 = fo.pts[s + ((k + stride).min(n) % n)];
            k += stride;
            let ex = p1.0 - p0.0;
            let ey = p1.1 - p0.1;
            let elen = ex.hypot(ey);
            if elen < 1e-6 { continue; }
            let e_out_x = fo.main_sign * (ey / elen);
            let e_out_y = -fo.main_sign * (ex / elen);
            let ax = p0.0 - ox;
            let ay = p0.1 - oy;
            for &(drx, dry) in &dirs {
                let ndot = drx * e_out_x + dry * e_out_y;
                if inward {
                    if ndot <= 0.20 { continue; }
                } else if ndot >= -0.20 {
                    continue;
                }
                let denom = drx * ey - dry * ex;
                if denom.abs() < 1e-9 { continue; }
                let t = (ax * ey - ay * ex) / denom;
                if t <= 0.04 || t >= best_t || t > fo.max_t { continue; }
                let u = (ax * dry - ay * drx) / denom;
                if (-0.01..=1.01).contains(&u) {
                    best_t = t;
                }
            }
        }
    }
    if best_t.is_finite() { Some(best_t) } else { None }
}

fn cast_precomp_soa(segs: &[PrecompSeg], ox: f64, oy: f64, rx: f64, ry: f64, inward: bool, max_t: f64) -> Option<f64> {
    const C12: f64 = 0.9781476;
    const S12: f64 = 0.2079117;
    let dirs = [
        (rx, ry),
        (rx * C12 - ry * S12, rx * S12 + ry * C12),
        (rx * C12 + ry * S12, -rx * S12 + ry * C12),
    ];
    let mut best_t = f64::INFINITY;
    for seg in segs {
        // Quick directional bbox cull against the central ray half-space (padded for ±12 deg)
        let ax = seg.x0 - ox;
        let ay = seg.y0 - oy;
        for &(drx, dry) in &dirs {
            let ndot = drx * seg.out_nx + dry * seg.out_ny;
            if inward {
                if ndot <= 0.20 { continue; }
            } else if ndot >= -0.20 {
                continue;
            }
            let denom = drx * seg.ey - dry * seg.ex;
            if denom.abs() < 1e-9 { continue; }
            let t = (ax * seg.ey - ay * seg.ex) / denom;
            if t <= 0.04 || t >= best_t || t > max_t { continue; }
            let u = (ax * dry - ay * drx) / denom;
            if (-0.01..=1.01).contains(&u) {
                best_t = t;
            }
        }
    }
    if best_t.is_finite() { Some(best_t) } else { None }
}

struct VertexRayInfo {
    ox: f64,
    oy: f64,
    ux: f64,
    uy: f64,
    miter: f64,
    corner_angle_deg: f64,
    is_convex: bool,
}

fn extract_on_curve_rays(fo: &FlatOutline) -> Vec<VertexRayInfo> {
    let sign = fo.main_sign as f32;
    let mut out = Vec::new();
    for &(p_start, p_end) in &fo.emb_pt_ranges {
        let n = p_end - p_start;
        if n < 2 { continue; }
        for i in 0..n {
            if !fo.emb_on_curve[p_start + i] { continue; }
            let cur = fo.emb_pts[p_start + i];
            let mut prev = cur;
            for step in 1..n {
                let p = fo.emb_pts[p_start + ((i + n - step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 { prev = p; break; }
            }
            let mut next = cur;
            for step in 1..n {
                let p = fo.emb_pts[p_start + ((i + step) % n)];
                if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 { next = p; break; }
            }
            let in_dir = normalize_f32(cur.0 - prev.0, cur.1 - prev.1);
            let out_dir = normalize_f32(next.0 - cur.0, next.1 - cur.1);
            if let (Some((ix, iy)), Some((ox_d, oy_d))) = (in_dir, out_dir) {
                let n1 = (sign * iy, -sign * ix);
                let n2 = (sign * oy_d, -sign * ox_d);
                let bx = n1.0 + n2.0;
                let by = n1.1 + n2.1;
                let blen = bx.hypot(by);
                let (ux, uy, miter) = if blen > 1e-4 {
                    let u_x = bx / blen;
                    let u_y = by / blen;
                    let cos_h = (u_x * n1.0 + u_y * n1.1).max(1.0 / 1.5);
                    (f64::from(u_x), f64::from(u_y), f64::from(1.0 / cos_h))
                } else {
                    (f64::from(n1.0), f64::from(n1.1), 1.0)
                };
                // Interior angle between (-in_dir) and (out_dir)
                let dot_legs = (-(ix * ox_d + iy * oy_d)).clamp(-1.0, 1.0);
                let angle_deg = f64::from(dot_legs.acos()).to_degrees();
                // Cross product of in_dir x out_dir vs winding sign tells convex vs concave
                let cross = ix * oy_d - iy * ox_d;
                let is_convex = (cross * sign) > 0.0;
                out.push(VertexRayInfo {
                    ox: f64::from(cur.0),
                    oy: f64::from(cur.1),
                    ux,
                    uy,
                    miter,
                    corner_angle_deg: angle_deg,
                    is_convex,
                });
            }
        }
    }
    out
}

// ============================================================================
// Stage 2 Fast-Path Prototype (Fixed-Point Integer + 256-Entry LUT N(W))
// ============================================================================

fn build_need_lut(w_n_px: f64) -> [i32; 1024] {
    // Indexed by w_q6 = round(W_local * 64), covering 0..16 px
    let mut lut = [0i32; 1024];
    for i in 0..1024 {
        let w = i as f64 / 64.0;
        lut[i] = (auto_need_local_necessity(w, w_n_px) * 256.0).round() as i32;
    }
    lut
}

#[inline]
fn measure_cs_fast_q6(
    snap: &[u8],
    width: usize,
    rows: usize,
    x: usize,
    y: usize,
    dx: i32,
    dy: i32,
    max_steps: i32,
    scale_q8: i32, // 256 for cardinal, 362 for sqrt(2)
) -> (i32, i32) {
    let c = i32::from(snap[y * width + x]);
    let mut sum = c;
    let mut max_v = c;
    for dir in [-1i32, 1i32] {
        let mut prev = c;
        let mut descending = false;
        let mut nx = x as i32;
        let mut ny = y as i32;
        let sx = dir * dx;
        let sy = dir * dy;
        for _ in 0..max_steps {
            nx += sx;
            ny += sy;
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
                break;
            }
            sum += v;
            if v > max_v {
                max_v = v;
            }
            prev = v;
        }
    }
    // w_q6 = round((sum / 255.0) * (scale_q8 / 256.0) * 64)
    //      ≈ (sum * scale_q8 + 510) / 1020
    let w_q6 = (sum * scale_q8 + 510) / 1020;
    (w_q6, max_v)
}

fn polish_auto_need_fast_lut(
    buf: &mut [u8],
    snap: &mut Vec<u8>,
    width: usize,
    rows: usize,
    params: &PgocParams,
    auth: u8,
    lut: &[i32; 1024],
) {
    let beta_s = (params.coverage_beta * params.strength).clamp(0.0, 1.0);
    let eff_q8 = (beta_s * f64::from(auth) * (256.0 / 255.0)).round() as i32;
    if eff_q8 <= 0 { return; }
    snap.clear();
    snap.extend_from_slice(&buf[..width * rows]);
    for y in 0..rows {
        let row_off = y * width;
        for x in 0..width {
            let c = i32::from(snap[row_off + x]);
            if c == 0 || c == 255 { continue; }
            let l = if x > 0 { i32::from(snap[row_off + x - 1]) } else { 0 };
            let r = if x + 1 < width { i32::from(snap[row_off + x + 1]) } else { 0 };
            let t = if y > 0 { i32::from(snap[(y - 1) * width + x]) } else { 0 };
            let b = if y + 1 < rows { i32::from(snap[(y + 1) * width + x]) } else { 0 };
            let m4 = l.max(r).max(t).max(b);
            if m4 <= 140 { continue; }
            let gc = if m4 >= 230 { 256 } else { ((m4 - 140) * 256) / 90 };
            let v = (l.min(r) - c).max(t.min(b) - c);
            let gv = if v > 0 {
                let g = 256 - ((v * 230_272) >> 16);
                if g <= 0 { continue; }
                g
            } else {
                256
            };
            let interior_req = (m4 * 3) / 4;
            let mut w_q6 = i32::MAX;
            for (ddx, ddy, steps, scale_q8) in [(1, 0, 4, 256), (0, 1, 4, 256), (1, 1, 3, 362), (1, -1, 3, 362)] {
                let (wd, md) = measure_cs_fast_q6(snap, width, rows, x, y, ddx, ddy, steps, scale_q8);
                if md >= interior_req && wd < w_q6 {
                    w_q6 = wd;
                }
            }
            let idx = if w_q6 == i32::MAX { 128 } else { w_q6.clamp(0, 1023) as usize };
            let g_need = lut[idx];
            if g_need <= 0 { continue; }
            let conc = (c * (255 - c) + 127) / 255;
            let guard_q8 = (((gv * gc) >> 8) * g_need) >> 8;
            let boost = (eff_q8 * guard_q8 * conc + 32_768) >> 16;
            buf[row_off + x] = (c + boost).min(255) as u8;
        }
    }
}

// ============================================================================
// Exact copy of pgoc.rs Stage 2 4-direction estimator for Module 3 inspection
// ============================================================================

fn measure_cross_section_exact(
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
            if nx < 0 || ny < 0 || nx >= width as i32 || ny >= rows as i32 { break; }
            let v = i32::from(snap[ny as usize * width + nx as usize]);
            if v == 0 { break; }
            if v < prev {
                descending = true;
            } else if descending && prev < 180 && v > prev + 8 {
                break;
            }
            sum += v;
            if v > max_v { max_v = v; }
            prev = v;
        }
    }
    ((sum as f64 / 255.0) * step_scale, max_v)
}

fn estimate_w_local_at_pixel(snap: &[u8], w: usize, h: usize, x: usize, y: usize) -> Option<(f64, i32, i32)> {
    let c = i32::from(snap[y * w + x]);
    if c == 0 || c == 255 { return None; }
    let l = if x > 0 { i32::from(snap[y * w + x - 1]) } else { 0 };
    let r = if x + 1 < w { i32::from(snap[y * w + x + 1]) } else { 0 };
    let t = if y > 0 { i32::from(snap[(y - 1) * w + x]) } else { 0 };
    let b = if y + 1 < h { i32::from(snap[(y + 1) * w + x]) } else { 0 };
    let m4 = l.max(r).max(t).max(b);
    if m4 <= 140 { return None; }
    let interior_req = (m4 * 3) / 4;
    let mut w_local = f64::INFINITY;
    for (ddx, ddy, steps, scale) in [
        (1, 0, 4, 1.0),
        (0, 1, 4, 1.0),
        (1, 1, 3, core::f64::consts::SQRT_2),
        (1, -1, 3, core::f64::consts::SQRT_2),
    ] {
        let (wd, md) = measure_cross_section_exact(snap, w, h, x, y, ddx, ddy, steps, scale);
        if md >= interior_req && wd < w_local {
            w_local = wd;
        }
    }
    let fell_back = if w_local.is_finite() { 0 } else { 1 };
    if !w_local.is_finite() { w_local = 2.0; }
    Some((w_local, m4, fell_back))
}

fn make_rotated_bar_segs(cx: f64, cy: f64, width_px: f64, length_px: f64, theta_deg: f64) -> Vec<Seg> {
    let rad = theta_deg.to_radians();
    let tx = rad.cos();
    let ty = rad.sin();
    let nx = -ty;
    let ny = tx;
    let hl = 0.5 * length_px;
    let hw = 0.5 * width_px;
    let p0 = (cx - hl * tx - hw * nx, cy - hl * ty - hw * ny);
    let p1 = (cx + hl * tx - hw * nx, cy + hl * ty - hw * ny);
    let p2 = (cx + hl * tx + hw * nx, cy + hl * ty + hw * ny);
    let p3 = (cx - hl * tx + hw * nx, cy - hl * ty + hw * ny);
    vec![
        Seg { x0: p0.0, y0: p0.1, x1: p1.0, y1: p1.1 },
        Seg { x0: p1.0, y0: p1.1, x1: p2.0, y1: p2.1 },
        Seg { x0: p2.0, y0: p2.1, x1: p3.0, y1: p3.1 },
        Seg { x0: p3.0, y0: p3.1, x1: p0.0, y1: p0.1 },
    ]
}

// ============================================================================
// Compositor-Aware Dark-Mode Draw-Time Conditioning Helper (Zero Cache Variants)
// ============================================================================

/// Draw-time scalar coverage conditioning executed in the compositor fragment shader
/// over a single polarity-agnostic cached `AutoNeed` alpha mask.
///
/// - `fg_srgb`, `bg_srgb`: known surface luminance in `[0, 1]`.
/// - `dst_alpha`: opacity of destination surface (`1.0` = opaque backdrop, `< 1.0` = offscreen
///   transparent layer where final background is unknown).
/// - Strictly gated by `dst_alpha`: when `dst_alpha < 1.0`, smoothly vanishes to zero so
///   Porter-Duff `SrcOver` associativity is preserved with zero dark/bright fringe!
#[inline]
fn draw_time_wob_condition(alpha: f64, fg_srgb: f64, bg_srgb: f64, dst_alpha: f64, k_wob: f64) -> f64 {
    if alpha <= 0.0 || alpha >= 1.0 || k_wob <= 0.0 {
        return alpha;
    }
    // Opaque-destination safety gate: strictly 0 on transparent intermediate FBOs
    let opaque_gate = ((dst_alpha - 0.90) / 0.10).clamp(0.0, 1.0);
    if opaque_gate <= 0.0 {
        return alpha;
    }
    // Polarity shortfall: only positive for light-on-dark (WoB); strictly 0 for dark-on-light (BoW)!
    let y_fg = srgb_to_lin(fg_srgb);
    let y_bg = srgb_to_lin(bg_srgb);
    let l_fg = lin_to_lstar(y_fg);
    let l_bg = lin_to_lstar(y_bg);
    let span = (l_fg - l_bg).abs();
    if span < 1e-4 {
        return alpha;
    }
    let y_srgb_mid = srgb_to_lin(0.5 * (fg_srgb + bg_srgb));
    let y_lin_mid = 0.5 * (y_fg + y_bg);
    let k_srgb = (lin_to_lstar(y_srgb_mid) - l_bg).abs() / span;
    let k_lin = (lin_to_lstar(y_lin_mid) - l_bg).abs() / span;
    let wob_shortfall = (k_lin - k_srgb).max(0.0); // 0 on BoW, ~0.22 on pure WoB
    let wob_frac = (wob_shortfall / 0.22).clamp(0.0, 1.0);
    let boost = k_wob * opaque_gate * wob_frac * alpha * (1.0 - alpha);
    (alpha + boost).clamp(0.0, 1.0)
}

// ============================================================================
// MAIN AUDIT DRIVER
// ============================================================================

fn main() {
    let out_dir = PathBuf::from("/tmp/clearstem-release-prep/experiments/pgoc/need_aware_study/prod_audit");
    fs::create_dir_all(&out_dir).expect("create out_dir");

    let fonts_base = "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts";
    let f_inter = LoadedFont::load("Inter_400", &format!("{fonts_base}/InterVariable.ttf"), 0, Some(400.0));
    let f_inter_thin = LoadedFont::load("Inter_200", &format!("{fonts_base}/InterVariable.ttf"), 0, Some(200.0));
    let f_serif = LoadedFont::load("SourceSerif4_Reg", &format!("{fonts_base}/SourceSerif4-Regular.otf"), 0, None);
    let f_serif_it = LoadedFont::load("SourceSerif4_It", "/usr/share/fonts/adobe-source-serif/SourceSerif4-It.otf", 0, None);
    let f_mono = LoadedFont::load("NotoSansMono", &format!("{fonts_base}/NotoSansMono-Regular.ttf"), 0, None);
    let f_arabic = LoadedFont::load("NotoSansArabic", &format!("{fonts_base}/NotoSansArabic-Regular.ttf"), 0, None);
    let f_devanagari = LoadedFont::load("NotoSansDevanagari", "/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf", 0, None);
    let f_cjk_sans = LoadedFont::load("NotoSansCJK_Reg", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0, None);
    let f_cjk_serif = LoadedFont::load("NotoSerifCJK_Reg", "/usr/share/fonts/noto-cjk/NotoSerifCJK-Regular.ttc", 0, None);

    println!("==========================================================================");
    println!("  CLEARSTEM AutoNeed PRODUCTION-READINESS ENGINEERING AUDIT");
    println!("==========================================================================\n");

    // ------------------------------------------------------------------------
    // MODULE 1: Complete Geometry & Coverage Cost Benchmark
    // ------------------------------------------------------------------------
    println!(">>> MODULE 1: Complete Stage 1 + Stage 2 Runtime Cost Benchmark");
    let mut csv_cost = BufWriter::new(File::create(out_dir.join("module1_cost_benchmark.csv")).unwrap());
    writeln!(
        csv_cost,
        "workload,ppem,glyph_count,avg_pts,avg_bmp_px,mode,stage1_mean_us,stage1_p50_us,stage1_p95_us,stage1_p99_us,stage1_max_us,stage2_mean_us,stage2_ns_per_px,total_mean_us,page500_ms"
    ).unwrap();

    struct BenchWorkload<'a> {
        label: &'static str,
        font: &'a LoadedFont,
        gids: Vec<(char, GlyphId)>,
        ppems: &'static [f32],
        iters: usize,
    }

    let g_inter = collect_gids_from_chars(&f_inter.font_ref(), LATIN_CHARS);
    let g_serif = collect_gids_from_chars(&f_serif.font_ref(), LATIN_CHARS);
    let g_mono = collect_gids_from_chars(&f_mono.font_ref(), LATIN_CHARS);
    let g_arabic = collect_gids_shaped(&f_arabic.bytes, 0, ARABIC_TEXT, true);
    let g_devanagari = collect_gids_shaped(&f_devanagari.bytes, 0, DEVANAGARI_TEXT, false);
    let g_cjk_sans = collect_gids_from_chars(&f_cjk_sans.font_ref(), CJK_200_CHARS);
    let g_cjk_serif = collect_gids_from_chars(&f_cjk_serif.font_ref(), CJK_200_CHARS);
    let g_cjk_top15_sans = collect_gids_from_chars(&f_cjk_sans.font_ref(), DENSE_CJK_TOP15);
    let g_cjk_top15_serif = collect_gids_from_chars(&f_cjk_serif.font_ref(), DENSE_CJK_TOP15);

    let workloads = [
        BenchWorkload { label: "Latin_Inter400", font: &f_inter, gids: g_inter.clone(), ppems: &[14.0, 24.0, 36.0], iters: 8 },
        BenchWorkload { label: "Serif_SourceSerif4", font: &f_serif, gids: g_serif.clone(), ppems: &[14.0, 24.0, 36.0], iters: 8 },
        BenchWorkload { label: "Mono_NotoSansMono", font: &f_mono, gids: g_mono.clone(), ppems: &[14.0, 24.0, 36.0], iters: 8 },
        BenchWorkload { label: "Arabic_RTL", font: &f_arabic, gids: g_arabic.clone(), ppems: &[16.0, 28.0], iters: 8 },
        BenchWorkload { label: "Devanagari_Indic", font: &f_devanagari, gids: g_devanagari.clone(), ppems: &[16.0, 28.0], iters: 8 },
        BenchWorkload { label: "CJK_Sans_200", font: &f_cjk_sans, gids: g_cjk_sans.clone(), ppems: &[14.0, 24.0, 36.0], iters: 4 },
        BenchWorkload { label: "CJK_Serif_200", font: &f_cjk_serif, gids: g_cjk_serif.clone(), ppems: &[14.0, 24.0, 36.0], iters: 3 },
        BenchWorkload { label: "CJK_Sans_Dense15", font: &f_cjk_sans, gids: g_cjk_top15_sans.clone(), ppems: &[24.0], iters: 6 },
        BenchWorkload { label: "CJK_Serif_Dense15", font: &f_cjk_serif, gids: g_cjk_top15_serif.clone(), ppems: &[24.0], iters: 6 },
    ];

    let mut scratch = PgocScratch::new();
    println!(
        "{:<20} {:>4} {:>5} {:>6} | {:>10} {:>10} {:>10} | {:>9} {:>9} | {:>7}",
        "Workload", "ppem", "nG", "avgPt", "Auto S1(us)", "Need S1(us)", "S1 Ratio", "Auto S2", "Need S2", "TotRat"
    );
    println!("{}", "-".repeat(106));

    for wl in &workloads {
        let fref = wl.font.font_ref();
        let coords = wl.font.coords();
        let outlines = fref.outline_glyphs();

        for &ppem in wl.ppems {
            // Pre-rasterize bitmaps ONCE per glyph for Stage 2 polish benchmark (so Stage 2 timing is pure polish!)
            let mut base_bmps: Vec<(GlyphBmp, u8, u8)> = Vec::with_capacity(wl.gids.len());
            let mut sum_pts = 0usize;
            let mut sum_px = 0usize;
            for &(_, gid) in &wl.gids {
                if let Some(fo) = extract_flat_outline(&fref, gid, ppem, &coords) {
                    sum_pts += fo.pts.len();
                }
                let (bmp_auto, auth_auto) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::Auto, 0.0, 0.0, &mut scratch);
                let (_, auth_need) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::AutoNeed, 0.0, 0.0, &mut scratch);
                sum_px += bmp_auto.w * bmp_auto.h;
                base_bmps.push((bmp_auto, auth_auto, auth_need));
            }
            let avg_pts = sum_pts as f64 / wl.gids.len().max(1) as f64;
            let avg_px = sum_px as f64 / wl.gids.len().max(1) as f64;

            let mut mode_summary = [(0.0f64, 0.0f64, 0.0f64); 3]; // (s1_mean, s2_mean, total_mean)
            for (mi, (mname, mode)) in [("Stock", PgocMode::Off), ("FrozenAuto", PgocMode::Auto), ("AutoNeed", PgocMode::AutoNeed)].iter().enumerate() {
                let params = match mode {
                    PgocMode::Off => PgocParams::default(),
                    PgocMode::Auto => PgocParams::auto().with_ppem(f64::from(ppem)),
                    PgocMode::AutoNeed => PgocParams::auto_need().with_ppem(f64::from(ppem)),
                    _ => unreachable!(),
                };
                // Warmup
                for &(_, gid) in wl.gids.iter().take(16) {
                    if let Some(og) = outlines.get(gid) {
                        if *mode == PgocMode::Off {
                            let mut np = NullPen { count: 0 };
                            let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&coords)), &mut np);
                        } else {
                            let mut pp = PgocPen::new(NullPen { count: 0 }, params, &mut scratch);
                            let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&coords)), &mut pp);
                            let _ = pp.finish();
                        }
                    }
                }

                // Measure Stage 1 per-glyph latency (averaged over wl.iters)
                let mut s1_per_glyph_us = Vec::with_capacity(wl.gids.len());
                let mut black_box_acc = 0usize;
                for &(_, gid) in &wl.gids {
                    let Some(og) = outlines.get(gid) else { continue; };
                    let t0 = Instant::now();
                    for _ in 0..wl.iters {
                        if *mode == PgocMode::Off {
                            let mut np = NullPen { count: 0 };
                            let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&coords)), &mut np);
                            black_box_acc = black_box_acc.wrapping_add(np.count);
                        } else {
                            let mut pp = PgocPen::new(NullPen { count: 0 }, params, &mut scratch);
                            let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&coords)), &mut pp);
                            if let Ok((np, _)) = pp.finish() {
                                black_box_acc = black_box_acc.wrapping_add(np.count);
                            }
                        }
                    }
                    let us = t0.elapsed().as_secs_f64() * 1e6 / wl.iters as f64;
                    s1_per_glyph_us.push(us);
                }
                std::hint::black_box(black_box_acc);
                s1_per_glyph_us.sort_by(f64::total_cmp);
                let s1_mean = s1_per_glyph_us.iter().sum::<f64>() / s1_per_glyph_us.len().max(1) as f64;
                let s1_p50 = percentile_sorted(&s1_per_glyph_us, 0.50);
                let s1_p95 = percentile_sorted(&s1_per_glyph_us, 0.95);
                let s1_p99 = percentile_sorted(&s1_per_glyph_us, 0.99);
                let s1_max = *s1_per_glyph_us.last().unwrap_or(&0.0);

                // Measure Stage 2 per-glyph polish latency
                let s2_iters = wl.iters * 4;
                let mut s2_total_ns = 0.0f64;
                let mut s2_px_total = 0usize;
                let mut work_buf = Vec::with_capacity(4096);
                let mut bb_u8 = 0u64;
                if *mode != PgocMode::Off {
                    for (bmp, auth_a, auth_n) in &base_bmps {
                        let auth = if *mode == PgocMode::Auto { *auth_a } else { *auth_n };
                        if bmp.w == 0 || bmp.h == 0 || auth == 0 { continue; }
                        work_buf.resize(bmp.cov.len(), 0);
                        // Measure memcpy baseline vs memcpy+polish
                        let t_copy0 = Instant::now();
                        for _ in 0..s2_iters {
                            work_buf.copy_from_slice(&bmp.cov);
                            bb_u8 = bb_u8.wrapping_add(work_buf[0] as u64);
                        }
                        let copy_ns = t_copy0.elapsed().as_nanos() as f64;

                        let t_pol0 = Instant::now();
                        for _ in 0..s2_iters {
                            work_buf.copy_from_slice(&bmp.cov);
                            polish_grayscale_bitmap(&mut work_buf, bmp.w, bmp.h, bmp.w, &params, auth, &mut scratch);
                            bb_u8 = bb_u8.wrapping_add(work_buf[bmp.cov.len() / 2] as u64);
                        }
                        let pol_ns = (t_pol0.elapsed().as_nanos() as f64 - copy_ns).max(0.0);
                        s2_total_ns += pol_ns / s2_iters as f64;
                        s2_px_total += bmp.w * bmp.h;
                    }
                }
                std::hint::black_box(bb_u8);
                let s2_mean_us = (s2_total_ns / 1000.0) / base_bmps.len().max(1) as f64;
                let s2_ns_per_px = if s2_px_total > 0 { s2_total_ns / s2_px_total as f64 } else { 0.0 };
                let total_mean_us = s1_mean + s2_mean_us;
                let page500_ms = total_mean_us * 500.0 / 1000.0;

                mode_summary[mi] = (s1_mean, s2_mean_us, total_mean_us);
                writeln!(
                    csv_cost,
                    "{},{:.0},{},{:.1},{:.1},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.2},{:.3},{:.3}",
                    wl.label, ppem, wl.gids.len(), avg_pts, avg_px, mname,
                    s1_mean, s1_p50, s1_p95, s1_p99, s1_max, s2_mean_us, s2_ns_per_px, total_mean_us, page500_ms
                ).unwrap();
            }

            let auto_s1 = mode_summary[1].0;
            let need_s1 = mode_summary[2].0;
            let auto_s2 = mode_summary[1].1;
            let need_s2 = mode_summary[2].1;
            let s1_ratio = need_s1 / auto_s1.max(1e-6);
            let tot_ratio = mode_summary[2].2 / mode_summary[1].2.max(1e-6);
            println!(
                "{:<20} {:>4.0} {:>5} {:>6.1} | {:>10.2} {:>10.2} {:>9.2}x | {:>8.2}u {:>8.2}u | {:>6.2}x",
                wl.label, ppem, wl.gids.len(), avg_pts, auto_s1, need_s1, s1_ratio, auto_s2, need_s2, tot_ratio
            );
        }
    }
    csv_cost.flush().unwrap();

    // ------------------------------------------------------------------------
    // MODULE 2: Ray-Cast Acceleration & Stage 2 Fast-Path Prototype Benchmark
    // ------------------------------------------------------------------------
    println!("\n>>> MODULE 2: Stage 1 Ray-Cast Acceleration & Exactness Verification");
    let mut csv_accel = BufWriter::new(File::create(out_dir.join("module2_acceleration.csv")).unwrap());
    writeln!(
        csv_accel,
        "workload,ppem,glyphs,avg_verts,avg_segs,cur_sub_us,exact_brute_us,soa_us,grid8_3ray_us,grid12_3ray_us,grid12_1ray_us,speedup_grid12_vs_exact,speedup_grid12_vs_cur,grid12_max_err,ray1_w_mae_px,ray1_w_p99_err_px,ray1_c_mae_px,ray1_delta_gt5m_pct,s2_cur_us,s2_lut_us,s2_speedup,s2_max_lsb_diff"
    ).unwrap();

    let accel_sets: [(&str, &LoadedFont, &[(char, GlyphId)], f32); 5] = [
        ("Latin_Inter400", &f_inter, &g_inter, 24.0),
        ("Serif_SourceSerif4", &f_serif, &g_serif, 24.0),
        ("CJK_Sans_200", &f_cjk_sans, &g_cjk_sans, 24.0),
        ("CJK_Serif_200", &f_cjk_serif, &g_cjk_serif, 24.0),
        ("CJK_Serif_Dense15", &f_cjk_serif, &g_cjk_top15_serif, 24.0),
    ];

    println!(
        "{:<18} {:>6} {:>6} | {:>8} {:>8} {:>8} {:>8} {:>8} | {:>7} {:>8} | {:>6} {:>5}",
        "Workload (24px)", "avgV", "avgS", "CurSub", "ExactBF", "SoA", "Grid12", "G12-1R", "SpdEx", "MaxErr", "S2Spd", "S2Δ"
    );
    println!("{}", "-".repeat(115));

    let lut = build_need_lut(clearstem::pgoc::PGOC_AUTONEED_WN_PX);
    let params_need24 = PgocParams::auto_need().with_ppem(24.0);

    for &(label, lf, gids, ppem) in &accel_sets {
        let fref = lf.font_ref();
        let coords = lf.coords();
        let outlines: Vec<FlatOutline> = gids
            .iter()
            .filter_map(|&(_, gid)| extract_flat_outline(&fref, gid, ppem, &coords))
            .collect();
        let rays_per_glyph: Vec<Vec<VertexRayInfo>> = outlines.iter().map(extract_on_curve_rays).collect();
        let avg_v = rays_per_glyph.iter().map(|v| v.len()).sum::<usize>() as f64 / outlines.len().max(1) as f64;
        let avg_s = outlines.iter().map(|o| o.pts.len()).sum::<usize>() as f64 / outlines.len().max(1) as f64;

        let reps = if outlines.len() <= 20 { 6 } else { 2 };

        // 1. Current subsampled brute-force
        let t0 = Instant::now();
        let mut acc = 0.0f64;
        for _ in 0..reps {
            for (fo, vr) in outlines.iter().zip(&rays_per_glyph) {
                for r in vr {
                    acc += cast_brute_current(fo, r.ox, r.oy, -r.ux, -r.uy, true, true).unwrap_or(fo.w_hyd);
                    acc += cast_brute_current(fo, r.ox, r.oy, r.ux, r.uy, false, true).unwrap_or(10.0);
                }
            }
        }
        let cur_sub_us = t0.elapsed().as_secs_f64() * 1e6 / (reps * outlines.len().max(1)) as f64;

        // 2. Exact stride=1 brute-force (and record exact reference values)
        let mut ref_w = Vec::new();
        let mut ref_c = Vec::new();
        let t1 = Instant::now();
        for rep in 0..reps {
            for (fo, vr) in outlines.iter().zip(&rays_per_glyph) {
                for r in vr {
                    let w = cast_brute_current(fo, r.ox, r.oy, -r.ux, -r.uy, true, false).unwrap_or(fo.w_hyd);
                    let c = cast_brute_current(fo, r.ox, r.oy, r.ux, r.uy, false, false).unwrap_or(10.0);
                    if rep == 0 { ref_w.push(w); ref_c.push(c); }
                    acc += w + c;
                }
            }
        }
        let exact_bf_us = t1.elapsed().as_secs_f64() * 1e6 / (reps * outlines.len().max(1)) as f64;

        // 3. Precomputed SoA (stride=1 exact, includes build time!)
        let t2 = Instant::now();
        for _ in 0..reps {
            for (fo, vr) in outlines.iter().zip(&rays_per_glyph) {
                let segs = build_precomp_segs(fo);
                for r in vr {
                    acc += cast_precomp_soa(&segs, r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t).unwrap_or(fo.w_hyd);
                    acc += cast_precomp_soa(&segs, r.ox, r.oy, r.ux, r.uy, false, fo.max_t).unwrap_or(10.0);
                }
            }
        }
        let soa_us = t2.elapsed().as_secs_f64() * 1e6 / (reps * outlines.len().max(1)) as f64;

        // 4. Uniform Grid 8x8 DDA (3-ray, exact, includes grid build time!)
        let t3 = Instant::now();
        for _ in 0..reps {
            for (fo, vr) in outlines.iter().zip(&rays_per_glyph) {
                let grid = UniformGrid::build(fo, 8);
                for r in vr {
                    acc += grid.cast_fan(r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t, true).unwrap_or(fo.w_hyd);
                    acc += grid.cast_fan(r.ox, r.oy, r.ux, r.uy, false, fo.max_t, true).unwrap_or(10.0);
                }
            }
        }
        let grid8_us = t3.elapsed().as_secs_f64() * 1e6 / (reps * outlines.len().max(1)) as f64;

        // 5. Uniform Grid 12x12 DDA (3-ray, exact, includes grid build time! Verify exact match!)
        let mut grid12_max_err = 0.0f64;
        let t4 = Instant::now();
        for rep in 0..reps {
            let mut idx = 0usize;
            for (fo, vr) in outlines.iter().zip(&rays_per_glyph) {
                let grid = UniformGrid::build(fo, 12);
                for r in vr {
                    let w = grid.cast_fan(r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t, true).unwrap_or(fo.w_hyd);
                    let c = grid.cast_fan(r.ox, r.oy, r.ux, r.uy, false, fo.max_t, true).unwrap_or(10.0);
                    if rep == 0 {
                        grid12_max_err = grid12_max_err.max((w - ref_w[idx]).abs()).max((c - ref_c[idx]).abs());
                        idx += 1;
                    }
                    acc += w + c;
                }
            }
        }
        let grid12_us = t4.elapsed().as_secs_f64() * 1e6 / (reps * outlines.len().max(1)) as f64;

        // 6. Uniform Grid 12x12 DDA (1-ray only — measure speedup AND fidelity loss!)
        let mut w_errs = Vec::with_capacity(ref_w.len());
        let mut c_errs = Vec::with_capacity(ref_c.len());
        let mut delta_gt5m = 0usize;
        let t5 = Instant::now();
        for rep in 0..reps {
            let mut idx = 0usize;
            for (fo, vr) in outlines.iter().zip(&rays_per_glyph) {
                let grid = UniformGrid::build(fo, 12);
                for r in vr {
                    let w = grid.cast_fan(r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t, false).unwrap_or(fo.w_hyd);
                    let c = grid.cast_fan(r.ox, r.oy, r.ux, r.uy, false, fo.max_t, false).unwrap_or(10.0);
                    if rep == 0 {
                        let rw = ref_w[idx];
                        let rc = ref_c[idx];
                        w_errs.push((w - rw).abs());
                        c_errs.push((c - rc).abs());
                        let d_ref = (0.095 * auto_need_local_necessity(rw, 1.60)).min(0.13 * rc);
                        let d_1r = (0.095 * auto_need_local_necessity(w, 1.60)).min(0.13 * c);
                        if (d_ref - d_1r).abs() > 0.005 { delta_gt5m += 1; }
                        idx += 1;
                    }
                    acc += w + c;
                }
            }
        }
        let grid12_1r_us = t5.elapsed().as_secs_f64() * 1e6 / (reps * outlines.len().max(1)) as f64;
        std::hint::black_box(acc);

        w_errs.sort_by(f64::total_cmp);
        let ray1_w_mae = w_errs.iter().sum::<f64>() / w_errs.len().max(1) as f64;
        let ray1_w_p99 = percentile_sorted(&w_errs, 0.99);
        let ray1_c_mae = c_errs.iter().sum::<f64>() / c_errs.len().max(1) as f64;
        let ray1_delta_gt5m_pct = 100.0 * delta_gt5m as f64 / w_errs.len().max(1) as f64;

        // 7. Stage 2 fast LUT benchmark vs current Stage 2
        let mut s2_cur_ns = 0.0f64;
        let mut s2_lut_ns = 0.0f64;
        let mut s2_max_diff = 0i32;
        let mut snap_tmp = Vec::with_capacity(4096);
        let mut s2_count = 0usize;
        for &(_, gid) in gids.iter().take(60) {
            let (bmp, auth) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::Off, 0.0, 0.0, &mut scratch);
            let _ = auth;
            if bmp.w == 0 || bmp.h == 0 { continue; }
            let auth_use = 240u8;
            let mut b_cur = bmp.cov.clone();
            let mut b_lut = bmp.cov.clone();
            polish_grayscale_bitmap(&mut b_cur, bmp.w, bmp.h, bmp.w, &params_need24, auth_use, &mut scratch);
            polish_auto_need_fast_lut(&mut b_lut, &mut snap_tmp, bmp.w, bmp.h, &params_need24, auth_use, &lut);
            for (a, b) in b_cur.iter().zip(&b_lut) {
                s2_max_diff = s2_max_diff.max((i32::from(*a) - i32::from(*b)).abs());
            }
            let s2_reps = 12;
            let tc0 = Instant::now();
            for _ in 0..s2_reps {
                b_cur.copy_from_slice(&bmp.cov);
                polish_grayscale_bitmap(&mut b_cur, bmp.w, bmp.h, bmp.w, &params_need24, auth_use, &mut scratch);
            }
            s2_cur_ns += tc0.elapsed().as_nanos() as f64 / s2_reps as f64;

            let tl0 = Instant::now();
            for _ in 0..s2_reps {
                b_lut.copy_from_slice(&bmp.cov);
                polish_auto_need_fast_lut(&mut b_lut, &mut snap_tmp, bmp.w, bmp.h, &params_need24, auth_use, &lut);
            }
            s2_lut_ns += tl0.elapsed().as_nanos() as f64 / s2_reps as f64;
            s2_count += 1;
        }
        let s2_cur_us = (s2_cur_ns / 1000.0) / s2_count.max(1) as f64;
        let s2_lut_us = (s2_lut_ns / 1000.0) / s2_count.max(1) as f64;
        let s2_spd = s2_cur_us / s2_lut_us.max(1e-6);

        let spd_ex = exact_bf_us / grid12_us.max(1e-6);
        let spd_cur = cur_sub_us / grid12_us.max(1e-6);

        writeln!(
            csv_accel,
            "{},{:.0},{},{:.1},{:.1},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2e},{:.4},{:.4},{:.4},{:.2},{:.2},{:.2},{:.2},{}",
            label, ppem, outlines.len(), avg_v, avg_s,
            cur_sub_us, exact_bf_us, soa_us, grid8_us, grid12_us, grid12_1r_us,
            spd_ex, spd_cur, grid12_max_err, ray1_w_mae, ray1_w_p99, ray1_c_mae, ray1_delta_gt5m_pct,
            s2_cur_us, s2_lut_us, s2_spd, s2_max_diff
        ).unwrap();

        println!(
            "{:<18} {:>6.1} {:>6.1} | {:>7.1}u {:>7.1}u {:>7.1}u {:>7.1}u {:>7.1}u | {:>6.2}x {:>8.1e} | {:>5.2}x {:>4}LSB",
            label, avg_v, avg_s, cur_sub_us, exact_bf_us, soa_us, grid12_us, grid12_1r_us, spd_ex, grid12_max_err, s2_spd, s2_max_diff
        );
    }
    csv_accel.flush().unwrap();

    // ------------------------------------------------------------------------
    // MODULE 3: Empirical Validation of Discrete 4-Direction Phase Invariance
    // ------------------------------------------------------------------------
    println!("\n>>> MODULE 3: Discrete 4-Direction Cross-Section Estimator Phase Invariance");
    let mut csv_phase = BufWriter::new(File::create(out_dir.join("module3_phase_invariance.csv")).unwrap());
    writeln!(
        csv_phase,
        "w_true_px,theta_deg,w_est_mean,w_est_min,w_est_max,w_est_bias_pct,w_phase_cv_pct,need_true,need_est_mean,need_est_min,need_est_max,need_phase_cv_pct,boost_sum_phase_cv_pct,m4_zero_phases,fallback_frac_pct"
    ).unwrap();

    let widths = [0.75, 1.0, 1.25, 1.5, 1.6, 1.8, 2.0, 2.5, 3.0, 4.0];
    let thetas = [0.0, 15.0, 22.5, 30.0, 45.0, 60.0, 90.0];
    let phases = [0.0, 0.25, 0.5, 0.75];
    let params_s2 = PgocParams::auto_need().with_ppem(24.0);

    println!(
        "{:>6} {:>6} | {:>7} {:>7} {:>7} {:>7} | {:>7} {:>7} {:>7} | {:>8} {:>6}",
        "w_true", "theta", "W_mean", "W_bias", "W_CV%", "N_true", "N_mean", "N_rng", "N_CV%", "BoostCV%", "m4Off"
    );
    println!("{}", "-".repeat(102));

    for &w_true in &widths {
        let need_true = auto_need_local_necessity(w_true, 1.60);
        for &theta in &thetas {
            let mut phase_w_means = Vec::new();
            let mut phase_n_means = Vec::new();
            let mut phase_boost_sums = Vec::new();
            let mut m4_zero_phases = 0usize;
            let mut total_tested = 0usize;
            let mut total_fallback = 0usize;

            for &dx in &phases {
                for &dy in &phases {
                    let segs = make_rotated_bar_segs(16.0 + dx, 16.0 + dy, w_true, 18.0, theta);
                    let bmp = rasterize_segs(&segs, 0, 0, 32, 32, 0.0, 0.0);
                    let mut polished = bmp.cov.clone();
                    polish_grayscale_bitmap(&mut polished, bmp.w, bmp.h, bmp.w, &params_s2, 255, &mut scratch);

                    // Sample only central 10x10 region (away from bar endpoints!)
                    let mut w_sum = 0.0f64;
                    let mut n_sum = 0.0f64;
                    let mut w_wt = 0.0f64;
                    let mut boost_sum = 0.0f64;
                    let mut active_px = 0usize;
                    for y in 11..21 {
                        for x in 11..21 {
                            let idx = y * bmp.w + x;
                            let diff = (i32::from(polished[idx]) - i32::from(bmp.cov[idx])).max(0) as f64 / 255.0;
                            boost_sum += diff;
                            if let Some((wl, _m4, fb)) = estimate_w_local_at_pixel(&bmp.cov, bmp.w, bmp.h, x, y) {
                                let c = f64::from(bmp.cov[idx]) / 255.0;
                                let wt = c * (1.0 - c);
                                w_sum += wl * wt;
                                n_sum += auto_need_local_necessity(wl, 1.60) * wt;
                                w_wt += wt;
                                active_px += 1;
                                total_tested += 1;
                                total_fallback += fb as usize;
                            }
                        }
                    }
                    phase_boost_sums.push(boost_sum);
                    if active_px == 0 {
                        m4_zero_phases += 1;
                    } else if w_wt > 1e-6 {
                        phase_w_means.push(w_sum / w_wt);
                        phase_n_means.push(n_sum / w_wt);
                    }
                }
            }

            let stats = |v: &[f64]| -> (f64, f64, f64, f64) {
                if v.is_empty() { return (0.0, 0.0, 0.0, 0.0); }
                let mean = v.iter().sum::<f64>() / v.len() as f64;
                let mn = v.iter().copied().fold(f64::INFINITY, f64::min);
                let mx = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64;
                let cv = if mean.abs() > 1e-9 { 100.0 * var.sqrt() / mean.abs() } else { 0.0 };
                (mean, mn, mx, cv)
            };

            let (wm, wmin, wmax, wcv) = stats(&phase_w_means);
            let (nm, nmin, nmax, ncv) = stats(&phase_n_means);
            let (_bm, _bmin, _bmax, bcv) = stats(&phase_boost_sums);
            let bias_pct = if wm > 0.0 { 100.0 * (wm - w_true) / w_true } else { 0.0 };
            let fb_pct = 100.0 * total_fallback as f64 / total_tested.max(1) as f64;

            writeln!(
                csv_phase,
                "{:.2},{:.1},{:.4},{:.4},{:.4},{:+.2},{:.2},{:.4},{:.4},{:.4},{:.4},{:.2},{:.2},{},{:.2}",
                w_true, theta, wm, wmin, wmax, bias_pct, wcv, need_true, nm, nmin, nmax, ncv, bcv, m4_zero_phases, fb_pct
            ).unwrap();

            if theta == 0.0 || theta == 22.5 || theta == 45.0 {
                println!(
                    "{:>6.2} {:>5.1}d | {:>7.3} {:>+6.1}% {:>6.2}% | {:>7.3} {:>7.3} {:>7.3} {:>6.2}% | {:>7.1}% {:>4}/16",
                    w_true, theta, wm, bias_pct, wcv, need_true, nm, nmax - nmin, ncv, bcv, m4_zero_phases
                );
            }
        }
    }
    csv_phase.flush().unwrap();

    // Also test twin parallel bars separated by tight gap g in {0.8, 1.0, 1.2, 1.5, 2.0} px to test valley-stop leakage!
    println!("\n  [Module 3b] Parallel-Stroke Valley-Stop Contamination (twin 1.2px bars, gap g px):");
    for &gap in &[0.8, 1.0, 1.2, 1.5, 2.0, 3.0] {
        let mut w_vals = Vec::new();
        for &dx in &phases {
            let mut segs = make_rotated_bar_segs(16.0 - 0.5 * (1.2 + gap) + dx, 16.0, 1.2, 18.0, 90.0);
            segs.extend(make_rotated_bar_segs(16.0 + 0.5 * (1.2 + gap) + dx, 16.0, 1.2, 18.0, 90.0));
            let bmp = rasterize_segs(&segs, 0, 0, 32, 32, 0.0, 0.0);
            for x in 10..22 {
                if let Some((wl, _, _)) = estimate_w_local_at_pixel(&bmp.cov, bmp.w, bmp.h, x, 16) {
                    w_vals.push(wl);
                }
            }
        }
        let wm = w_vals.iter().sum::<f64>() / w_vals.len().max(1) as f64;
        let wmax = w_vals.iter().copied().fold(0.0f64, f64::max);
        let contam = 100.0 * w_vals.iter().filter(|&&v| v > 1.8).count() as f64 / w_vals.len().max(1) as f64;
        println!(
            "    gap={:.1}px -> W_mean={:.3}px (true 1.20px), W_max={:.3}px, valley-bleed(>1.8px)={:.1}%",
            gap, wm, wmax, contam
        );
    }

    // ------------------------------------------------------------------------
    // MODULE 4: Geometry Edge-Case Audit (Subsampling, Acute Corners, Smoothing, Clearance)
    // ------------------------------------------------------------------------
    println!("\n>>> MODULE 4: Geometry Edge-Case Audit");
    let mut csv_edge = BufWriter::new(File::create(out_dir.join("module4_geometry_edge_cases.csv")).unwrap());
    writeln!(
        csv_edge,
        "corpus,ppem,glyphs,subsampled_glyphs,subsampled_pct,max_stride,max_pts,sub_w_err_gt20pct_verts,sub_c_miss_gt50pct_verts,acute_verts_lt45,acute_self_hit_verts,acute_self_hit_pct,smooth_clear_viol_verts,smooth_clear_viol_pct,smooth_clear_max_ratio,serif_stem_bleed_max_px"
    ).unwrap();

    let edge_corpora: [(&str, &LoadedFont, &[(char, GlyphId)], f32); 6] = [
        ("Latin_Inter400", &f_inter, &g_inter, 24.0),
        ("Serif_SourceSerif4", &f_serif, &g_serif, 24.0),
        ("Serif_Italic", &f_serif_it, &collect_gids_from_chars(&f_serif_it.font_ref(), LATIN_CHARS), 24.0),
        ("Arabic_RTL", &f_arabic, &g_arabic, 24.0),
        ("CJK_Sans_200", &f_cjk_sans, &g_cjk_sans, 24.0),
        ("CJK_Serif_200", &f_cjk_serif, &g_cjk_serif, 24.0),
    ];

    println!(
        "{:<18} {:>4} | {:>9} {:>5} {:>6} {:>7} {:>7} | {:>8} {:>7} | {:>9} {:>7}",
        "Corpus (24px)", "nG", "SubG(%)", "MaxSt", "MaxPt", "W>20%", "Cmiss%", "Acute<45", "SelfH%", "ClrViol%", "MaxRat"
    );
    println!("{}", "-".repeat(112));

    let p_need = PgocParams::auto_need().with_ppem(24.0);

    for &(label, lf, gids, ppem) in &edge_corpora {
        let fref = lf.font_ref();
        let coords = lf.coords();

        let mut sub_glyphs = 0usize;
        let mut max_stride = 1usize;
        let mut max_pts = 0usize;
        let mut sub_verts_total = 0usize;
        let mut sub_w_err_gt20 = 0usize;
        let mut sub_c_miss_gt50 = 0usize;

        let mut acute_lt45 = 0usize;
        let mut acute_self_hit = 0usize;

        let mut total_clamped_verts = 0usize;
        let mut smooth_clear_viol = 0usize;
        let mut smooth_clear_max_ratio = 1.0f64;
        let mut serif_stem_bleed_max = 0.0f64;

        for &(_, gid) in gids {
            let Some(fo) = extract_flat_outline(&fref, gid, ppem, &coords) else { continue; };
            max_pts = max_pts.max(fo.pts.len());
            let stride = (fo.pts.len() / 240).max(1);
            max_stride = max_stride.max(stride);
            if stride > 1 { sub_glyphs += 1; }

            let grid = UniformGrid::build(&fo, 12);
            let rays = extract_on_curve_rays(&fo);

            // 4a. Subsampling audit (only meaningful on glyphs where stride > 1, but check all)
            if stride > 1 {
                for r in &rays {
                    sub_verts_total += 1;
                    let w_ex = grid.cast_fan(r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t, true).unwrap_or(fo.w_hyd);
                    let w_sub = cast_brute_current(&fo, r.ox, r.oy, -r.ux, -r.uy, true, true).unwrap_or(fo.w_hyd);
                    if (w_sub - w_ex).abs() / w_ex.max(0.1) > 0.20 {
                        sub_w_err_gt20 += 1;
                    }
                    let c_ex = grid.cast_fan(r.ox, r.oy, r.ux, r.uy, false, fo.max_t, true).unwrap_or(fo.max_t);
                    let c_sub = cast_brute_current(&fo, r.ox, r.oy, r.ux, r.uy, false, true).unwrap_or(fo.max_t);
                    if c_ex < 3.0 && c_sub > 1.5 * c_ex {
                        sub_c_miss_gt50 += 1;
                    }
                }
            }

            // 4b. Acute-corner self-hit audit
            for r in &rays {
                if r.corner_angle_deg < 45.0 {
                    acute_lt45 += 1;
                    let w_ex = grid.cast_fan(r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t, true).unwrap_or(fo.w_hyd);
                    // Self-hit signature: convex acute tip hits its own adjacent leg at t < 0.45 px
                    // even though the glyph's hydraulic stroke width is >= 1.2 px!
                    if r.is_convex && w_ex < 0.45 && fo.w_hyd > 1.1 {
                        acute_self_hit += 1;
                    }
                }
            }

            // 4c. Contour-smoothing clearance-cap violation & serif-stem leakage audit
            let sign = fo.main_sign as f32;
            for &(p_start, p_end) in &fo.emb_pt_ranges {
                let n = p_end - p_start;
                if n < 3 { continue; }
                let mut deltas = vec![-1.0f64; n];
                let mut c_caps = vec![f64::INFINITY; n];
                let mut w_locs = vec![fo.w_hyd; n];

                for i in 0..n {
                    if !fo.emb_on_curve[p_start + i] { continue; }
                    let cur = fo.emb_pts[p_start + i];
                    let mut prev = cur;
                    for step in 1..n {
                        let p = fo.emb_pts[p_start + ((i + n - step) % n)];
                        if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 { prev = p; break; }
                    }
                    let mut next = cur;
                    for step in 1..n {
                        let p = fo.emb_pts[p_start + ((i + step) % n)];
                        if (p.0 - cur.0).hypot(p.1 - cur.1) > 1e-5 { next = p; break; }
                    }
                    let (Some((ix, iy)), Some((ox_d, oy_d))) = (
                        normalize_f32(cur.0 - prev.0, cur.1 - prev.1),
                        normalize_f32(next.0 - cur.0, next.1 - cur.1),
                    ) else { continue; };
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
                    let w_loc = grid.cast_fan(f64::from(cur.0), f64::from(cur.1), -ux, -uy, true, fo.max_t, true).unwrap_or(fo.w_hyd);
                    let c_loc = grid.cast_fan(f64::from(cur.0), f64::from(cur.1), ux, uy, false, fo.max_t, true).unwrap_or(10.0);
                    w_locs[i] = w_loc;
                    let need = auto_need_local_necessity(w_loc, p_need.w0_px);
                    let thin_ramp = 1.0 - (-(w_loc * w_loc) / (p_need.w_min_px * p_need.w_min_px)).exp();
                    let raw = p_need.delta_max_px * need * thin_ramp;
                    let cap_thin = p_need.rho_thin * w_loc;
                    let d_unclamped = if cap_thin > 1e-6 { cap_thin * (raw / cap_thin).tanh() } else { 0.0 };
                    let c_cap = p_need.beta_clear * c_loc;
                    c_caps[i] = c_cap;
                    let mut d = d_unclamped.min(c_cap);
                    if d < 0.004 { d = 0.0; }
                    deltas[i] = d;
                }
                // Interpolate off-curve exactly like pgoc.rs
                for i in 0..n {
                    if deltas[i] < 0.0 {
                        let (mut pv, mut pd) = (0.0, 1usize);
                        for step in 1..n {
                            let v = deltas[(i + n - step) % n];
                            if v >= 0.0 { pv = v; pd = step; break; }
                        }
                        let (mut nv, mut nd) = (pv, 1usize);
                        for step in 1..n {
                            let v = deltas[(i + step) % n];
                            if v >= 0.0 { nv = v; nd = step; break; }
                        }
                        let t = pd as f64 / (pd + nd) as f64;
                        deltas[i] = pv * (1.0 - t) + nv * t;
                    }
                }
                let pre_smooth = deltas.clone();
                // 2-pass smoothing
                for _ in 0..2 {
                    let mut tmp = vec![0.0f64; n];
                    for i in 0..n {
                        tmp[i] = 0.25 * deltas[(i + n - 1) % n] + 0.50 * deltas[i] + 0.25 * deltas[(i + 1) % n];
                    }
                    deltas = tmp;
                }
                for i in 0..n {
                    if !fo.emb_on_curve[p_start + i] { continue; }
                    // Did smoothing violate a tight local clearance cap (c_cap < 0.08 px)?
                    if c_caps[i] < 0.08 {
                        total_clamped_verts += 1;
                        if deltas[i] > c_caps[i] + 0.002 {
                            smooth_clear_viol += 1;
                            let ratio = deltas[i] / c_caps[i].max(0.002);
                            if ratio > smooth_clear_max_ratio {
                                smooth_clear_max_ratio = ratio;
                            }
                        }
                    }
                    // Thick stem bleed: vertex has w_loc >= 3.0 px (pre_smooth ~ 0) but got dragged up by neighbor hairline
                    if w_locs[i] >= 3.0 && deltas[i] > pre_smooth[i] {
                        serif_stem_bleed_max = serif_stem_bleed_max.max(deltas[i] - pre_smooth[i]);
                    }
                }
            }
        }

        let sub_pct = 100.0 * sub_glyphs as f64 / gids.len().max(1) as f64;
        let sub_w_pct = 100.0 * sub_w_err_gt20 as f64 / sub_verts_total.max(1) as f64;
        let sub_c_pct = 100.0 * sub_c_miss_gt50 as f64 / sub_verts_total.max(1) as f64;
        let acute_sh_pct = 100.0 * acute_self_hit as f64 / acute_lt45.max(1) as f64;
        let viol_pct = 100.0 * smooth_clear_viol as f64 / total_clamped_verts.max(1) as f64;

        writeln!(
            csv_edge,
            "{},{:.0},{},{},{:.1},{},{},{:.2},{:.2},{},{},{:.2},{},{:.2},{:.2},{:.4}",
            label, ppem, gids.len(), sub_glyphs, sub_pct, max_stride, max_pts,
            sub_w_pct, sub_c_pct, acute_lt45, acute_self_hit, acute_sh_pct,
            smooth_clear_viol, viol_pct, smooth_clear_max_ratio, serif_stem_bleed_max
        ).unwrap();

        println!(
            "{:<18} {:>4} | {:>4}({:>4.0}%) {:>5} {:>6} {:>6.1}% {:>6.1}% | {:>8} {:>6.1}% | {:>8.1}% {:>6.2}x",
            label, gids.len(), sub_glyphs, sub_pct, max_stride, max_pts,
            sub_w_pct, sub_c_pct, acute_lt45, acute_sh_pct, viol_pct, smooth_clear_max_ratio
        );
    }
    csv_edge.flush().unwrap();

    // Detailed acute-corner showcase on classic glyphs V, W, A, M, N, v, w, x, k, Z
    println!("\n  [Module 4b] Acute-Corner Vertex Breakdown (Inter 400 & Source Serif 4 Italic @ 24ppem):");
    for (fname, lf) in [("Inter_400", &f_inter), ("SourceSerif4_It", &f_serif_it)] {
        let fref = lf.font_ref();
        let coords = lf.coords();
        for ch in ['V', 'W', 'A', 'M', 'N', 'v', 'w', 'k'] {
            let Some(gid) = fref.charmap().map(ch) else { continue; };
            let Some(fo) = extract_flat_outline(&fref, gid, 24.0, &coords) else { continue; };
            let grid = UniformGrid::build(&fo, 12);
            let rays = extract_on_curve_rays(&fo);
            let mut worst_ang = 180.0f64;
            let mut worst_w = 0.0f64;
            let mut worst_shift = 0.0f64;
            for r in &rays {
                if r.corner_angle_deg < worst_ang {
                    worst_ang = r.corner_angle_deg;
                    let wl = grid.cast_fan(r.ox, r.oy, -r.ux, -r.uy, true, fo.max_t, true).unwrap_or(fo.w_hyd);
                    let cl = grid.cast_fan(r.ox, r.oy, r.ux, r.uy, false, fo.max_t, true).unwrap_or(10.0);
                    let need = auto_need_local_necessity(wl, 1.60);
                    let d = (0.095 * need).min(0.11 * wl).min(0.13 * cl) * r.miter;
                    worst_w = wl;
                    worst_shift = d;
                }
            }
            if worst_ang < 45.0 {
                println!(
                    "    {:<15} '{}' w_hyd={:.2}px | sharpest={:>5.1}deg -> w_loc={:.2}px, shift*miter={:.3}px",
                    fname, ch, fo.w_hyd, worst_ang, worst_w, worst_shift
                );
            }
        }
    }

    // ------------------------------------------------------------------------
    // MODULE 5: Compositor-Aware Dark Mode, Single-Mask Caching & Transparency
    // ------------------------------------------------------------------------
    println!("\n>>> MODULE 5: Compositor-Aware Dark Mode (1-Mask) & Transparent Composition Audit");
    let mut csv_comp = BufWriter::new(File::create(out_dir.join("module5_compositor_dark_mode.csv")).unwrap());
    writeln!(
        csv_comp,
        "font,ppem,variant,cache_variants,wob_lstar_rmse,bow_lstar_rmse,lin_rmse,wob_ink_ratio,bow_ink_ratio,transp_assoc_max_err"
    ).unwrap();

    // Evaluate across Inter400, SourceSerif4, NotoSansMono, Inter200 at 14px (1x), 24px (2x), 36px (3x)
    let comp_faces: [(&str, &LoadedFont, &str); 4] = [
        ("Inter_400", &f_inter, "Hamburgefonstiv0123456789easg"),
        ("SourceSerif4", &f_serif, "Hamburgefonstiv0123456789easg"),
        ("NotoSansMono", &f_mono, "let_boost=eff_q8*(gv*gc);0123"),
        ("Inter_200", &f_inter_thin, "Hamburgefonstiv0123456789easg"),
    ];

    println!(
        "{:<13} {:>4} | {:<22} {:>5} | {:>8} {:>8} {:>8} | {:>7} {:>7} | {:>8}",
        "Font", "ppem", "Variant", "Cache", "WoB_L*", "BoW_L*", "LinRMSE", "WoBInk", "BoWInk", "TransErr"
    );
    println!("{}", "-".repeat(110));

    let fg_wob = 0.9294f64; // #EDEDED
    let bg_wob = 0.0392f64; // #0A0A0A
    let fg_bow = 0.0667f64; // #111111
    let bg_bow = 1.0000f64; // #FFFFFF

    let l_fg_wob = srgb_to_lin(fg_wob);
    let l_bg_wob = srgb_to_lin(bg_wob);
    let l_fg_bow = srgb_to_lin(fg_bow);
    let l_bg_bow = srgb_to_lin(bg_bow);

    for &(fname, lf, sample) in &comp_faces {
        let fref = lf.font_ref();
        let coords = lf.coords();
        let gids = collect_gids_from_chars(&fref, sample);

        for &ppem in &[14.0f32, 24.0, 36.0] {
            // Collect exact stock (reference = linear-light blend of stock analytic coverage), FrozenAuto, AutoNeed
            let mut bmps_stock = Vec::new();
            let mut bmps_auto = Vec::new();
            let mut bmps_need = Vec::new();
            let mut bmps_need_wob_s2 = Vec::new(); // Hypothetical 2-cache variant (compositor-scaled Stage 2)

            let wob_scale = auto_need_compositing_scale(fg_wob, bg_wob, false);
            let params_wob_s2 = PgocParams::auto_need_scaled(wob_scale).with_ppem(f64::from(ppem));

            for &(_, gid) in &gids {
                let (bs, _) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::Off, 0.25, 0.25, &mut scratch);
                let (ba, _) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::Auto, 0.25, 0.25, &mut scratch);
                let (bn, _) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::AutoNeed, 0.25, 0.25, &mut scratch);

                // 2-variant WoB-scaled Stage 2 (same AutoNeed Stage 1 outline, boosted Stage 2)
                let (mut bn2, auth_n) = rasterize_glyph(&fref, gid, ppem, &coords, PgocMode::Off, 0.25, 0.25, &mut scratch);
                let _ = auth_n;
                // Actually use AutoNeed outline + WoB-scaled polish
                let outlines = fref.outline_glyphs();
                if let Some(og) = outlines.get(gid) {
                    let mut p = FlattenPen::new();
                    let mut pp = PgocPen::new(p, PgocParams::auto_need().with_ppem(f64::from(ppem)), &mut scratch);
                    let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&coords)), &mut pp);
                    let (p_out, res) = pp.finish().unwrap();
                    p = p_out;
                    p.finish_open();
                    let sd: Vec<Seg> = p.segs.iter().map(|s| Seg { x0: s.x0, y0: -s.y0, x1: s.x1, y1: -s.y1 }).collect();
                    bn2 = rasterize_segs(&sd, bs.x0, bs.y0, bs.w, bs.h, 0.25, 0.25);
                    polish_grayscale_bitmap(&mut bn2.cov, bn2.w, bn2.h, bn2.w, &params_wob_s2, res.coverage_auth, &mut scratch);
                }

                // Align all bitmaps onto Stock's bbox
                let align = |src: &GlyphBmp, dst: &GlyphBmp| -> Vec<f64> {
                    let mut out = vec![0.0f64; dst.w * dst.h];
                    for y in 0..src.h {
                        let gy = src.y0 + y as i32 - dst.y0;
                        if gy < 0 || gy >= dst.h as i32 { continue; }
                        for x in 0..src.w {
                            let gx = src.x0 + x as i32 - dst.x0;
                            if gx < 0 || gx >= dst.w as i32 { continue; }
                            out[gy as usize * dst.w + gx as usize] = f64::from(src.cov[y * src.w + x]) / 255.0;
                        }
                    }
                    out
                };
                let vs: Vec<f64> = bs.cov.iter().map(|&v| f64::from(v) / 255.0).collect();
                let va = align(&ba, &bs);
                let vn = align(&bn, &bs);
                let vn2 = align(&bn2, &bs);
                bmps_stock.push(vs);
                bmps_auto.push(va);
                bmps_need.push(vn);
                bmps_need_wob_s2.push(vn2);
            }

            let eval_variant = |vname: &'static str, cache_vars: &'static str, alphas_wob: &[Vec<f64>], alphas_bow: &[Vec<f64>], transp_err: f64| {
                let mut wob_sq = 0.0f64;
                let mut bow_sq = 0.0f64;
                let mut lin_sq = 0.0f64;
                let mut n_px = 0usize;
                let mut ink_ref = 0.0f64;
                let mut ink_wob = 0.0f64;
                let mut ink_bow = 0.0f64;

                for gi in 0..bmps_stock.len() {
                    for pi in 0..bmps_stock[gi].len() {
                        let a_ref = bmps_stock[gi][pi];
                        let a_w = alphas_wob[gi][pi];
                        let a_b = alphas_bow[gi][pi];
                        if a_ref == 0.0 && a_w == 0.0 && a_b == 0.0 { continue; }
                        n_px += 1;
                        ink_ref += a_ref;
                        ink_wob += a_w;
                        ink_bow += a_b;

                        // Physical linear-light reference for WoB and BoW
                        let y_ref_wob = a_ref * l_fg_wob + (1.0 - a_ref) * l_bg_wob;
                        let y_ref_bow = a_ref * l_fg_bow + (1.0 - a_ref) * l_bg_bow;

                        // sRGB blend rendered output
                        let s_out_wob = a_w * fg_wob + (1.0 - a_w) * bg_wob;
                        let s_out_bow = a_b * fg_bow + (1.0 - a_b) * bg_bow;

                        wob_sq += (lin_to_lstar(srgb_to_lin(s_out_wob)) - lin_to_lstar(y_ref_wob)).powi(2);
                        bow_sq += (lin_to_lstar(srgb_to_lin(s_out_bow)) - lin_to_lstar(y_ref_bow)).powi(2);
                        // Linear-light blend error (using neutral/bow mask)
                        lin_sq += (a_b - a_ref).powi(2);
                    }
                }
                let wob_rmse = (wob_sq / n_px.max(1) as f64).sqrt();
                let bow_rmse = (bow_sq / n_px.max(1) as f64).sqrt();
                let lin_rmse = (lin_sq / n_px.max(1) as f64).sqrt();
                let wob_ink = ink_wob / ink_ref.max(1e-6);
                let bow_ink = ink_bow / ink_ref.max(1e-6);
                (vname, cache_vars, wob_rmse, bow_rmse, lin_rmse, wob_ink, bow_ink, transp_err)
            };

            // Build draw-time scalar WoB conditioned variants (ZERO extra cache variants! BoW is identical to AutoNeed!)
            let make_drawtime = |k_wob: f64| -> Vec<Vec<f64>> {
                bmps_need.iter().map(|g| {
                    g.iter().map(|&a| draw_time_wob_condition(a, fg_wob, bg_wob, 1.0, k_wob)).collect()
                }).collect()
            };
            let need_dt25 = make_drawtime(0.25);
            let need_dt40 = make_drawtime(0.40);
            let need_dt55 = make_drawtime(0.55);

            // Compute transparent FBO Porter-Duff associativity max error:
            // Compare (draw into dst_alpha=0 -> composite over bg_bow) vs direct over bg_bow
            // Naive (unguarded k=0.40 assuming WoB bg=0 on transparent layer):
            let mut naive_transp_err = 0.0f64;
            let mut gated_transp_err = 0.0f64;
            for step in 1..255 {
                let a = step as f64 / 255.0;
                // Naive assumes dark bg during offscreen pass, then composited over light backdrop!
                let a_naive = draw_time_wob_condition(a, fg_wob, bg_wob, 1.0, 0.40);
                // Safe dst_alpha=0 gate disables polarity boost on transparent layer!
                let a_gated = draw_time_wob_condition(a, fg_wob, bg_wob, 0.0, 0.40);
                let l_direct = lin_to_lstar(srgb_to_lin(a * fg_bow + (1.0 - a) * bg_bow));
                let l_naive = lin_to_lstar(srgb_to_lin(a_naive * fg_bow + (1.0 - a_naive) * bg_bow));
                let l_gated = lin_to_lstar(srgb_to_lin(a_gated * fg_bow + (1.0 - a_gated) * bg_bow));
                naive_transp_err = naive_transp_err.max((l_naive - l_direct).abs());
                gated_transp_err = gated_transp_err.max((l_gated - l_direct).abs());
            }

            let rows = [
                eval_variant("Stock", "1x", &bmps_stock, &bmps_stock, 0.0),
                eval_variant("FrozenAuto", "1x", &bmps_auto, &bmps_auto, 0.0),
                eval_variant("AutoNeed_Pure", "1x", &bmps_need, &bmps_need, 0.0),
                eval_variant("AutoNeed+DT_WoB_0.25", "1x(0_add)", &need_dt25, &bmps_need, gated_transp_err),
                eval_variant("AutoNeed+DT_WoB_0.40", "1x(0_add)", &need_dt40, &bmps_need, gated_transp_err),
                eval_variant("AutoNeed+DT_WoB_0.55", "1x(0_add)", &need_dt55, &bmps_need, gated_transp_err),
                eval_variant("AutoNeed+NaiveNoGate", "1x(BUG)", &need_dt40, &bmps_need, naive_transp_err),
                eval_variant("AutoNeed+2Cache_S2", "2x(L/D)", &bmps_need_wob_s2, &bmps_need, 0.0),
            ];

            for (vname, cv, wr, br, lr, wi, bi, te) in rows {
                writeln!(
                    csv_comp,
                    "{},{:.0},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}",
                    fname, ppem, vname, cv, wr, br, lr, wi, bi, te
                ).unwrap();
                if ppem == 24.0 || (fname == "Inter_400" && ppem == 14.0) {
                    println!(
                        "{:<13} {:>4.0} | {:<22} {:>5} | {:>8.4} {:>8.4} {:>8.4} | {:>6.3}x {:>6.3}x | {:>8.4}",
                        fname, ppem, vname, cv, wr, br, lr, wi, bi, te
                    );
                }
            }
        }
    }
    csv_comp.flush().unwrap();

    // ------------------------------------------------------------------------
    // Generate Diagnostic Contact Sheets (Dark Mode Compositor & Edge-Case Zoom)
    // ------------------------------------------------------------------------
    println!("\n>>> Generating Diagnostic Contact Sheets...");
    render_dark_mode_sheet(
        &out_dir.join("sheet_dark_mode_compositor_2x24.png"),
        24.0,
        &[
            ("Inter 400", &f_inter, "Hamburgefonstiv — Clearstem dark mode 0123456789."),
            ("Source Serif 4", &f_serif, "Typography exists to honor content — fine serifs."),
            ("Noto Sans Mono", &f_mono, "let boost = (eff_q8 * guard * conc) >> 16; // 001"),
            ("Inter Thin 200", &f_inter_thin, "Ultra-light thin strokes test dark-mode readability."),
            ("Noto Sans CJK", &f_cjk_sans, "永電機響鬱議鷹驚 — 高解像度Retina漢字の可読性検証。"),
        ],
        &mut scratch,
    );
    render_dark_mode_sheet(
        &out_dir.join("sheet_dark_mode_compositor_1x14.png"),
        14.0,
        &[
            ("Inter 400", &f_inter, "Hamburgefonstiv — Clearstem dark mode 0123456789."),
            ("Source Serif 4", &f_serif, "Typography exists to honor content — fine serifs."),
            ("Noto Sans Mono", &f_mono, "let boost = (eff_q8 * guard * conc) >> 16; // 001"),
            ("Inter Thin 200", &f_inter_thin, "Ultra-light thin strokes test dark-mode readability."),
            ("Noto Sans CJK", &f_cjk_sans, "永電機響鬱議鷹驚 — 低解像度漢字の可読性検証。"),
        ],
        &mut scratch,
    );
    render_edge_case_zoom_sheet(
        &out_dir.join("sheet_edge_cases_zoom.png"),
        &f_inter,
        &f_serif,
        &f_serif_it,
        &f_cjk_serif,
        &mut scratch,
    );

    println!("\nAudit complete! Outputs written to: {}", out_dir.display());
}

fn render_line_to_canvas(
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    x_start: f64,
    baseline_y: f64,
    lf: &LoadedFont,
    text: &str,
    ppem: f32,
    mode: PgocMode,
    dt_wob_k: f64,
    fg: [u8; 3],
    bg: [u8; 3],
    scratch: &mut PgocScratch,
) {
    let fref = lf.font_ref();
    let coords = lf.coords();
    let hr_base = HrFont::new(lf.bytes.clone(), lf.index).expect("hr font");
    let hr_font = if let Some(w) = lf.wght {
        hr_base.instance_builder().variations([(harfrust::Tag::new(b"wght"), w)]).build()
    } else {
        hr_base
    };
    let shaper = ShaperFont::new(&hr_font);
    let mut buf = HrBuffer::new();
    buf.push_str(text);
    buf.guess_segment_properties();
    let _ = harfrust::shape(&shaper, &mut buf, ShapeOptions::default());
    let upem = f64::from(fref.metrics(Size::unscaled(), LocationRef::new(&coords)).units_per_em);
    let scale = f64::from(ppem) / upem.max(1.0);

    let fg_l = f64::from(fg[0]) / 255.0;
    let bg_l = f64::from(bg[0]) / 255.0;

    let mut pen_x = x_start;
    for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions()) {
        let gid = GlyphId::new(info.glyph_id);
        let gx = pen_x + f64::from(pos.x_offset) * scale;
        let gy = baseline_y - f64::from(pos.y_offset) * scale;
        let ix = gx.floor() as i32;
        let iy = gy.floor() as i32;
        let fx = gx - f64::from(ix);
        let fy = gy - f64::from(iy);
        let (bmp, _) = rasterize_glyph(&fref, gid, ppem, &coords, mode, fx, fy, scratch);
        for row in 0..bmp.h {
            let py = iy + bmp.y0 + row as i32;
            if py < 0 || py >= ch as i32 { continue; }
            for col in 0..bmp.w {
                let px = ix + bmp.x0 + col as i32;
                if px < 0 || px >= cw as i32 { continue; }
                let mut a = f64::from(bmp.cov[row * bmp.w + col]) / 255.0;
                if a <= 0.0 { continue; }
                if dt_wob_k > 0.0 {
                    a = draw_time_wob_condition(a, fg_l, bg_l, 1.0, dt_wob_k);
                }
                let off = (py as usize * cw + px as usize) * 3;
                for c in 0..3 {
                    let dst = f64::from(canvas[off + c]);
                    let src = f64::from(fg[c]);
                    canvas[off + c] = (src * a + dst * (1.0 - a) + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
        pen_x += f64::from(pos.x_advance) * scale;
    }
}

fn render_dark_mode_sheet(
    path: &Path,
    ppem: f32,
    rows: &[(&str, &LoadedFont, &str)],
    scratch: &mut PgocScratch,
) {
    // 4 columns: Stock | Frozen Auto | AutoNeed (1-mask) | AutoNeed + Draw-Time WoB k=0.40 (1-mask)
    let col_w = (f64::from(ppem) * 31.5).ceil() as usize;
    let row_h = (f64::from(ppem) * 2.1).ceil() as usize;
    let pad = (f64::from(ppem) * 0.7).ceil() as usize;
    let cw = col_w * 4;
    let ch = row_h * rows.len();
    let fg = [237u8, 237, 237];
    let bg = [10u8, 10, 10];
    let div = [40u8, 40, 44];
    let mut img = vec![0u8; cw * ch * 3];
    for p in img.chunks_exact_mut(3) { p.copy_from_slice(&bg); }

    let cols = [
        (PgocMode::Off, 0.0),
        (PgocMode::Auto, 0.0),
        (PgocMode::AutoNeed, 0.0),
        (PgocMode::AutoNeed, 0.40),
    ];

    for (ri, &(_lbl, lf, text)) in rows.iter().enumerate() {
        let base_y = (ri * row_h) as f64 + f64::from(ppem) * 1.45;
        for (ci, &(mode, dtk)) in cols.iter().enumerate() {
            let x0 = (ci * col_w + pad) as f64;
            render_line_to_canvas(&mut img, cw, ch, x0, base_y, lf, text, ppem, mode, dtk, fg, bg, scratch);
        }
        if ri + 1 < rows.len() {
            let y = (ri + 1) * row_h - 1;
            for x in 0..cw {
                img[(y * cw + x) * 3..(y * cw + x) * 3 + 3].copy_from_slice(&div);
            }
        }
    }
    for ci in 1..4 {
        let x = ci * col_w;
        for y in 0..ch {
            img[(y * cw + x) * 3..(y * cw + x) * 3 + 3].copy_from_slice(&div);
        }
    }
    write_rgb_png(path, cw, ch, &img);
}

fn render_edge_case_zoom_sheet(
    path: &Path,
    f_inter: &LoadedFont,
    f_serif: &LoadedFont,
    f_serif_it: &LoadedFont,
    f_cjk_serif: &LoadedFont,
    scratch: &mut PgocScratch,
) {
    // 6 diagnostic glyphs x 3 columns (Stock | Frozen Auto | AutoNeed) zoomed 6x nearest-neighbor
    let specs: [(&LoadedFont, char, f32); 6] = [
        (f_inter, 'V', 24.0),
        (f_serif_it, 'A', 24.0),
        (f_serif, 'H', 24.0),
        (f_serif, 'e', 24.0),
        (f_cjk_serif, '鬱', 24.0),
        (f_cjk_serif, '響', 24.0),
    ];
    let zoom = 6usize;
    let cell = 34 * zoom; // 204x204 per tile
    let cw = cell * 3;
    let ch = cell * specs.len();
    let mut img = vec![255u8; cw * ch * 3];

    for (ri, &(lf, ch_c, ppem)) in specs.iter().enumerate() {
        let fref = lf.font_ref();
        let coords = lf.coords();
        let Some(gid) = fref.charmap().map(ch_c) else { continue; };
        for (ci, &mode) in [PgocMode::Off, PgocMode::Auto, PgocMode::AutoNeed].iter().enumerate() {
            let (bmp, _) = rasterize_glyph(&fref, gid, ppem, &coords, mode, 0.25, 0.25, scratch);
            let ox = ci * cell + ((cell as isize - (bmp.w * zoom) as isize) / 2).max(0) as usize;
            let oy = ri * cell + ((cell as isize - (bmp.h * zoom) as isize) / 2).max(0) as usize;
            for y in 0..bmp.h {
                for x in 0..bmp.w {
                    let a = f64::from(bmp.cov[y * bmp.w + x]) / 255.0;
                    let v = ((1.0 - a) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    for zy in 0..zoom {
                        let py = oy + y * zoom + zy;
                        if py >= (ri + 1) * cell { continue; }
                        for zx in 0..zoom {
                            let px = ox + x * zoom + zx;
                            if px >= (ci + 1) * cell { continue; }
                            let off = (py * cw + px) * 3;
                            img[off] = v;
                            img[off + 1] = v;
                            img[off + 2] = v;
                        }
                    }
                }
            }
        }
        // Horizontal separator
        if ri + 1 < specs.len() {
            let y = (ri + 1) * cell - 1;
            for x in 0..cw {
                let off = (y * cw + x) * 3;
                img[off] = 210; img[off + 1] = 210; img[off + 2] = 215;
            }
        }
    }
    for ci in 1..3 {
        let x = ci * cell;
        for y in 0..ch {
            let off = (y * cw + x) * 3;
            img[off] = 210; img[off + 1] = 210; img[off + 2] = 215;
        }
    }
    write_rgb_png(path, cw, ch, &img);
}
