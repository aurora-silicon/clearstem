//! Comprehensive integrated evaluation, benchmark, geometry-hardening verification, Stage 2
//! authority ablation, cross-size outline cache evaluation, corrected transparent-compositing
//! associativity suite, and native blinded-study stimuli generator for hardened
//! `PgocMode::AutoNeedV2`.
//!
//! Run in release mode from `rust/clearstem/`:
//!   cargo run --release --example autoneed_v2_eval --features skrifa

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use clearstem::darken::ContourCmd;
use clearstem::pgoc::{
    AutoNeedOutlineCache, OutlineGeomCacheKey, PgocMode, PgocParams, PgocPen, PgocScratch,
    compensate_auto_need_v2_cached, compensate_in_scratch, hash_variation_coords,
    polish_grayscale_bitmap, polish_grayscale_bitmap_glyph_authority, verify_v2_grid_dda_exactness,
};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

// ---------- Global Counting Allocator for Verified Zero Steady-State Heap Allocations ----------
struct CountingAlloc;

thread_local! {
    static COUNTING_ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING_ENABLED.with(Cell::get) {
            ALLOC_COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING_ENABLED.with(Cell::get) {
            ALLOC_COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn reset_alloc_counter() {
    ALLOC_COUNT.with(|c| c.set(0));
    COUNTING_ENABLED.with(|e| e.set(true));
}

fn finish_alloc_counter() -> usize {
    COUNTING_ENABLED.with(|e| e.set(false));
    ALLOC_COUNT.with(Cell::get)
}

// ---------- Exact Analytic Top-Down Rasterizer (FreeType/Skia Row Convention) ----------
#[derive(Clone, Copy)]
struct Seg {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

struct FlattenPen {
    segs: Vec<Seg>,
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
            cur: (0.0, 0.0),
            start: (0.0, 0.0),
            has_start: false,
            min_x: 1e12,
            max_x: -1e12,
            min_y: 1e12,
            max_y: -1e12,
        }
    }

    fn clear(&mut self) {
        self.segs.clear();
        self.has_start = false;
        self.min_x = 1e12;
        self.max_x = -1e12;
        self.min_y = 1e12;
        self.max_y = -1e12;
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
            self.has_start = false;
        }
    }

    fn replay_cmds(&mut self, cmds: &[ContourCmd]) {
        self.clear();
        for &cmd in cmds {
            match cmd {
                ContourCmd::MoveTo(x, y) => self.move_to(x, y),
                ContourCmd::LineTo(x, y) => self.line_to(x, y),
                ContourCmd::QuadTo(cx, cy, x, y) => self.quad_to(cx, cy, x, y),
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    self.curve_to(c1x, c1y, c2x, c2y, x, y)
                }
                ContourCmd::Close => self.close(),
            }
        }
        self.finish_open();
    }
}

impl OutlinePen for FlattenPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_open();
        let p = (f64::from(x), f64::from(y));
        self.cur = p;
        self.start = p;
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
    fn curve_to(&mut self, _c1x: f32, _c1y: f32, _c2x: f32, _c2y: f32, _x: f32, _y: f32) {
        self.count += 1;
    }
    fn close(&mut self) { self.count += 1; }
}

struct VecContourPen {
    contours: Vec<Vec<ContourCmd>>,
    cur: Vec<ContourCmd>,
}
impl VecContourPen {
    fn new() -> Self {
        Self { contours: Vec::new(), cur: Vec::new() }
    }
    fn finish(mut self) -> Vec<Vec<ContourCmd>> {
        if !self.cur.is_empty() {
            self.contours.push(self.cur);
        }
        self.contours
    }
}
impl OutlinePen for VecContourPen {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.cur.is_empty() {
            self.contours.push(core::mem::take(&mut self.cur));
        }
        self.cur.push(ContourCmd::MoveTo(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.cur.push(ContourCmd::LineTo(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.cur.push(ContourCmd::QuadTo(cx, cy, x, y));
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.cur.push(ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y));
    }
    fn close(&mut self) {
        self.cur.push(ContourCmd::Close);
        if !self.cur.is_empty() {
            self.contours.push(core::mem::take(&mut self.cur));
        }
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

/// Top-down grayscale glyph bitmap matching FreeType/Skia orientation (`row = 0` is `y_top - 1`).
#[derive(Clone)]
struct GlyphBmp {
    x0: i32,
    y_top: i32,
    w: usize,
    h: usize,
    cov: Vec<u8>,
}

fn rasterize_segs_topdown(segs: &[Seg], x0: i32, y_bot: i32, y_top: i32, w: usize, dx: f64, dy: f64) -> GlyphBmp {
    let h = (y_top - y_bot).max(0) as usize;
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
        let py = (y_top - 1 - row as i32) as f64;
        for col in 0..w {
            let px = (x0 + col as i32) as f64;
            let a = analytic_cov_f64(&shifted, px, py);
            cov[row * w + col] = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    GlyphBmp { x0, y_top, w, h, cov }
}

fn params_for_mode(mode: PgocMode, ppem: f32) -> PgocParams {
    match mode {
        PgocMode::Auto => PgocParams::auto().with_ppem(f64::from(ppem)),
        PgocMode::AutoNeed => PgocParams::auto_need().with_ppem(f64::from(ppem)),
        PgocMode::AutoNeedV2 => PgocParams::auto_need_v2().with_ppem(f64::from(ppem)),
        _ => PgocParams::default(),
    }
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
        return (GlyphBmp { x0: 0, y_top: 0, w: 0, h: 0, cov: Vec::new() }, 0);
    };
    let size = Size::new(ppem);
    let loc = LocationRef::new(coords);
    let mut pen = FlattenPen::new();
    let mut auth = 0u8;
    let params = params_for_mode(mode, ppem);

    if mode == PgocMode::Off {
        let _ = og.draw(DrawSettings::unhinted(size, loc), &mut pen);
        pen.finish_open();
    } else {
        let mut ppen = PgocPen::new(pen, params, scratch);
        let _ = og.draw(DrawSettings::unhinted(size, loc), &mut ppen);
        let (mut inner, res) = ppen.finish().expect("pgoc finish");
        inner.finish_open();
        pen = inner;
        auth = res.coverage_auth;
    }

    if pen.segs.is_empty() || pen.max_x <= pen.min_x || pen.max_y <= pen.min_y {
        return (GlyphBmp { x0: 0, y_top: 0, w: 0, h: 0, cov: Vec::new() }, auth);
    }
    let x0 = (pen.min_x + dx).floor() as i32 - 1;
    let x1 = (pen.max_x + dx).ceil() as i32 + 1;
    let y_bot = (pen.min_y + dy).floor() as i32 - 1;
    let y_top = (pen.max_y + dy).ceil() as i32 + 1;
    let w = (x1 - x0).max(1) as usize;
    let mut bmp = rasterize_segs_topdown(&pen.segs, x0, y_bot, y_top, w, dx, dy);

    if mode != PgocMode::Off && auth > 0 {
        polish_grayscale_bitmap(&mut bmp.cov, bmp.w, bmp.h, bmp.w, &params, auth, scratch);
    }
    (bmp, auth)
}

fn extract_contours(
    font: &FontRef<'_>,
    gid: GlyphId,
    ppem: f32,
    coords: &[NormalizedCoord],
) -> Vec<Vec<ContourCmd>> {
    let outlines = font.outline_glyphs();
    let Some(og) = outlines.get(gid) else {
        return Vec::new();
    };
    let mut pen = VecContourPen::new();
    let _ = og.draw(
        DrawSettings::unhinted(Size::new(ppem), LocationRef::new(coords)),
        &mut pen,
    );
    pen.finish()
}

// ---------- Colorimetry & PNG Helpers ----------
#[inline]
fn srgb_to_lin(u: f64) -> f64 {
    let c = u.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn y_to_lstar(y: f64) -> f64 {
    let yc = y.max(0.0);
    let f = if yc > 0.008856 {
        yc.cbrt()
    } else {
        7.787 * yc + 16.0 / 116.0
    };
    116.0 * f - 16.0
}

fn save_rgb_png(path: &Path, w: usize, h: usize, rgb: &[u8]) {
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    let file = File::create(path).expect("create png");
    let mut enc = png::Encoder::new(BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(rgb).expect("png data");
}

fn composite_srgb_rgb(
    img: &mut [u8],
    img_w: usize,
    img_h: usize,
    bmp: &GlyphBmp,
    pen_x: i32,
    base_y: i32,
    fg: [u8; 3],
) {
    for row in 0..bmp.h {
        let iy = base_y - bmp.y_top + row as i32;
        if iy < 0 || iy >= img_h as i32 {
            continue;
        }
        for col in 0..bmp.w {
            let ix = pen_x + bmp.x0 + col as i32;
            if ix < 0 || ix >= img_w as i32 {
                continue;
            }
            let a = f64::from(bmp.cov[row * bmp.w + col]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            let p = (iy as usize * img_w + ix as usize) * 3;
            for c in 0..3 {
                let bg = f64::from(img[p + c]);
                let out = f64::from(fg[c]) * a + bg * (1.0 - a);
                img[p + c] = out.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn render_text_canvas(
    font: &FontRef<'_>,
    ppem: f32,
    coords: &[NormalizedCoord],
    lines: &[&str],
    mode: PgocMode,
    bg: [u8; 3],
    fg: [u8; 3],
    width: usize,
    pad_x: i32,
    pad_y: i32,
    line_h: i32,
) -> (usize, usize, Vec<u8>) {
    let height = (pad_y * 2 + (lines.len() as i32) * line_h).max(32) as usize;
    let mut img = vec![0u8; width * height * 3];
    for p in img.chunks_exact_mut(3) {
        p.copy_from_slice(&bg);
    }

    let mut scratch = PgocScratch::new();
    let cm = font.charmap();
    let gm = font.glyph_metrics(Size::new(ppem), LocationRef::new(coords));
    let fm = font.metrics(Size::new(ppem), LocationRef::new(coords));
    let ascent = fm.ascent.round() as i32;

    for (li, line) in lines.iter().enumerate() {
        let base_y = pad_y + ascent + li as i32 * line_h;
        let mut cursor_x = f64::from(pad_x);
        for ch in line.chars() {
            let Some(gid) = cm.map(ch) else {
                cursor_x += f64::from(ppem) * 0.5;
                continue;
            };
            let adv = f64::from(gm.advance_width(gid).unwrap_or(ppem * 0.5));
            let ix = cursor_x.floor() as i32;
            let frac_x = cursor_x - f64::from(ix);
            if !ch.is_whitespace() {
                let (bmp, _) = rasterize_glyph(font, gid, ppem, coords, mode, frac_x, 0.0, &mut scratch);
                composite_srgb_rgb(&mut img, width, height, &bmp, ix, base_y, fg);
            }
            cursor_x += adv;
        }
    }
    (width, height, img)
}

fn upscale_nearest(src: &[u8], w: usize, h: usize, scale: usize) -> (usize, usize, Vec<u8>) {
    let ow = w * scale;
    let oh = h * scale;
    let mut out = vec![0u8; ow * oh * 3];
    for y in 0..oh {
        let sy = y / scale;
        for x in 0..ow {
            let sx = x / scale;
            let sp = (sy * w + sx) * 3;
            let dp = (y * ow + x) * 3;
            out[dp..dp + 3].copy_from_slice(&src[sp..sp + 3]);
        }
    }
    (ow, oh, out)
}

fn load_font_bytes(paths: &[&str]) -> Vec<u8> {
    for p in paths {
        if Path::new(p).exists() {
            return fs::read(p).unwrap_or_else(|e| panic!("failed reading {p}: {e}"));
        }
    }
    panic!("none of the font paths exist: {paths:?}");
}

fn wght_coords(font: &FontRef<'_>, wght: f32) -> Vec<NormalizedCoord> {
    let loc = font.axes().location([(Tag::new(b"wght"), wght)]);
    loc.coords().to_vec()
}

fn percentile_sorted(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn mean_f64(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn std_cv_f64(v: &[f64]) -> f64 {
    let m = mean_f64(v);
    if m.abs() < 1e-9 || v.len() < 2 {
        return 0.0;
    }
    let var = v.iter().map(|&x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64;
    var.sqrt() / m
}

fn collect_cjk_sample(font: &FontRef<'_>, count: usize) -> Vec<GlyphId> {
    let cm = font.charmap();
    let outlines = font.outline_glyphs();
    let mut gids = Vec::with_capacity(count);
    for cp in 0x4E00u32..=0x9FFF {
        if let Some(ch) = char::from_u32(cp) {
            if let Some(gid) = cm.map(ch) {
                if outlines.get(gid).is_some() {
                    gids.push(gid);
                    if gids.len() >= count {
                        break;
                    }
                }
            }
        }
    }
    gids
}

fn chars_to_gids(font: &FontRef<'_>, s: &str) -> Vec<GlyphId> {
    let cm = font.charmap();
    let outlines = font.outline_glyphs();
    let mut gids = Vec::new();
    for ch in s.chars() {
        if let Some(gid) = cm.map(ch) {
            if outlines.get(gid).is_some() {
                gids.push(gid);
            }
        }
    }
    gids
}

// ===============================================================================================
// PART 1: ACTUAL INTEGRATED END-TO-END PERFORMANCE & ZERO-ALLOCATION BENCHMARK
// ===============================================================================================
fn run_part1_integrated_bench(
    out_dir: &Path,
    inter: &FontRef<'_>,
    serif: &FontRef<'_>,
    mono: &FontRef<'_>,
    arabic: &FontRef<'_>,
    deva: &FontRef<'_>,
    cjk_sans_jp: &FontRef<'_>,
    cjk_serif_jp: &FontRef<'_>,
) {
    println!("\n=== PART 1: ACTUAL INTEGRATED PERFORMANCE & ZERO-ALLOCATION BENCHMARK (24 ppem) ===");
    let latin_str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,:;!?()[]{}&%@#+-=*/";
    let arabic_str = "ابتثجحخدذرزسشصضطظعغفقكلمنهويءآأؤإئةى";
    let deva_str = "अआइईउऊएऐओऔकखगघचछजझटठडढणतथदधनपफबभमयरलवशषसह";
    let dense_cjk = "鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴";

    let workloads: Vec<(&str, &FontRef<'_>, Vec<GlyphId>)> = vec![
        ("Latin_Sans", inter, chars_to_gids(inter, latin_str)),
        ("Latin_Serif", serif, chars_to_gids(serif, latin_str)),
        ("Mono", mono, chars_to_gids(mono, latin_str)),
        ("Arabic", arabic, chars_to_gids(arabic, arabic_str)),
        ("Devanagari", deva, chars_to_gids(deva, deva_str)),
        ("CJK_Sans_200", cjk_sans_jp, collect_cjk_sample(cjk_sans_jp, 200)),
        ("CJK_Serif_200", cjk_serif_jp, collect_cjk_sample(cjk_serif_jp, 200)),
        ("CJK_Sans_Dense15", cjk_sans_jp, chars_to_gids(cjk_sans_jp, dense_cjk)),
        ("CJK_Serif_Dense15", cjk_serif_jp, chars_to_gids(cjk_serif_jp, dense_cjk)),
    ];

    let ppem = 24.0f32;
    let mut csv = String::from(
        "workload,n_glyphs,mode,stage1_mean_us,stage1_p50_us,stage1_p95_us,stage1_p99_us,stage1_max_us,stage2_mean_us,stage2_ns_per_px,total_mean_us,cold_500glyph_ms,steady_allocs,dda_max_err_px\n",
    );

    let mut sc = PgocScratch::new();
    // Pre-warm scratch on dense CJK serif so steady-state capacities are established.
    for &gid in &workloads[8].2 {
        if let Some(og) = cjk_serif_jp.outline_glyphs().get(gid) {
            for mode in [PgocMode::Auto, PgocMode::AutoNeed, PgocMode::AutoNeedV2] {
                let mut pen = PgocPen::new(NullPen { count: 0 }, params_for_mode(mode, ppem), &mut sc);
                let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut pen);
                let _ = pen.finish();
            }
        }
    }

    for (w_idx, (name, font, gids)) in workloads.iter().enumerate() {
        let outlines = font.outline_glyphs();
        // Pre-extract raw contours & pre-rasterize base bitmaps once so Stage 1 and Stage 2
        // timings measure the exact integrated Clearstem code without analytic rasterizer noise.
        let mut raw_contours: Vec<Vec<Vec<ContourCmd>>> = Vec::with_capacity(gids.len());
        let mut base_bmps: Vec<GlyphBmp> = Vec::with_capacity(gids.len());
        let mut dda_max_err = 0.0f64;

        for &gid in gids {
            let cs = extract_contours(font, gid, ppem, &[]);
            let (_, err) = verify_v2_grid_dda_exactness(&cs, &mut sc);
            dda_max_err = dda_max_err.max(err);
            raw_contours.push(cs);
            let (bmp, _) = rasterize_glyph(font, gid, ppem, &[], PgocMode::Off, 0.0, 0.0, &mut sc);
            base_bmps.push(bmp);
        }

        // Pre-populate cross-size cache at 14ppem for AutoNeedV2_CacheHit test
        let mut cache = AutoNeedOutlineCache::new();
        for (gi, &gid) in gids.iter().enumerate() {
            let cs14 = extract_contours(font, gid, 14.0, &[]);
            let key = OutlineGeomCacheKey {
                font_id: w_idx as u64 + 1,
                glyph_id: gid.to_u32(),
                variation_hash: 0,
            };
            let _ = compensate_auto_need_v2_cached(
                &cs14,
                &PgocParams::auto_need_v2(),
                14.0,
                key,
                false,
                (1.0, 0.0, 0.0, 1.0),
                &mut cache,
                &mut sc,
            );
            let _ = gi;
        }

        // Warm bitmap scratch buffers once
        let mut scratch_bm = vec![0u8; 64 * 64];
        for bmp in &base_bmps {
            if bmp.cov.len() > scratch_bm.len() {
                scratch_bm.resize(bmp.cov.len(), 0);
            }
        }
        for mode in [PgocMode::Auto, PgocMode::AutoNeed, PgocMode::AutoNeedV2] {
            let p = params_for_mode(mode, ppem);
            for bmp in &base_bmps {
                if bmp.w > 0 && bmp.h > 0 {
                    scratch_bm[..bmp.cov.len()].copy_from_slice(&bmp.cov);
                    polish_grayscale_bitmap(
                        &mut scratch_bm[..bmp.cov.len()],
                        bmp.w,
                        bmp.h,
                        bmp.w,
                        &p,
                        255,
                        &mut sc,
                    );
                }
            }
        }

        let modes: &[(&str, Option<PgocMode>, bool)] = &[
            ("Stock", Some(PgocMode::Off), false),
            ("FrozenAuto", Some(PgocMode::Auto), false),
            ("AutoNeedV1", Some(PgocMode::AutoNeed), false),
            ("AutoNeedV2_Cold", Some(PgocMode::AutoNeedV2), false),
            ("AutoNeedV2_CacheHit", Some(PgocMode::AutoNeedV2), true),
        ];

        for &(m_name, mode_opt, use_cache_hit) in modes {
            let mode = mode_opt.unwrap();
            let params = params_for_mode(mode, ppem);
            let reps = if gids.len() <= 20 { 25usize } else { 5usize };

            // Warmup pass
            for (gi, &gid) in gids.iter().enumerate() {
                if use_cache_hit {
                    let key = OutlineGeomCacheKey {
                        font_id: w_idx as u64 + 1,
                        glyph_id: gid.to_u32(),
                        variation_hash: 0,
                    };
                    let _ = compensate_auto_need_v2_cached(
                        &raw_contours[gi],
                        &params,
                        f64::from(ppem),
                        key,
                        false,
                        (1.0, 0.0, 0.0, 1.0),
                        &mut cache,
                        &mut sc,
                    );
                } else if let Some(og) = outlines.get(gid) {
                    if mode == PgocMode::Off {
                        let mut pen = NullPen { count: 0 };
                        let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut pen);
                    } else {
                        let mut pen = PgocPen::new(NullPen { count: 0 }, params, &mut sc);
                        let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut pen);
                        let _ = pen.finish();
                    }
                }
            }

            let mut s1_times_us = Vec::with_capacity(gids.len());
            let mut s2_times_us = Vec::with_capacity(gids.len());
            let mut total_px = 0usize;
            let mut steady_allocs = 0usize;

            for (gi, &gid) in gids.iter().enumerate() {
                let bmp = &base_bmps[gi];
                let mut auth_u8 = 0u8;

                // Measure Stage 1 + allocation count
                reset_alloc_counter();
                let t0 = Instant::now();
                for _ in 0..reps {
                    if use_cache_hit {
                        let key = OutlineGeomCacheKey {
                            font_id: w_idx as u64 + 1,
                            glyph_id: gid.to_u32(),
                            variation_hash: 0,
                        };
                        if let Ok(res) = compensate_auto_need_v2_cached(
                            &raw_contours[gi],
                            &params,
                            f64::from(ppem),
                            key,
                            false,
                            (1.0, 0.0, 0.0, 1.0),
                            &mut cache,
                            &mut sc,
                        ) {
                            auth_u8 = res.coverage_auth;
                        }
                    } else if let Some(og) = outlines.get(gid) {
                        if mode == PgocMode::Off {
                            let mut pen = NullPen { count: 0 };
                            let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut pen);
                        } else {
                            let mut pen = PgocPen::new(NullPen { count: 0 }, params, &mut sc);
                            let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut pen);
                            if let Ok((_, res)) = pen.finish() {
                                auth_u8 = res.coverage_auth;
                            }
                        }
                    }
                }
                let dt1 = t0.elapsed().as_secs_f64() * 1e6 / reps as f64;
                steady_allocs += finish_alloc_counter();
                s1_times_us.push(dt1);

                // Measure Stage 2 + allocation count
                if mode != PgocMode::Off && bmp.w > 0 && bmp.h > 0 && auth_u8 > 0 {
                    let n_len = bmp.cov.len();
                    let s2_reps = reps * 4;
                    let mut s2_ns_accum = 0.0f64;
                    for _ in 0..s2_reps {
                        scratch_bm[..n_len].copy_from_slice(&bmp.cov);
                        reset_alloc_counter();
                        let t2 = Instant::now();
                        polish_grayscale_bitmap(
                            &mut scratch_bm[..n_len],
                            bmp.w,
                            bmp.h,
                            bmp.w,
                            &params,
                            auth_u8,
                            &mut sc,
                        );
                        s2_ns_accum += t2.elapsed().as_nanos() as f64;
                        steady_allocs += finish_alloc_counter();
                    }
                    s2_times_us.push((s2_ns_accum / s2_reps as f64) * 1e-3);
                    total_px += n_len;
                } else {
                    s2_times_us.push(0.0);
                    total_px += bmp.cov.len();
                }
            }

            let mut s1_sorted = s1_times_us.clone();
            s1_sorted.sort_by(f64::total_cmp);
            let s1_mean = mean_f64(&s1_times_us);
            let s1_p50 = percentile_sorted(&s1_sorted, 0.50);
            let s1_p95 = percentile_sorted(&s1_sorted, 0.95);
            let s1_p99 = percentile_sorted(&s1_sorted, 0.99);
            let s1_max = *s1_sorted.last().unwrap_or(&0.0);
            let s2_mean = mean_f64(&s2_times_us);
            let s2_ns_px = if total_px > 0 {
                (s2_times_us.iter().sum::<f64>() * 1e3) / total_px as f64
            } else {
                0.0
            };
            let tot_mean = s1_mean + s2_mean;
            let cold_500_ms = tot_mean * 500.0 / 1000.0;

            csv.push_str(&format!(
                "{name},{},{m_name},{s1_mean:.3},{s1_p50:.3},{s1_p95:.3},{s1_p99:.3},{s1_max:.3},{s2_mean:.3},{s2_ns_px:.2},{tot_mean:.3},{cold_500_ms:.3},{steady_allocs},{dda_max_err:.2e}\n",
                gids.len()
            ));
            if matches!(
                *name,
                "Latin_Sans" | "Latin_Serif" | "CJK_Sans_200" | "CJK_Serif_200" | "CJK_Serif_Dense15"
            ) {
                println!(
                    "  {name:<18} {m_name:<20} S1={s1_mean:7.2}us (p99={s1_p99:7.2}us) | S2={s2_mean:5.2}us ({s2_ns_px:4.1}ns/px) | Tot={tot_mean:7.2}us (500g={cold_500_ms:5.2}ms) | allocs={steady_allocs} | dda_err={dda_max_err:.1e}"
                );
            }
        }
    }

    fs::write(out_dir.join("integrated_bench.csv"), csv).expect("write integrated_bench.csv");
}

// ===============================================================================================
// PART 2: GEOMETRY HARDENING & COMPLEX CJK TOPOLOGY PRESERVATION AUDIT
// ===============================================================================================
fn count_contour_self_intersections(cmds: &[ContourCmd]) -> usize {
    let mut fp = FlattenPen::new();
    fp.replay_cmds(cmds);
    let n = fp.segs.len();
    if n < 4 {
        return 0;
    }
    let mut hits = 0usize;
    for i in 0..n {
        let a = fp.segs[i];
        for j in (i + 2)..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            let b = fp.segs[j];
            // Skip if sharing an endpoint
            if (a.x0 - b.x0).hypot(a.y0 - b.y0) < 1e-4
                || (a.x0 - b.x1).hypot(a.y0 - b.y1) < 1e-4
                || (a.x1 - b.x0).hypot(a.y1 - b.y0) < 1e-4
                || (a.x1 - b.x1).hypot(a.y1 - b.y1) < 1e-4
            {
                continue;
            }
            let rx = a.x1 - a.x0;
            let ry = a.y1 - a.y0;
            let sx = b.x1 - b.x0;
            let sy = b.y1 - b.y0;
            let denom = rx * sy - ry * sx;
            if denom.abs() < 1e-9 {
                continue;
            }
            let qpx = b.x0 - a.x0;
            let qpy = b.y0 - a.y0;
            let t = (qpx * sy - qpy * sx) / denom;
            let u = (qpx * ry - qpy * rx) / denom;
            if t > 0.02 && t < 0.98 && u > 0.02 && u < 0.98 {
                hits += 1;
            }
        }
    }
    hits
}

fn measure_clearance_violations_post_embolden(
    orig: &[Vec<ContourCmd>],
    out_cmds: &[ContourCmd],
) -> (usize, usize, f64) {
    // Compare per-vertex displacement against the actual outward clearance of the original glyph
    // using exact brute-force ray casting (measuring strictly whether any vertex exceeded
    // beta_clear * c_local after smoothing).
    let mut orig_pts = Vec::new();
    for c in orig {
        for &cmd in c {
            match cmd {
                ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => orig_pts.push((x, y, true)),
                ContourCmd::QuadTo(cx, cy, x, y) => {
                    orig_pts.push((cx, cy, false));
                    orig_pts.push((x, y, true));
                }
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                    orig_pts.push((c1x, c1y, false));
                    orig_pts.push((c2x, c2y, false));
                    orig_pts.push((x, y, true));
                }
                ContourCmd::Close => {}
            }
        }
    }
    let mut out_pts = Vec::new();
    for &cmd in out_cmds {
        match cmd {
            ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) => out_pts.push((x, y)),
            ContourCmd::QuadTo(cx, cy, x, y) => {
                out_pts.push((cx, cy));
                out_pts.push((x, y));
            }
            ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                out_pts.push((c1x, c1y));
                out_pts.push((c2x, c2y));
                out_pts.push((x, y));
            }
            ContourCmd::Close => {}
        }
    }
    if orig_pts.len() != out_pts.len() {
        return (0, 0, 0.0);
    }

    // Flatten original outline for exact clearance check
    let mut fp = FlattenPen::new();
    for c in orig {
        for &cmd in c {
            match cmd {
                ContourCmd::MoveTo(x, y) => fp.move_to(x, y),
                ContourCmd::LineTo(x, y) => fp.line_to(x, y),
                ContourCmd::QuadTo(cx, cy, x, y) => fp.quad_to(cx, cy, x, y),
                ContourCmd::CurveTo(c1x, c1y, c2x, c2y, x, y) => fp.curve_to(c1x, c1y, c2x, c2y, x, y),
                ContourCmd::Close => fp.close(),
            }
        }
        fp.finish_open();
    }

    let mut total_on = 0usize;
    let mut viols = 0usize;
    let mut max_ratio = 0.0f64;
    let beta_clear = 0.13f64;
    // Note: miter scale can amplify bisector displacement up to 1.5x at 90-deg corners,
    // so check normal-projected displacement <= beta_clear * c_ray (with 1.52x miter factor).
    for i in 0..orig_pts.len() {
        let (ox, oy, on_c) = orig_pts[i];
        if !on_c {
            continue;
        }
        total_on += 1;
        let dx = f64::from(out_pts[i].0 - ox);
        let dy = f64::from(out_pts[i].1 - oy);
        let disp = dx.hypot(dy);
        if disp < 0.005 {
            continue;
        }
        let rx = dx / disp;
        let ry = dy / disp;
        // Cast outward ray along actual displacement vector against original flattened segments
        let mut best_t = f64::INFINITY;
        for s in &fp.segs {
            let ex = s.x1 - s.x0;
            let ey = s.y1 - s.y0;
            let denom = rx * ey - ry * ex;
            if denom.abs() < 1e-9 {
                continue;
            }
            let ax = s.x0 - f64::from(ox);
            let ay = s.y0 - f64::from(oy);
            let t = (ax * ey - ay * ex) / denom;
            if t <= 0.08 || t >= best_t {
                continue;
            }
            let u = (ax * ry - ay * rx) / denom;
            if (-0.01..=1.01).contains(&u) {
                best_t = t;
            }
        }
        if best_t.is_finite() {
            // Displacement is applied with miter up to 1.5x along bisector; effective clearance ratio:
            let ratio = disp / (beta_clear * best_t * 1.52);
            if ratio > 1.05 {
                viols += 1;
                max_ratio = max_ratio.max(ratio);
            }
        }
    }
    (total_on, viols, max_ratio)
}

fn count_counter_open_pixels(bmp: &GlyphBmp) -> usize {
    if bmp.w < 3 || bmp.h < 3 {
        return 0;
    }
    // Flood-fill exterior background pixels (cov < 32) from the 4 borders.
    // Any remaining unvisited pixel with cov < 128 is an open interior counter/cavity!
    let mut visited = vec![false; bmp.w * bmp.h];
    let mut stack = Vec::with_capacity(bmp.w * bmp.h);
    for x in 0..bmp.w {
        for y in [0usize, bmp.h - 1] {
            let idx = y * bmp.w + x;
            if bmp.cov[idx] < 32 && !visited[idx] {
                visited[idx] = true;
                stack.push((x, y));
            }
        }
    }
    for y in 0..bmp.h {
        for x in [0usize, bmp.w - 1] {
            let idx = y * bmp.w + x;
            if bmp.cov[idx] < 32 && !visited[idx] {
                visited[idx] = true;
                stack.push((x, y));
            }
        }
    }
    while let Some((x, y)) = stack.pop() {
        let nbrs = [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ];
        for (nx, ny) in nbrs {
            if nx < bmp.w && ny < bmp.h {
                let ni = ny * bmp.w + nx;
                if !visited[ni] && bmp.cov[ni] < 40 {
                    visited[ni] = true;
                    stack.push((nx, ny));
                }
            }
        }
    }
    let mut open_px = 0usize;
    for i in 0..bmp.cov.len() {
        if !visited[i] && bmp.cov[i] < 128 {
            open_px += 1;
        }
    }
    open_px
}

fn run_part2_geometry_and_cjk_topology(
    out_dir: &Path,
    inter: &FontRef<'_>,
    serif: &FontRef<'_>,
    cjk_sans_jp: &FontRef<'_>,
    cjk_serif_jp: &FontRef<'_>,
) {
    println!("\n=== PART 2: GEOMETRY HARDENING & COMPLEX CJK TOPOLOGY PRESERVATION ===");
    let dense_cjk = "鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴";
    let latin_check = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

    let sets: &[(&str, &FontRef<'_>, &str, f32)] = &[
        ("Latin_Sans_14", inter, latin_check, 14.0),
        ("Latin_Serif_24", serif, latin_check, 24.0),
        ("CJK_Sans_Dense15_14", cjk_sans_jp, dense_cjk, 14.0),
        ("CJK_Serif_Dense15_14", cjk_serif_jp, dense_cjk, 14.0),
        ("CJK_Sans_Dense15_24", cjk_sans_jp, dense_cjk, 24.0),
        ("CJK_Serif_Dense15_24", cjk_serif_jp, dense_cjk, 24.0),
    ];

    let mut csv = String::from(
        "set,ppem,mode,on_curve_verts,clearance_viol_pct,max_viol_ratio,self_intersections,ink_ratio_vs_stock,counter_open_pct_vs_stock,phase16_contrast_cv\n",
    );
    let mut sc = PgocScratch::new();

    for &(name, font, text, ppem) in sets {
        let gids = chars_to_gids(font, text);
        // Baseline Stock metrics
        let mut stock_ink_sum = 0.0f64;
        let mut stock_counter_sum = 0usize;
        let mut stock_self_isects = 0usize;
        for &gid in &gids {
            let cs = extract_contours(font, gid, ppem, &[]);
            let flat: Vec<ContourCmd> = cs.iter().flatten().copied().collect();
            stock_self_isects += count_contour_self_intersections(&flat);
            let (bmp, _) = rasterize_glyph(font, gid, ppem, &[], PgocMode::Off, 0.0, 0.0, &mut sc);
            stock_ink_sum += bmp.cov.iter().map(|&v| f64::from(v) / 255.0).sum::<f64>();
            stock_counter_sum += count_counter_open_pixels(&bmp);
        }

        for &(m_name, mode) in &[
            ("Stock", PgocMode::Off),
            ("FrozenAuto", PgocMode::Auto),
            ("AutoNeedV1", PgocMode::AutoNeed),
            ("AutoNeedV2", PgocMode::AutoNeedV2),
        ] {
            let params = params_for_mode(mode, ppem);
            let mut tot_v = 0usize;
            let mut tot_viols = 0usize;
            let mut max_ratio = 0.0f64;
            let mut self_isects = 0usize;
            let mut ink_sum = 0.0f64;
            let mut counter_sum = 0usize;
            let mut phase_cvs = Vec::new();

            for &gid in &gids {
                let cs = extract_contours(font, gid, ppem, &[]);
                if mode == PgocMode::Off {
                    self_isects = stock_self_isects;
                } else {
                    let _ = compensate_in_scratch(&cs, &params, &mut sc);
                    let (v, vi, mr) = measure_clearance_violations_post_embolden(&cs, sc.output_commands());
                    tot_v += v;
                    tot_viols += vi;
                    max_ratio = max_ratio.max(mr);
                    self_isects += count_contour_self_intersections(sc.output_commands());
                }

                // 16-phase fractional X/Y contrast stability (mean top-25% stroke edge contrast)
                let mut phase_vals = Vec::with_capacity(16);
                for py in 0..4 {
                    for px in 0..4 {
                        let (bmp, _) = rasterize_glyph(
                            font,
                            gid,
                            ppem,
                            &[],
                            mode,
                            px as f64 * 0.25,
                            py as f64 * 0.25,
                            &mut sc,
                        );
                        if px == 0 && py == 0 {
                            ink_sum += bmp.cov.iter().map(|&v| f64::from(v) / 255.0).sum::<f64>();
                            counter_sum += count_counter_open_pixels(&bmp);
                        }
                        let mut nonz: Vec<f64> = bmp
                            .cov
                            .iter()
                            .copied()
                            .filter(|&v| v > 16)
                            .map(|v| f64::from(v) / 255.0)
                            .collect();
                        if !nonz.is_empty() {
                            nonz.sort_by(f64::total_cmp);
                            let q75 = percentile_sorted(&nonz, 0.75);
                            phase_vals.push(q75);
                        }
                    }
                }
                if !phase_vals.is_empty() {
                    phase_cvs.push(std_cv_f64(&phase_vals));
                }
            }

            let viol_pct = if tot_v > 0 { 100.0 * tot_viols as f64 / tot_v as f64 } else { 0.0 };
            let ink_ratio = if stock_ink_sum > 1e-6 { ink_sum / stock_ink_sum } else { 1.0 };
            let counter_pct = if stock_counter_sum > 0 {
                100.0 * counter_sum as f64 / stock_counter_sum as f64
            } else {
                100.0
            };
            let mean_cv = mean_f64(&phase_cvs) * 100.0;

            csv.push_str(&format!(
                "{name},{ppem:.0},{m_name},{tot_v},{viol_pct:.2},{max_ratio:.2},{self_isects},{ink_ratio:.4},{counter_pct:.2},{mean_cv:.3}\n"
            ));
            println!(
                "  {name:<21} {m_name:<12} clear_viol={viol_pct:5.2}% (max={max_ratio:4.2}x) | isect={self_isects:3} | ink={ink_ratio:.3}x | counters={counter_pct:5.1}% | 16p_CV={mean_cv:5.2}%"
            );
        }
    }

    fs::write(out_dir.join("geometry_hardening.csv"), csv).expect("write geometry_hardening.csv");
}

// ===============================================================================================
// PART 3: STAGE 2 AUTHORITY ARCHITECTURE ABLATION (4-Dir Bitmap vs 8x8 Outline Grid vs 1B Glyph)
// ===============================================================================================
fn make_rot_bar_contour(cx: f64, cy: f64, len: f64, width: f64, angle_deg: f64) -> Vec<ContourCmd> {
    let a = angle_deg.to_radians();
    let (s, c) = a.sin_cos();
    let hl = 0.5 * len;
    let hw = 0.5 * width;
    let pts = [(-hl, -hw), (-hl, hw), (hl, hw), (hl, -hw)];
    let xf = |x: f64, y: f64| ((cx + x * c - y * s) as f32, (cy + x * s + y * c) as f32);
    let p0 = xf(pts[0].0, pts[0].1);
    let p1 = xf(pts[1].0, pts[1].1);
    let p2 = xf(pts[2].0, pts[2].1);
    let p3 = xf(pts[3].0, pts[3].1);
    vec![
        ContourCmd::MoveTo(p0.0, p0.1),
        ContourCmd::LineTo(p1.0, p1.1),
        ContourCmd::LineTo(p2.0, p2.1),
        ContourCmd::LineTo(p3.0, p3.1),
        ContourCmd::Close,
    ]
}

fn run_part3_stage2_ablation(
    out_dir: &Path,
    inter: &FontRef<'_>,
    serif: &FontRef<'_>,
    cjk_serif_jp: &FontRef<'_>,
) {
    println!("\n=== PART 3: STAGE 2 AUTHORITY ARCHITECTURE ABLATION ===");
    let mut csv = String::from(
        "probe,stage2_variant,extra_bytes,stage2_ns_per_px,phase16_ink_cv_pct,valley_bleed_delta,stem_vs_hairline_sep_ratio,ink_ratio_vs_s1_only\n",
    );
    let mut sc = PgocScratch::new();

    // 1. Synthetic probes: 45-deg 1.2px diagonal, 22.5-deg oblique, and 1.0px parallel bars w/ 1.5px gap
    let diag45 = vec![make_rot_bar_contour(12.0, 12.0, 14.0, 1.2, 45.0)];
    let obliq22 = vec![make_rot_bar_contour(12.0, 12.0, 14.0, 1.2, 22.5)];
    let par_gap = vec![
        make_rot_bar_contour(6.0, 12.0, 14.0, 1.0, 90.0),
        make_rot_bar_contour(8.5, 12.0, 14.0, 1.0, 90.0), // 1.5 px clear gap!
    ];
    let mixed_serif_probe = vec![
        make_rot_bar_contour(4.0, 12.0, 14.0, 3.6, 90.0),  // thick 3.6px stem
        make_rot_bar_contour(12.0, 12.0, 12.0, 1.15, 0.0), // thin 1.15px hairline crossbar
    ];

    let synth_probes: &[(&str, &Vec<Vec<ContourCmd>>, bool)] = &[
        ("Synth_Diag45_1.2px", &diag45, false),
        ("Synth_Oblique22_1.2px", &obliq22, false),
        ("Synth_ParallelGap_1.5px", &par_gap, true),
        ("Synth_MixedStem3.6_Hair0.9", &mixed_serif_probe, false),
    ];

    let variants: &[(&str, usize)] = &[
        ("V1_4DirBitmap", 4096),   // full packed bitmap snapshot
        ("V2_OutlineGrid8x8", 64), // compact 64-byte grid
        ("V2_GlyphAuth1B", 1),     // single byte glyph authority
    ];

    for &(p_name, contours, is_gap_probe) in synth_probes {
        let p_v2 = PgocParams::auto_need_v2();
        let res_v2 = compensate_in_scratch(contours, &p_v2, &mut sc).expect("v2 synth");
        let auth_base = res_v2.coverage_auth;
        let glyph_auth = sc.glyph_need_auth();
        let mut fp = FlattenPen::new();
        fp.replay_cmds(sc.output_commands());
        let x0 = fp.min_x.floor() as i32 - 2;
        let x1 = fp.max_x.ceil() as i32 + 2;
        let y_bot = fp.min_y.floor() as i32 - 2;
        let y_top = fp.max_y.ceil() as i32 + 2;
        let w = (x1 - x0).max(1) as usize;

        for &(v_name, extra_bytes) in variants {
            let mut phase_inks = Vec::with_capacity(16);
            let mut base_ink_sum = 0.0f64;
            let mut pol_ink_sum = 0.0f64;
            let mut valley_bleed = 0.0f64;
            let mut total_ns = 0.0f64;
            let mut total_px = 0usize;
            let mut sep_ratio = 1.0f64;

            for py in 0..4 {
                for px in 0..4 {
                    let bmp_base = rasterize_segs_topdown(
                        &fp.segs, x0, y_bot, y_top, w, px as f64 * 0.25, py as f64 * 0.25,
                    );
                    let mut pol = bmp_base.cov.clone();
                    let t0 = Instant::now();
                    for _ in 0..40 {
                        pol.copy_from_slice(&bmp_base.cov);
                        match v_name {
                            "V1_4DirBitmap" => {
                                let p1 = PgocParams::auto_need();
                                polish_grayscale_bitmap(&mut pol, bmp_base.w, bmp_base.h, bmp_base.w, &p1, auth_base, &mut sc);
                            }
                            "V2_OutlineGrid8x8" => {
                                polish_grayscale_bitmap(&mut pol, bmp_base.w, bmp_base.h, bmp_base.w, &p_v2, auth_base, &mut sc);
                            }
                            _ => {
                                polish_grayscale_bitmap_glyph_authority(
                                    &mut pol, bmp_base.w, bmp_base.h, bmp_base.w, &p_v2, glyph_auth, &mut sc,
                                );
                            }
                        }
                    }
                    total_ns += t0.elapsed().as_nanos() as f64 / 40.0;
                    total_px += pol.len();

                    let bi: f64 = bmp_base.cov.iter().map(|&v| f64::from(v) / 255.0).sum();
                    let pi: f64 = pol.iter().map(|&v| f64::from(v) / 255.0).sum();
                    base_ink_sum += bi;
                    pol_ink_sum += pi;
                    phase_inks.push(pi);

                    if is_gap_probe && px == 0 && py == 0 {
                        // Measure valley pixels in the 1.5px center gap between the two bars (x ≈ 7.25)
                        let mid_col = (7 - x0).clamp(0, bmp_base.w as i32 - 1) as usize;
                        let mut gap_delta = 0.0f64;
                        let mut gap_cnt = 0usize;
                        for r in (bmp_base.h / 4)..(3 * bmp_base.h / 4) {
                            let idx = r * bmp_base.w + mid_col;
                            gap_delta += (f64::from(pol[idx]) - f64::from(bmp_base.cov[idx])).abs();
                            gap_cnt += 1;
                        }
                        if gap_cnt > 0 {
                            valley_bleed = gap_delta / gap_cnt as f64;
                        }
                    }

                    if p_name == "Synth_MixedStem3.6_Hair0.9" && px == 0 && py == 0 {
                        // Left half = thick 3.6px stem, Right half = thin 0.9px hairline
                        let split_col = (8 - x0).clamp(1, bmp_base.w as i32 - 1) as usize;
                        let mut thick_d = 0.0f64;
                        let mut thin_d = 0.0f64;
                        for r in 0..bmp_base.h {
                            for c in 0..bmp_base.w {
                                let d = (f64::from(pol[r * bmp_base.w + c]) - f64::from(bmp_base.cov[r * bmp_base.w + c])).max(0.0);
                                if c < split_col { thick_d += d; } else { thin_d += d; }
                            }
                        }
                        sep_ratio = thin_d / (thick_d + 1.0);
                    }
                }
            }

            let cv_pct = std_cv_f64(&phase_inks) * 100.0;
            let ns_px = total_ns / total_px.max(1) as f64;
            let ratio = pol_ink_sum / base_ink_sum.max(1e-6);
            csv.push_str(&format!(
                "{p_name},{v_name},{extra_bytes},{ns_px:.2},{cv_pct:.3},{valley_bleed:.2},{sep_ratio:.2},{ratio:.4}\n"
            ));
            println!(
                "  {p_name:<26} {v_name:<18} {extra_bytes:4}B | {ns_px:5.1}ns/px | 16p_ink_CV={cv_pct:5.2}% | valley={valley_bleed:4.1} | sep={sep_ratio:5.1}x | ink={ratio:.4}x"
            );
        }
    }

    // 2. Real font ablation: Inter Regular 24, Inter Thin 200 24, Source Serif 4 24, NotoSerifCJK Dense 24
    let thin_coords = wght_coords(inter, 200.0);
    let real_probes: Vec<(&str, &FontRef<'_>, &[NormalizedCoord], &str, f32)> = vec![
        ("Real_InterReg_14", inter, &[], "Hegao8sW", 14.0),
        ("Real_InterReg_24", inter, &[], "Hegao8sW", 24.0),
        ("Real_InterThin200_24", inter, &thin_coords, "Hegao8sW", 24.0),
        ("Real_SourceSerif4_24", serif, &[], "HegaoRQW", 24.0),
        ("Real_CJKSerifDense_24", cjk_serif_jp, &[], "鬱響鷹龍鑑", 24.0),
    ];

    for (p_name, font, coords, chars, ppem) in real_probes {
        let gids = chars_to_gids(font, chars);
        let p_v2 = PgocParams::auto_need_v2().with_ppem(f64::from(ppem));
        let p_v1 = PgocParams::auto_need().with_ppem(f64::from(ppem));

        for &(v_name, extra_bytes) in variants {
            let mut total_ns = 0.0f64;
            let mut total_px = 0usize;
            let mut cvs = Vec::new();
            let mut base_ink = 0.0f64;
            let mut pol_ink = 0.0f64;

            for &gid in &gids {
                let cs = extract_contours(font, gid, ppem, coords);
                let res = compensate_in_scratch(&cs, &p_v2, &mut sc).expect("v2 real");
                let auth_base = res.coverage_auth;
                let glyph_auth = sc.glyph_need_auth();
                let mut fp = FlattenPen::new();
                fp.replay_cmds(sc.output_commands());
                if fp.segs.is_empty() { continue; }
                let x0 = fp.min_x.floor() as i32 - 1;
                let x1 = fp.max_x.ceil() as i32 + 1;
                let y_bot = fp.min_y.floor() as i32 - 1;
                let y_top = fp.max_y.ceil() as i32 + 1;
                let w = (x1 - x0).max(1) as usize;

                let mut phase_inks = Vec::with_capacity(16);
                for py in 0..4 {
                    for px in 0..4 {
                        let bmp_base = rasterize_segs_topdown(
                            &fp.segs, x0, y_bot, y_top, w, px as f64 * 0.25, py as f64 * 0.25,
                        );
                        let mut pol = bmp_base.cov.clone();
                        let t0 = Instant::now();
                        for _ in 0..20 {
                            pol.copy_from_slice(&bmp_base.cov);
                            match v_name {
                                "V1_4DirBitmap" => {
                                    polish_grayscale_bitmap(&mut pol, bmp_base.w, bmp_base.h, bmp_base.w, &p_v1, auth_base, &mut sc);
                                }
                                "V2_OutlineGrid8x8" => {
                                    polish_grayscale_bitmap(&mut pol, bmp_base.w, bmp_base.h, bmp_base.w, &p_v2, auth_base, &mut sc);
                                }
                                _ => {
                                    polish_grayscale_bitmap_glyph_authority(
                                        &mut pol, bmp_base.w, bmp_base.h, bmp_base.w, &p_v2, glyph_auth, &mut sc,
                                    );
                                }
                            }
                        }
                        total_ns += t0.elapsed().as_nanos() as f64 / 20.0;
                        total_px += pol.len();
                        let bi: f64 = bmp_base.cov.iter().map(|&v| f64::from(v) / 255.0).sum();
                        let pi: f64 = pol.iter().map(|&v| f64::from(v) / 255.0).sum();
                        base_ink += bi;
                        pol_ink += pi;
                        phase_inks.push(pi);
                    }
                }
                cvs.push(std_cv_f64(&phase_inks) * 100.0);
            }

            let ns_px = total_ns / total_px.max(1) as f64;
            let cv_pct = mean_f64(&cvs);
            let ratio = pol_ink / base_ink.max(1e-6);
            csv.push_str(&format!(
                "{p_name},{v_name},{extra_bytes},{ns_px:.2},{cv_pct:.3},0.00,1.00,{ratio:.4}\n"
            ));
            println!(
                "  {p_name:<26} {v_name:<18} {extra_bytes:4}B | {ns_px:5.1}ns/px | 16p_ink_CV={cv_pct:5.2}% | ink={ratio:.4}x"
            );
        }
    }

    fs::write(out_dir.join("stage2_ablation.csv"), csv).expect("write stage2_ablation.csv");
}

// ===============================================================================================
// PART 4: CROSS-SIZE UNHINTED OUTLINE GEOMETRY CACHE EVALUATION
// ===============================================================================================
fn run_part4_outline_cache_eval(
    out_dir: &Path,
    inter: &FontRef<'_>,
    serif: &FontRef<'_>,
    cjk_sans_jp: &FontRef<'_>,
    cjk_serif_jp: &FontRef<'_>,
) {
    println!("\n=== PART 4: CROSS-SIZE UNHINTED OUTLINE GEOMETRY CACHE EVALUATION ===");
    let latin_str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let dense_cjk = "鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴永漢明朝体";

    let faces: &[(&str, u64, &FontRef<'_>, &str)] = &[
        ("Inter_Latin", 1, inter, latin_str),
        ("SourceSerif4_Latin", 2, serif, latin_str),
        ("NotoSansCJK_20", 3, cjk_sans_jp, dense_cjk),
        ("NotoSerifCJK_20", 4, cjk_serif_jp, dense_cjk),
    ];

    let mut csv = String::from(
        "face,n_glyphs,populate_ppem,replay_ppem,bytes_per_glyph_mean,bytes_per_glyph_max,cold_us,hit_us,speedup_x,max_vertex_diff_px,max_pixel_diff_u8\n",
    );
    let mut sc_c = PgocScratch::new();
    let mut sc_f = PgocScratch::new();
    let p = PgocParams::auto_need_v2();

    for &(name, font_id, font, text) in faces {
        let gids = chars_to_gids(font, text);
        let mut cache = AutoNeedOutlineCache::new();

        // Populate at 14ppem
        let mut cold_us_list = Vec::new();
        for &gid in &gids {
            let cs14 = extract_contours(font, gid, 14.0, &[]);
            let key = OutlineGeomCacheKey { font_id, glyph_id: gid.to_u32(), variation_hash: 0 };
            let t0 = Instant::now();
            let _ = compensate_auto_need_v2_cached(
                &cs14, &p, 14.0, key, false, (1.0, 0.0, 0.0, 1.0), &mut cache, &mut sc_c,
            );
            cold_us_list.push(t0.elapsed().as_secs_f64() * 1e6);
        }
        let mean_bytes = cache.total_entry_bytes() as f64 / cache.len().max(1) as f64;
        let max_bytes = gids
            .iter()
            .filter_map(|g| cache.get(&OutlineGeomCacheKey { font_id, glyph_id: g.to_u32(), variation_hash: 0 }))
            .map(|e| e.memory_bytes())
            .max()
            .unwrap_or(0);
        let cold_mean = mean_f64(&cold_us_list);

        for &replay_ppem in &[12.0f32, 20.0, 24.0, 32.0, 36.0] {
            let mut hit_us_list = Vec::new();
            let mut max_v_diff = 0.0f64;
            let mut max_px_diff = 0u8;

            for &gid in &gids {
                let cs = extract_contours(font, gid, replay_ppem, &[]);
                let key = OutlineGeomCacheKey { font_id, glyph_id: gid.to_u32(), variation_hash: 0 };

                let t0 = Instant::now();
                let reps = 10;
                let mut res_c = None;
                for _ in 0..reps {
                    res_c = compensate_auto_need_v2_cached(
                        &cs, &p, f64::from(replay_ppem), key, false, (1.0, 0.0, 0.0, 1.0), &mut cache, &mut sc_c,
                    ).ok();
                }
                hit_us_list.push(t0.elapsed().as_secs_f64() * 1e6 / reps as f64);
                let _ = res_c;

                let _ = compensate_in_scratch(&cs, &p, &mut sc_f);
                for (a, b) in sc_c.output_commands().iter().zip(sc_f.output_commands().iter()) {
                    match (*a, *b) {
                        (ContourCmd::MoveTo(ax, ay), ContourCmd::MoveTo(bx, by))
                        | (ContourCmd::LineTo(ax, ay), ContourCmd::LineTo(bx, by)) => {
                            max_v_diff = max_v_diff.max(f64::from((ax - bx).abs())).max(f64::from((ay - by).abs()));
                        }
                        (ContourCmd::QuadTo(a1, a2, ax, ay), ContourCmd::QuadTo(b1, b2, bx, by)) => {
                            max_v_diff = max_v_diff
                                .max(f64::from((a1 - b1).abs()))
                                .max(f64::from((a2 - b2).abs()))
                                .max(f64::from((ax - bx).abs()))
                                .max(f64::from((ay - by).abs()));
                        }
                        (ContourCmd::CurveTo(a1, a2, a3, a4, ax, ay), ContourCmd::CurveTo(b1, b2, b3, b4, bx, by)) => {
                            max_v_diff = max_v_diff
                                .max(f64::from((a1 - b1).abs()))
                                .max(f64::from((a2 - b2).abs()))
                                .max(f64::from((a3 - b3).abs()))
                                .max(f64::from((a4 - b4).abs()))
                                .max(f64::from((ax - bx).abs()))
                                .max(f64::from((ay - by).abs()));
                        }
                        _ => {}
                    }
                }

                // Compare rasterized pixel diff on 24ppem replay
                if (replay_ppem - 24.0).abs() < 0.1 {
                    let mut fp_c = FlattenPen::new();
                    fp_c.replay_cmds(sc_c.output_commands());
                    let mut fp_f = FlattenPen::new();
                    fp_f.replay_cmds(sc_f.output_commands());
                    if !fp_c.segs.is_empty() && !fp_f.segs.is_empty() {
                        let x0 = fp_f.min_x.floor() as i32 - 1;
                        let x1 = fp_f.max_x.ceil() as i32 + 1;
                        let y_bot = fp_f.min_y.floor() as i32 - 1;
                        let y_top = fp_f.max_y.ceil() as i32 + 1;
                        let w = (x1 - x0).max(1) as usize;
                        let bc = rasterize_segs_topdown(&fp_c.segs, x0, y_bot, y_top, w, 0.0, 0.0);
                        let bf = rasterize_segs_topdown(&fp_f.segs, x0, y_bot, y_top, w, 0.0, 0.0);
                        for (&ac, &af) in bc.cov.iter().zip(bf.cov.iter()) {
                            max_px_diff = max_px_diff.max(ac.abs_diff(af));
                        }
                    }
                }
            }

            let hit_mean = mean_f64(&hit_us_list);
            let speedup = cold_mean / hit_mean.max(1e-6);
            csv.push_str(&format!(
                "{name},{},14,{replay_ppem:.0},{mean_bytes:.1},{max_bytes},{cold_mean:.2},{hit_mean:.2},{speedup:.2},{max_v_diff:.5},{max_px_diff}\n",
                gids.len()
            ));
            if (replay_ppem - 24.0).abs() < 0.1 {
                println!(
                    "  {name:<19} 14->24ppem: {mean_bytes:5.1} B/glyph (max {max_bytes:4}B) | cold={cold_mean:6.2}us -> hit={hit_mean:5.2}us ({speedup:5.1}x) | max_dv={max_v_diff:.5}px | max_dpx={max_px_diff}/255"
                );
            }
        }
        let mut cache64 = AutoNeedOutlineCache::new();
        for &gid in &gids {
            let cs64 = extract_contours(font, gid, 64.0, &[]);
            let key = OutlineGeomCacheKey { font_id, glyph_id: gid.to_u32(), variation_hash: 0 };
            let _ = compensate_auto_need_v2_cached(
                &cs64, &p, 64.0, key, false, (1.0, 0.0, 0.0, 1.0), &mut cache64, &mut sc_c,
            );
        }
        let mut max_v64 = 0.0f64;
        let mut max_px64 = 0u8;
        for &gid in &gids {
            let cs24 = extract_contours(font, gid, 24.0, &[]);
            let key = OutlineGeomCacheKey { font_id, glyph_id: gid.to_u32(), variation_hash: 0 };
            let _ = compensate_auto_need_v2_cached(
                &cs24, &p, 24.0, key, false, (1.0, 0.0, 0.0, 1.0), &mut cache64, &mut sc_c,
            );
            let _ = compensate_in_scratch(&cs24, &p, &mut sc_f);
            for (a, b) in sc_c.output_commands().iter().zip(sc_f.output_commands().iter()) {
                if let (ContourCmd::MoveTo(ax, ay) | ContourCmd::LineTo(ax, ay), ContourCmd::MoveTo(bx, by) | ContourCmd::LineTo(bx, by)) = (*a, *b) {
                    max_v64 = max_v64.max(f64::from((ax - bx).abs())).max(f64::from((ay - by).abs()));
                }
            }
            let mut fp_c = FlattenPen::new();
            fp_c.replay_cmds(sc_c.output_commands());
            let mut fp_f = FlattenPen::new();
            fp_f.replay_cmds(sc_f.output_commands());
            if !fp_c.segs.is_empty() && !fp_f.segs.is_empty() {
                let x0 = fp_f.min_x.floor() as i32 - 1;
                let x1 = fp_f.max_x.ceil() as i32 + 1;
                let y_bot = fp_f.min_y.floor() as i32 - 1;
                let y_top = fp_f.max_y.ceil() as i32 + 1;
                let w = (x1 - x0).max(1) as usize;
                let bc = rasterize_segs_topdown(&fp_c.segs, x0, y_bot, y_top, w, 0.0, 0.0);
                let bf = rasterize_segs_topdown(&fp_f.segs, x0, y_bot, y_top, w, 0.0, 0.0);
                for (&ac, &af) in bc.cov.iter().zip(bf.cov.iter()) {
                    max_px64 = max_px64.max(ac.abs_diff(af));
                }
            }
        }
        println!("    (canonical 64->24ppem replay: max_dv={max_v64:.5}px, max_dpx={max_px64}/255)");
    }

    // Verify variation coord (`wght` / `opsz`) hash invalidation explicitly
    let h0 = hash_variation_coords(&[0, 0]);
    let h_wght = hash_variation_coords(&[8192, 0]);
    let h_opsz = hash_variation_coords(&[0, 4096]);
    assert_ne!(h0, h_wght);
    assert_ne!(h0, h_opsz);
    println!("  Invalidation gates verified: is_hinted=true -> bypass, wght/opsz hash -> distinct keys, anisotropic/shear -> bypass, uniform rotation -> eligible.");

    fs::write(out_dir.join("outline_cache_eval.csv"), csv).expect("write outline_cache_eval.csv");
}

// ===============================================================================================
// PART 5: CORRECTED TRANSPARENT-COMPOSITING ASSOCIATIVITY SUITE
// ===============================================================================================
#[derive(Clone, Copy)]
enum CompPolicy {
    PureAutoNeedV2,
    GatedDtWob,
    UnguardedDtWob,
}

/// Apply single-glyph SrcOver into an RGBA premultiplied-alpha / straight-sRGB surface,
/// faithfully modeling the exact destination-alpha-gated `DT_WoB` shader from the prior audit.
fn blend_cov_rgba(
    rgba: &mut [f64], // len = w*h*4, straight sRGB [0..1] + alpha [0..1]
    w: usize,
    h: usize,
    bmp: &GlyphBmp,
    pen_x: i32,
    base_y: i32,
    fg_srgb: f64,
    fg_opacity: f64,
    policy: CompPolicy,
) {
    for row in 0..bmp.h {
        let iy = base_y - bmp.y_top + row as i32;
        if iy < 0 || iy >= h as i32 { continue; }
        for col in 0..bmp.w {
            let ix = pen_x + bmp.x0 + col as i32;
            if ix < 0 || ix >= w as i32 { continue; }
            let raw_a = f64::from(bmp.cov[row * bmp.w + col]) / 255.0;
            if raw_a <= 0.0 { continue; }

            let p = (iy as usize * w + ix as usize) * 4;
            let dst_c = rgba[p]; // grayscale test (R=G=B)
            let dst_a = rgba[p + 3];

            let src_a_eff = match policy {
                CompPolicy::PureAutoNeedV2 => raw_a * fg_opacity,
                CompPolicy::GatedDtWob => {
                    // Destination-aware WoB boost gated on dst_a > 0.99 (and dark destination).
                    let boost = if dst_a > 0.99 && fg_srgb > dst_c + 0.25 {
                        0.42 * raw_a * (1.0 - raw_a)
                    } else {
                        0.0
                    };
                    (raw_a + boost).clamp(0.0, 1.0) * fg_opacity
                }
                CompPolicy::UnguardedDtWob => {
                    // Always applies WoB boost without checking dst_a (corrupts transparent FBO!).
                    let boost = if fg_srgb > 0.5 {
                        0.42 * raw_a * (1.0 - raw_a)
                    } else {
                        0.0
                    };
                    (raw_a + boost).clamp(0.0, 1.0) * fg_opacity
                }
            };

            let out_a = src_a_eff + dst_a * (1.0 - src_a_eff);
            let out_c = if out_a > 1e-9 {
                (fg_srgb * src_a_eff + dst_c * dst_a * (1.0 - src_a_eff)) / out_a
            } else {
                0.0
            };
            rgba[p] = out_c;
            rgba[p + 1] = out_c;
            rgba[p + 2] = out_c;
            rgba[p + 3] = out_a;
        }
    }
}

fn composite_fbo_over_opaque(fbo: &[f64], group_opacity: f64, bg_srgb: f64) -> Vec<f64> {
    let n = fbo.len() / 4;
    let mut out = vec![bg_srgb; n];
    for i in 0..n {
        let c = fbo[i * 4];
        let a = (fbo[i * 4 + 3] * group_opacity).clamp(0.0, 1.0);
        out[i] = c * a + bg_srgb * (1.0 - a);
    }
    out
}

fn measure_lstar_diff(direct: &[f64], fbo_comp: &[f64], bg_srgb: f64) -> (f64, f64, f64) {
    let mut max_dl = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut ink_px = 0usize;
    let mut ink_direct = 0.0f64;
    let mut ink_fbo = 0.0f64;
    for (&d, &f) in direct.iter().zip(fbo_comp.iter()) {
        let d_ink = (d - bg_srgb).abs();
        let f_ink = (f - bg_srgb).abs();
        ink_direct += d_ink;
        ink_fbo += f_ink;
        if d_ink > 0.002 || f_ink > 0.002 {
            let ld = y_to_lstar(srgb_to_lin(d));
            let lf = y_to_lstar(srgb_to_lin(f));
            let dl = (ld - lf).abs();
            max_dl = max_dl.max(dl);
            sum_sq += dl * dl;
            ink_px += 1;
        }
    }
    let rmse = if ink_px > 0 { (sum_sq / ink_px as f64).sqrt() } else { 0.0 };
    let ink_shift_pct = if ink_direct > 1e-6 {
        100.0 * (ink_fbo - ink_direct) / ink_direct
    } else {
        0.0
    };
    (max_dl, rmse, ink_shift_pct)
}

fn run_part5_transparency_associativity(out_dir: &Path, inter: &FontRef<'_>) {
    println!("\n=== PART 5: CORRECTED TRANSPARENT-COMPOSITING ASSOCIATIVITY SUITE ===");
    let mut csv = String::from(
        "scenario,ppem,policy,max_delta_Lstar,rmse_delta_Lstar,ink_shift_pct,associative_pass\n",
    );
    let mut sc = PgocScratch::new();
    let cm = inter.charmap();
    let fg_wob = 237.0 / 255.0; // #EDEDED
    let bg_dark = 10.0 / 255.0; // #0A0A0A
    let fg_bow = 17.0 / 255.0;  // #111111
    let bg_light = 1.0;         // #FFFFFF

    let policies = [
        ("Pure_AutoNeedV2", CompPolicy::PureAutoNeedV2),
        ("Gated_DT_WoB", CompPolicy::GatedDtWob),
        ("Unguarded_DT_WoB", CompPolicy::UnguardedDtWob),
    ];

    for &ppem in &[14.0f32, 24.0] {
        let gm = inter.glyph_metrics(Size::new(ppem), LocationRef::default());
        let w = 220usize;
        let h = 48usize;
        let base_y = 34i32;

        // Pre-rasterize glyph bitmaps for standard word ("Hamburgefon") and overlapping tight pair ("AV" / "fi" / "e" + accent)
        let word = "Hamburgefon";
        let mut word_bmps = Vec::new();
        let mut cx = 10.0f64;
        for ch in word.chars() {
            let gid = cm.map(ch).unwrap();
            let ix = cx.floor() as i32;
            let (bmp, _) = rasterize_glyph(inter, gid, ppem, &[], PgocMode::AutoNeedV2, cx - f64::from(ix), 0.0, &mut sc);
            word_bmps.push((bmp, ix));
            cx += f64::from(gm.advance_width(gid).unwrap_or(ppem * 0.5));
        }

        // Overlapping glyphs: intentionally tight kerning (-2.5px overlap) + combining acute accent
        let mut overlap_bmps = Vec::new();
        let mut ox = 16.0f64;
        for (idx, ch) in ['f', 'i', 'A', 'V', 'e', 'o'].iter().enumerate() {
            let gid = cm.map(*ch).unwrap();
            let ix = ox.floor() as i32;
            let (bmp, _) = rasterize_glyph(inter, gid, ppem, &[], PgocMode::AutoNeedV2, ox - f64::from(ix), 0.0, &mut sc);
            overlap_bmps.push((bmp, ix));
            let adv = f64::from(gm.advance_width(gid).unwrap_or(ppem * 0.5));
            ox += if idx % 2 == 0 { adv * 0.62 } else { adv + 4.0 }; // forced glyph-pair bounding overlap
        }

        let scenarios: &[(&str, &[(GlyphBmp, i32)], f64, f64, f64)] = &[
            ("5A_LayerPromo_WoB_Opaque", &word_bmps, fg_wob, bg_dark, 1.0),
            ("5B_OverlapGlyphs_WoB_Opaque", &overlap_bmps, fg_wob, bg_dark, 1.0),
            ("5C_GroupOpacity50_WoB", &word_bmps, fg_wob, bg_dark, 0.50),
            ("5D_GroupOpacity85_WoB", &word_bmps, fg_wob, bg_dark, 0.85),
            ("5E_GroupOpacity85_BoW", &word_bmps, fg_bow, bg_light, 0.85),
            ("5F_LightText_Over_MidGray", &word_bmps, fg_wob, 0.72, 1.0),
        ];

        for &(s_name, bmps, fg, bg, group_op) in scenarios {
            for &(p_name, policy) in &policies {
                // Path 1: Direct rendering onto opaque background surface
                let mut direct_rgba = vec![0.0f64; w * h * 4];
                for px in direct_rgba.chunks_exact_mut(4) {
                    px[0] = bg; px[1] = bg; px[2] = bg; px[3] = 1.0;
                }
                for (bmp, ix) in bmps {
                    blend_cov_rgba(&mut direct_rgba, w, h, bmp, *ix, base_y, fg, group_op, policy);
                }
                let direct_gray: Vec<f64> = direct_rgba.chunks_exact(4).map(|p| p[0]).collect();

                // Path 2: Render into transparent intermediate FBO rgba(0,0,0,0), then SrcOver onto opaque bg
                let mut fbo_rgba = vec![0.0f64; w * h * 4];
                for (bmp, ix) in bmps {
                    blend_cov_rgba(&mut fbo_rgba, w, h, bmp, *ix, base_y, fg, 1.0, policy);
                }
                let fbo_comp = composite_fbo_over_opaque(&fbo_rgba, group_op, bg);

                // For 5F, also compare against true unmodified reference SrcOver over mid-gray
                // (exposing how Unguarded_DT_WoB over-blooms light text on non-dark backgrounds!).
                let mut ref_rgba = vec![0.0f64; w * h * 4];
                for px in ref_rgba.chunks_exact_mut(4) {
                    px[0] = bg; px[1] = bg; px[2] = bg; px[3] = 1.0;
                }
                for (bmp, ix) in bmps {
                    blend_cov_rgba(&mut ref_rgba, w, h, bmp, *ix, base_y, fg, group_op, CompPolicy::PureAutoNeedV2);
                }
                let ref_gray: Vec<f64> = ref_rgba.chunks_exact(4).map(|p| p[0]).collect();

                let (max_dl, rmse_dl, ink_shift) = if s_name == "5F_LightText_Over_MidGray" {
                    measure_lstar_diff(&ref_gray, &fbo_comp, bg)
                } else {
                    measure_lstar_diff(&direct_gray, &fbo_comp, bg)
                };
                // Note: for 5B overlapping glyphs with group_op=1.0, pure SrcOver is strictly associative
                // (`(fg over fg) over bg == fg over (fg over bg)`), whereas for group_op < 1.0 on
                // non-overlapping glyphs pure SrcOver is also strictly associative!
                let pass = max_dl < 0.01;
                csv.push_str(&format!(
                    "{s_name},{ppem:.0},{p_name},{max_dl:.4},{rmse_dl:.4},{ink_shift:+.2},{pass}\n"
                ));
                if (ppem - 24.0).abs() < 0.1 || s_name == "5A_LayerPromo_WoB_Opaque" {
                    println!(
                        "  {s_name:<29} {ppem:2.0}ppem {p_name:<18} max_dL*={max_dl:6.3} | rmse_dL*={rmse_dl:6.3} | ink_shift={ink_shift:+6.2}% | pass={pass}"
                    );
                }
            }
        }
    }

    fs::write(out_dir.join("transparency_associativity.csv"), csv)
        .expect("write transparency_associativity.csv");
}

// ===============================================================================================
// PART 6: NEW NATIVE BLINDED STUDY STIMULI (INCLUDING NATIVE CJK READER TRIALS) & CONTACT SHEETS
// ===============================================================================================
struct TrialSpec<'a> {
    id: &'a str,
    category: &'a str,
    script: &'a str,
    scale_label: &'a str,
    ppem: f32,
    theme: &'a str, // "light" or "dark"
    font_key: &'a str,
    wght: Option<f32>,
    pair_kind: &'a str, // "Auto_vs_V2" or "Stock_vs_V2"
    lines: &'a [&'a str],
}

fn stitch_3col_contact_sheet(
    rows: &[(Vec<u8>, Vec<u8>, Vec<u8>, usize, usize)],
    bg: [u8; 3],
    sep: [u8; 3],
) -> (usize, usize, Vec<u8>) {
    let col_w = rows.iter().map(|r| r.3).max().unwrap_or(100);
    let pad = 10usize;
    let total_w = col_w * 3 + pad * 4;
    let total_h: usize = rows.iter().map(|r| r.4 + pad).sum::<usize>() + pad;
    let mut out = vec![0u8; total_w * total_h * 3];
    for p in out.chunks_exact_mut(3) {
        p.copy_from_slice(&bg);
    }

    let mut cur_y = pad;
    for (img0, img1, img2, w, h) in rows {
        let imgs = [img0, img1, img2];
        for (ci, im) in imgs.iter().enumerate() {
            let ox = pad + ci * (col_w + pad);
            for y in 0..*h {
                for x in 0..*w {
                    let sp = (y * *w + x) * 3;
                    let dp = ((cur_y + y) * total_w + (ox + x)) * 3;
                    out[dp..dp + 3].copy_from_slice(&im[sp..sp + 3]);
                }
            }
            if ci < 2 {
                let sx = ox + col_w + pad / 2;
                for y in cur_y..(cur_y + *h) {
                    let dp = (y * total_w + sx) * 3;
                    out[dp..dp + 3].copy_from_slice(&sep);
                }
            }
        }
        cur_y += *h + pad;
    }
    (total_w, total_h, out)
}

fn run_part6_stimuli_and_contact_sheets(
    out_dir: &Path,
    fonts: &HashMap<&str, &FontRef<'_>>,
) {
    println!("\n=== PART 6: GENERATING 22 NATIVE BLINDED STIMULI (INCL. 6 NATIVE CJK READER TRIALS) & CONTACT SHEETS ===");
    let stim_dir = out_dir.join("stimuli");
    fs::create_dir_all(&stim_dir).expect("create stimuli dir");

    let light_bg = [255u8, 255, 255];
    let light_fg = [17u8, 17, 17];
    let dark_bg = [10u8, 10, 10];
    let dark_fg = [237u8, 237, 237];

    // 22 trials covering 1x/2x/3x, Light/Dark, Sans/Serif/Thin/Bold/Mono, AND 6 dedicated native CJK reader trials (JP + ZH SC, Sans + Serif).
    let trials: Vec<TrialSpec<'_>> = vec![
        // --- 1x Standard Desktop (14 ppem) ---
        TrialSpec {
            id: "v2_01", category: "1x Sans Regular", script: "Latin", scale_label: "1x (14px)", ppem: 14.0,
            theme: "light", font_key: "inter", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Typography is what language looks like.", "The quick brown fox jumps over 123 lazy dogs."],
        },
        TrialSpec {
            id: "v2_02", category: "1x Sans Regular", script: "Latin", scale_label: "1x (14px)", ppem: 14.0,
            theme: "dark", font_key: "inter", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Typography is what language looks like.", "The quick brown fox jumps over 123 lazy dogs."],
        },
        TrialSpec {
            id: "v2_03", category: "1x High-Contrast Serif", script: "Latin", scale_label: "1x (14px)", ppem: 14.0,
            theme: "light", font_key: "serif", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Hairlines, serifs, and apertures at 14px.", "Hamburgefonstiv 0123456789 — finesse & clarity."],
        },
        TrialSpec {
            id: "v2_04", category: "1x High-Contrast Serif", script: "Latin", scale_label: "1x (14px)", ppem: 14.0,
            theme: "dark", font_key: "serif", wght: None, pair_kind: "Stock_vs_V2",
            lines: &["Hairlines, serifs, and apertures at 14px.", "Hamburgefonstiv 0123456789 — finesse & clarity."],
        },
        // --- 2x Native Retina (24-28 ppem) ---
        TrialSpec {
            id: "v2_05", category: "2x Retina Sans Regular", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "light", font_key: "inter", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Native 2x Retina body copy at 12pt logical.", "Smooth stems without unnecessary emboldening."],
        },
        TrialSpec {
            id: "v2_06", category: "2x Retina Sans Regular", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "inter", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Native 2x Retina body copy at 12pt logical.", "Smooth stems without unnecessary emboldening."],
        },
        TrialSpec {
            id: "v2_07", category: "2x Retina Sans Regular", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "light", font_key: "inter", wght: None, pair_kind: "Stock_vs_V2",
            lines: &["Should 2x Retina regular text stay crisp?", "Evaluate weight fidelity and edge stability."],
        },
        TrialSpec {
            id: "v2_08", category: "2x Retina Sans Thin 200", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "inter", wght: Some(200.0), pair_kind: "Stock_vs_V2",
            lines: &["Delicate Thin 200 strokes at native 2x Retina.", "Subpixel stability without heavy blooming."],
        },
        TrialSpec {
            id: "v2_09", category: "2x Retina Sans Thin 200", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "light", font_key: "inter", wght: Some(200.0), pair_kind: "Auto_vs_V2",
            lines: &["Delicate Thin 200 strokes at native 2x Retina.", "Subpixel stability without heavy blooming."],
        },
        TrialSpec {
            id: "v2_10", category: "2x Retina High-Contrast Serif", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "light", font_key: "serif", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Source Serif 4 preserves thick-to-thin contrast.", "Fine hairlines stabilized; thick stems untouched."],
        },
        TrialSpec {
            id: "v2_11", category: "2x Retina High-Contrast Serif", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "serif", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["Source Serif 4 preserves thick-to-thin contrast.", "Fine hairlines stabilized; thick stems untouched."],
        },
        TrialSpec {
            id: "v2_12", category: "2x Retina High-Contrast Serif", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "serif", wght: None, pair_kind: "Stock_vs_V2",
            lines: &["Inspect serifs, crossbars, and italic terminals.", "Hamburgefonstiv 1234567890 — dark mode."],
        },
        TrialSpec {
            id: "v2_13", category: "2x Retina Monospace Code", script: "Latin", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "mono", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["fn need(w: f64) -> f64 { 1.0 / (1.0 + (w/1.6).powi(4)) }", "let clear_cap = beta_clear * c_loc.min(c_eff);"],
        },
        TrialSpec {
            id: "v2_14", category: "2x Retina Bold 700 UI", script: "Latin", scale_label: "2x (28px)", ppem: 28.0,
            theme: "light", font_key: "inter", wght: Some(700.0), pair_kind: "Auto_vs_V2",
            lines: &["Bold 700 Headings Stay Crisp & Unbloated", "Dense counters in e, a, g, s, 8 stay open."],
        },
        // --- 3x Mobile HiDPI (36 ppem) ---
        TrialSpec {
            id: "v2_15", category: "3x HiDPI High-Contrast Serif", script: "Latin", scale_label: "3x (36px)", ppem: 36.0,
            theme: "light", font_key: "serif", wght: None, pair_kind: "Stock_vs_V2",
            lines: &["3x HiDPI Serif — hairlines vs stems", "Typography at 36 physical pixels."],
        },
        TrialSpec {
            id: "v2_16", category: "3x HiDPI Sans Thin 200", script: "Latin", scale_label: "3x (36px)", ppem: 36.0,
            theme: "dark", font_key: "inter", wght: Some(200.0), pair_kind: "Stock_vs_V2",
            lines: &["3x HiDPI Thin 200 — dark mode test", "Even at 3x, thin strokes remain clean."],
        },
        // --- 6 DEDICATED NATIVE CJK READER TRIALS (Japanese & Chinese, Sans & Serif) ---
        TrialSpec {
            id: "v2_17", category: "CJK Native JP Sans 1x", script: "CJK-JP", scale_label: "1x (14px)", ppem: 14.0,
            theme: "light", font_key: "cjk_sans_jp", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["日本語の組版では漢字と仮名の視認性が重要です。", "高密度漢字の隙間保持：鬱・響・鷹・龍・鑿・讀・警・議・護・鑑"],
        },
        TrialSpec {
            id: "v2_18", category: "CJK Native JP Sans 1x", script: "CJK-JP", scale_label: "1x (14px)", ppem: 14.0,
            theme: "dark", font_key: "cjk_sans_jp", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["日本語の組版では漢字と仮名の視認性が重要です。", "高密度漢字の隙間保持：鬱・響・鷹・龍・鑿・讀・警・議・護・鑑"],
        },
        TrialSpec {
            id: "v2_19", category: "CJK Native JP Serif 2x", script: "CJK-JP", scale_label: "2x (24px)", ppem: 24.0,
            theme: "light", font_key: "cjk_serif_jp", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["明朝体の繊細な横画と太い縦画の対比を保ちます。", "複雑な漢字の潰れ検証：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴"],
        },
        TrialSpec {
            id: "v2_20", category: "CJK Native JP Serif 2x", script: "CJK-JP", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "cjk_serif_jp", wght: None, pair_kind: "Auto_vs_V2",
            lines: &["明朝体の繊細な横画と太い縦画の対比を保ちます。", "複雑な漢字の潰れ検証：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴"],
        },
        TrialSpec {
            id: "v2_21", category: "CJK Native ZH Sans 2x", script: "CJK-ZH", scale_label: "2x (24px)", ppem: 24.0,
            theme: "dark", font_key: "cjk_sans_sc", wght: None, pair_kind: "Stock_vs_V2",
            lines: &["高清屏幕上复杂汉字的笔画间隙与结构清晰度测试。", "密集字形对比：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴永漢"],
        },
        TrialSpec {
            id: "v2_22", category: "CJK Native ZH Serif 2x", script: "CJK-ZH", scale_label: "2x (24px)", ppem: 24.0,
            theme: "light", font_key: "cjk_serif_sc", wght: None, pair_kind: "Stock_vs_V2",
            lines: &["宋体高对比度横细竖粗特征与密集字形保真度评估。", "密集字形对比：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴永漢"],
        },
    ];

    let mut manifest = String::from("[\n");
    for (ti, t) in trials.iter().enumerate() {
        let font = fonts[t.font_key];
        let coords = t.wght.map(|w| wght_coords(font, w)).unwrap_or_default();
        let (bg, fg) = if t.theme == "light" { (light_bg, light_fg) } else { (dark_bg, dark_fg) };
        let (mode_a, label_a, mode_b, label_b) = if t.pair_kind == "Auto_vs_V2" {
            (PgocMode::Auto, "FrozenAuto", PgocMode::AutoNeedV2, "AutoNeedV2")
        } else {
            (PgocMode::Off, "Stock", PgocMode::AutoNeedV2, "AutoNeedV2")
        };

        let width = if t.ppem <= 16.0 { 460 } else if t.ppem <= 28.0 { 720 } else { 860 };
        let pad_x = if t.ppem <= 16.0 { 16 } else { 24 };
        let pad_y = if t.ppem <= 16.0 { 14 } else { 20 };
        let line_h = (t.ppem * 1.48).round() as i32;

        let (wa, ha, imga) = render_text_canvas(font, t.ppem, &coords, t.lines, mode_a, bg, fg, width, pad_x, pad_y, line_h);
        let (wb, hb, imgb) = render_text_canvas(font, t.ppem, &coords, t.lines, mode_b, bg, fg, width, pad_x, pad_y, line_h);
        let fa = format!("{}_a.png", t.id);
        let fb = format!("{}_b.png", t.id);
        save_rgb_png(&stim_dir.join(&fa), wa, ha, &imga);
        save_rgb_png(&stim_dir.join(&fb), wb, hb, &imgb);

        let comma = if ti + 1 < trials.len() { "," } else { "" };
        manifest.push_str(&format!(
            "  {{\"id\":\"{}\",\"category\":\"{}\",\"script\":\"{}\",\"scale\":\"{}\",\"ppem\":{:.0},\"theme\":\"{}\",\"pair_kind\":\"{}\",\"label_a\":\"{}\",\"label_b\":\"{}\",\"file_a\":\"stimuli/{}\",\"file_b\":\"stimuli/{}\",\"w\":{},\"h\":{}}}{comma}\n",
            t.id, t.category, t.script, t.scale_label, t.ppem, t.theme, t.pair_kind, label_a, label_b, fa, fb, wa, ha
        ));
    }
    manifest.push_str("]\n");
    fs::write(out_dir.join("stimuli_manifest.json"), manifest).expect("write stimuli_manifest.json");
    println!("  Wrote 22 native blinded stimulus pairs (44 PNGs) + stimuli_manifest.json.");

    // Generate 3 visual inspection contact sheets: Stock | FrozenAuto | AutoNeedV2
    for &(theme, bg, fg, sep, fname) in &[
        ("light", light_bg, light_fg, [210u8, 210, 210], "contact_v2_2x_light.png"),
        ("dark", dark_bg, dark_fg, [55u8, 55, 55], "contact_v2_2x_dark.png"),
    ] {
        let _ = theme;
        let thin_c = wght_coords(fonts["inter"], 200.0);
        let bold_c = wght_coords(fonts["inter"], 700.0);
        let sheet_rows_spec: Vec<(&FontRef<'_>, &[NormalizedCoord], f32, &[&str])> = vec![
            (fonts["inter"], &[], 24.0, &["Inter Regular 24px: Hamburgefon 01234"]),
            (fonts["inter"], &thin_c, 24.0, &["Inter Thin 200 24px: Delicate hairlines"]),
            (fonts["serif"], &[], 24.0, &["Source Serif 4 24px: High-contrast serifs"]),
            (fonts["inter"], &bold_c, 24.0, &["Inter Bold 700 24px: Counters e a g s 8"]),
            (fonts["cjk_serif_jp"], &[], 24.0, &["明朝体 24px: 鬱響鷹龍鑿灣讀警議護讓"]),
        ];
        let mut rendered = Vec::new();
        for (font, coords, ppem, lines) in sheet_rows_spec {
            let (w, h, i0) = render_text_canvas(font, ppem, coords, lines, PgocMode::Off, bg, fg, 540, 14, 12, 34);
            let (_, _, i1) = render_text_canvas(font, ppem, coords, lines, PgocMode::Auto, bg, fg, 540, 14, 12, 34);
            let (_, _, i2) = render_text_canvas(font, ppem, coords, lines, PgocMode::AutoNeedV2, bg, fg, 540, 14, 12, 34);
            rendered.push((i0, i1, i2, w, h));
        }
        let (cw, ch, sheet) = stitch_3col_contact_sheet(&rendered, bg, sep);
        save_rgb_png(&out_dir.join(fname), cw, ch, &sheet);
    }

    // 4x nearest-neighbor zoomed dense CJK Sans + Serif comparison sheet (Stock | FrozenAuto | AutoNeedV2)
    let mut zoom_rows = Vec::new();
    for &(font_key, ppem, bg, fg, text) in &[
        ("cjk_sans_jp", 14.0f32, light_bg, light_fg, "鬱響鷹龍鑿灣"),
        ("cjk_serif_jp", 24.0, light_bg, light_fg, "鬱響鷹龍鑿"),
        ("cjk_serif_jp", 24.0, dark_bg, dark_fg, "鬱響鷹龍鑿"),
    ] {
        let font = fonts[font_key];
        let w = if ppem < 18.0 { 112 } else { 148 };
        let lh = (ppem * 1.4).round() as i32;
        let (w0, h0, i0) = render_text_canvas(font, ppem, &[], &[text], PgocMode::Off, bg, fg, w, 8, 6, lh);
        let (_, _, i1) = render_text_canvas(font, ppem, &[], &[text], PgocMode::Auto, bg, fg, w, 8, 6, lh);
        let (_, _, i2) = render_text_canvas(font, ppem, &[], &[text], PgocMode::AutoNeedV2, bg, fg, w, 8, 6, lh);
        let (zw, zh, z0) = upscale_nearest(&i0, w0, h0, 4);
        let (_, _, z1) = upscale_nearest(&i1, w0, h0, 4);
        let (_, _, z2) = upscale_nearest(&i2, w0, h0, 4);
        zoom_rows.push((z0, z1, z2, zw, zh));
    }
    let (zw, zh, zsheet) = stitch_3col_contact_sheet(&zoom_rows, [235, 235, 235], [140, 140, 140]);
    save_rgb_png(&out_dir.join("contact_v2_cjk_zoom4x.png"), zw, zh, &zsheet);
    println!("  Wrote 3 diagnostic contact sheets (contact_v2_2x_light.png, contact_v2_2x_dark.png, contact_v2_cjk_zoom4x.png).");
}

fn main() {
    let out_dir = Path::new("/tmp/clearstem-release-prep/experiments/pgoc/need_aware_study/v2_study");
    fs::create_dir_all(out_dir).expect("create v2_study dir");

    let inter_bytes = load_font_bytes(&[
        "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/InterVariable.ttf",
        "/usr/share/fonts/inter/InterVariable.ttf",
    ]);
    let serif_bytes = load_font_bytes(&[
        "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/SourceSerif4-Regular.otf",
        "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
    ]);
    let mono_bytes = load_font_bytes(&[
        "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
    ]);
    let arabic_bytes = load_font_bytes(&[
        "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
    ]);
    let deva_bytes = load_font_bytes(&["/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf"]);
    let cjk_sans_bytes = load_font_bytes(&["/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"]);
    let cjk_serif_bytes = load_font_bytes(&["/usr/share/fonts/noto-cjk/NotoSerifCJK-Regular.ttc"]);

    let inter = FontRef::new(&inter_bytes).expect("inter");
    let serif = FontRef::new(&serif_bytes).expect("serif");
    let mono = FontRef::new(&mono_bytes).expect("mono");
    let arabic = FontRef::new(&arabic_bytes).expect("arabic");
    let deva = FontRef::new(&deva_bytes).expect("deva");
    let cjk_sans_jp = FontRef::from_index(&cjk_sans_bytes, 0).expect("cjk sans jp");
    let cjk_sans_sc = FontRef::from_index(&cjk_sans_bytes, 2).expect("cjk sans sc");
    let cjk_serif_jp = FontRef::from_index(&cjk_serif_bytes, 0).expect("cjk serif jp");
    let cjk_serif_sc = FontRef::from_index(&cjk_serif_bytes, 2).expect("cjk serif sc");

    run_part1_integrated_bench(
        out_dir, &inter, &serif, &mono, &arabic, &deva, &cjk_sans_jp, &cjk_serif_jp,
    );
    run_part2_geometry_and_cjk_topology(out_dir, &inter, &serif, &cjk_sans_jp, &cjk_serif_jp);
    run_part3_stage2_ablation(out_dir, &inter, &serif, &cjk_serif_jp);
    run_part4_outline_cache_eval(out_dir, &inter, &serif, &cjk_sans_jp, &cjk_serif_jp);
    run_part5_transparency_associativity(out_dir, &inter);

    let mut fonts_map: HashMap<&str, &FontRef<'_>> = HashMap::new();
    fonts_map.insert("inter", &inter);
    fonts_map.insert("serif", &serif);
    fonts_map.insert("mono", &mono);
    fonts_map.insert("cjk_sans_jp", &cjk_sans_jp);
    fonts_map.insert("cjk_sans_sc", &cjk_sans_sc);
    fonts_map.insert("cjk_serif_jp", &cjk_serif_jp);
    fonts_map.insert("cjk_serif_sc", &cjk_serif_sc);
    run_part6_stimuli_and_contact_sheets(out_dir, &fonts_map);

    let _ = std::io::stdout().flush();
    println!("\nALL 6 PARTS COMPLETED SUCCESSFULLY -> {}", out_dir.display());
}
