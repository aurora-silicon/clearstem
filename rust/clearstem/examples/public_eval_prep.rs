//! Public evaluation stimulus generator (17 neutral typography cells x 3 frozen modes = 51 PNGs
//! supporting 51 balanced 3-way Stock/UnifiedAuto/AutoNeedV2 pairs) PLUS read-only production
//! integration diagnostics:
//!   1. Phase-dependent 8x8 authority-grid mapping audit (ink-bbox vs continuous outline-bbox).
//!   2. Per-glyph dense CJK counter preservation & contour self-intersection audit.
//!
//! Strictly read-only against frozen `PgocMode::Auto` and `PgocMode::AutoNeedV2`.
//! Run:
//!   cargo run --release --example public_eval_prep --features skrifa

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use clearstem::darken::ContourCmd;
use clearstem::pgoc::{
    PgocMode, PgocParams, PgocPen, PgocScratch, compensate_in_scratch, polish_grayscale_bitmap,
};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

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

#[derive(Clone)]
struct GlyphBmp {
    x0: i32,
    y_top: i32,
    w: usize,
    h: usize,
    cov: Vec<u8>,
}

fn rasterize_segs_topdown(
    segs: &[Seg],
    x0: i32,
    y_bot: i32,
    y_top: i32,
    w: usize,
    dx: f64,
    dy: f64,
) -> GlyphBmp {
    let h = (y_top - y_bot).max(0) as usize;
    let mut cov = vec![0u8; w * h];
    let shifted: Vec<Seg> = if dx != 0.0 || dy != 0.0 {
        segs.iter()
            .map(|s| Seg { x0: s.x0 + dx, y0: s.y0 + dy, x1: s.x1 + dx, y1: s.y1 + dy })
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
) -> GlyphBmp {
    let outlines = font.outline_glyphs();
    let Some(og) = outlines.get(gid) else {
        return GlyphBmp { x0: 0, y_top: 0, w: 0, h: 0, cov: Vec::new() };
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
        return GlyphBmp { x0: 0, y_top: 0, w: 0, h: 0, cov: Vec::new() };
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
    bmp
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
                let bmp = rasterize_glyph(font, gid, ppem, coords, mode, frac_x, 0.0, &mut scratch);
                composite_srgb_rgb(&mut img, width, height, &bmp, ix, base_y, fg);
            }
            cursor_x += adv;
        }
        let max_x = (width as i32 - pad_x + 4) as f64;
        if cursor_x > max_x {
            panic!(
                "Line overflow: cursor_x={cursor_x:.1} > max_x={max_x:.1} (width={width}, ppem={ppem}) on line: {line:?}"
            );
        }
    }
    (width, height, img)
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
    font.axes().location([(Tag::new(b"wght"), wght)]).coords().to_vec()
}

fn extract_contours(
    font: &FontRef<'_>,
    gid: GlyphId,
    ppem: f32,
    coords: &[NormalizedCoord],
) -> Vec<Vec<ContourCmd>> {
    let Some(og) = font.outline_glyphs().get(gid) else {
        return Vec::new();
    };
    let mut pen = VecContourPen::new();
    let _ = og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(coords)), &mut pen);
    pen.finish()
}

// ===============================================================================================
// PART A: GENERATE 17 NEUTRAL TYPOGRAPHY CELLS x 3 FROZEN MODES (51 PNGs -> 51 3-WAY PAIRS)
// ===============================================================================================
struct CellSpec<'a> {
    id: &'a str,
    label: &'a str,
    language: &'a str,  // "Latin", "Japanese", "Chinese"
    typeface: &'a str,  // "Sans", "Serif", "Thin", "Mono"
    font_name: &'a str,
    scale_bucket: &'a str, // "1x", "2x", "3x"
    ppem: f32,
    theme: &'a str,     // "light", "dark"
    font_key: &'a str,
    wght: Option<f32>,
    width: usize,
    lines: &'a [&'a str],
}

fn generate_public_stimuli(out_dir: &Path, fonts: &HashMap<&str, &FontRef<'_>>) {
    println!("=== PART A: GENERATING 17 NEUTRAL 3-WAY CELLS (51 PNGs, FROZEN MODES ONLY) ===");
    let stim_dir = out_dir.join("stimuli");
    fs::create_dir_all(&stim_dir).expect("create stimuli dir");

    let light_bg = [255u8, 255, 255];
    let light_fg = [17u8, 17, 17];
    let dark_bg = [10u8, 10, 10];
    let dark_fg = [237u8, 237, 237];

    // 100% neutral editorial / UI / code / Japanese / Chinese copy — ZERO mention of rendering or Clearstem!
    let cells: Vec<CellSpec<'_>> = vec![
        // --- LATIN (10 cells -> 30 balanced 3-way pairs) ---
        CellSpec {
            id: "lat_sans_1x_light", label: "Sans Regular · 1× (14px) · Light",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "inter", wght: None, width: 470,
            lines: &[
                "The evening ferry crossed the harbor before dusk.",
                "Ticket #4829 · Gate B12 · Departing at 18:45 local time.",
            ],
        },
        CellSpec {
            id: "lat_sans_1x_dark", label: "Sans Regular · 1× (14px) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "inter", wght: None, width: 470,
            lines: &[
                "The evening ferry crossed the harbor before dusk.",
                "Ticket #4829 · Gate B12 · Departing at 18:45 local time.",
            ],
        },
        CellSpec {
            id: "lat_sans_2x_light", label: "Sans Regular · 2× (24px) · Light",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "inter", wght: None, width: 720,
            lines: &[
                "Rain tapped softly against the observatory windows.",
                "Archive 1984–2026 · Volumes 12, 18, and 45 catalogued.",
            ],
        },
        CellSpec {
            id: "lat_sans_2x_dark", label: "Sans Regular · 2× (24px) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "inter", wght: None, width: 720,
            lines: &[
                "Rain tapped softly against the observatory windows.",
                "Archive 1984–2026 · Volumes 12, 18, and 45 catalogued.",
            ],
        },
        CellSpec {
            id: "lat_thin_2x_dark", label: "Sans Thin 200 · 2× (24px) · Dark",
            language: "Latin", typeface: "Thin", font_name: "Inter Thin 200", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "inter", wght: Some(200.0), width: 720,
            lines: &[
                "Quiet morning light moved across the studio floor.",
                "Exhibition opening Friday · Gallery North, Room 8.",
            ],
        },
        CellSpec {
            id: "lat_serif_1x_light", label: "Editorial Serif · 1× (14px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "serif", wght: None, width: 470,
            lines: &[
                "Maps of the archipelago were engraved in copperplate.",
                "Chapter IV — Notes on coastal tides and trade winds, 1892.",
            ],
        },
        CellSpec {
            id: "lat_serif_2x_light", label: "Editorial Serif · 2× (24px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "serif", wght: None, width: 720,
            lines: &[
                "Maps of the archipelago were engraved in copperplate.",
                "Chapter IV — Notes on coastal tides and trade winds.",
            ],
        },
        CellSpec {
            id: "lat_serif_2x_dark", label: "Editorial Serif · 2× (24px) · Dark",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "serif", wght: None, width: 720,
            lines: &[
                "Maps of the archipelago were engraved in copperplate.",
                "Chapter IV — Notes on coastal tides and trade winds.",
            ],
        },
        CellSpec {
            id: "lat_mono_2x_dark", label: "Monospace Code · 2× (24px) · Dark",
            language: "Latin", typeface: "Mono", font_name: "Noto Sans Mono", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "mono", wght: None, width: 740,
            lines: &[
                "fn parse_port(s: &str) -> Option<u16> {",
                "  s.trim().parse().ok() // range 1..65535",
            ],
        },
        CellSpec {
            id: "lat_serif_3x_light", label: "Editorial Serif · 3× (36px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "3x", ppem: 36.0, theme: "light",
            font_key: "serif", wght: None, width: 860,
            lines: &[
                "Autumn leaves gathered along the stone wall.",
                "Botanical Specimens · Plate 19 & Index",
            ],
        },
        // --- JAPANESE (4 cells -> 12 balanced 3-way pairs) ---
        CellSpec {
            id: "jp_sans_1x_light", label: "日本語ゴシック · 1× (14px) · Light",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_sans_jp", wght: None, width: 470,
            lines: &[
                "朝の光が静かな図書館の机に差し込んでいます。",
                "旧蔵書目録：鬱蒼・響宴・鷹匠・龍脈・鑿岩・鑑定・鶴舞",
            ],
        },
        CellSpec {
            id: "jp_sans_1x_dark", label: "日本語ゴシック · 1× (14px) · Dark",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "cjk_sans_jp", wght: None, width: 470,
            lines: &[
                "朝の光が静かな図書館の机に差し込んでいます。",
                "旧蔵書目録：鬱蒼・響宴・鷹匠・龍脈・鑿岩・鑑定・鶴舞",
            ],
        },
        CellSpec {
            id: "jp_serif_2x_light", label: "日本語明朝体 · 2× (24px) · Light",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_serif_jp", wght: None, width: 720,
            lines: &[
                "古都の石畳に降る雨音が遠くの鐘と重なる。",
                "古典集成：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        CellSpec {
            id: "jp_serif_2x_dark", label: "日本語明朝体 · 2× (24px) · Dark",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "cjk_serif_jp", wght: None, width: 720,
            lines: &[
                "古都の石畳に降る雨音が遠くの鐘と重なる。",
                "古典集成：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        // --- CHINESE SC & TC (3 cells -> 9 balanced 3-way pairs) ---
        CellSpec {
            id: "zh_sans_1x_light", label: "简体黑体 · 1× (14px) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 470,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐隐入雾中。",
                "文献检索条目：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        CellSpec {
            id: "zh_serif_2x_light", label: "简体宋体 · 2× (24px) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 720,
            lines: &[
                "书架上的旧地图记录着百年前的航线与港湾。",
                "古籍校勘字例：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        CellSpec {
            id: "zh_serif_tc_2x_dark", label: "繁體明體 · 2× (24px) · Dark",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK TC", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "cjk_serif_tc", wght: None, width: 720,
            lines: &[
                "書架上的舊地圖記錄著百年前的航線與港灣。",
                "古籍校勘字例：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        // --- DEDICATED NATIVE 3x MOBILE SPECIMENS (36-48 ppem = 12-16 logical px @ 3x DPR) ---
        // Directly rasterized at native 3x physical pixel resolutions (1020px wide = 340 CSS px @ 3x).
        CellSpec {
            id: "mob3x_lat_sans_36_light", label: "Sans UI · 3× Mobile (36px / 12pt) · Light",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "3x_mobile", ppem: 36.0, theme: "light",
            font_key: "inter", wght: None, width: 1020,
            lines: &[
                "The evening ferry crossed the harbor before dusk.",
                "Ticket #4829 · Gate B12 · Departing at 18:45 local.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_sans_42_dark", label: "Sans Body · 3× Mobile (42px / 14pt) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "3x_mobile", ppem: 42.0, theme: "dark",
            font_key: "inter", wght: None, width: 1020,
            lines: &[
                "Rain tapped softly against the tall windows.",
                "Archive 1984–2026 · Volumes 12 & 45 listed.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_thin_45_dark", label: "Sans Thin 200 · 3× Mobile (45px / 15pt) · Dark",
            language: "Latin", typeface: "Thin", font_name: "Inter Thin 200", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "inter", wght: Some(200.0), width: 1020,
            lines: &[
                "Quiet morning light moved across the hall.",
                "Exhibition opening Friday · Gallery Room 8.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_serif_48_light", label: "Editorial Serif · 3× Mobile (48px / 16pt) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "3x_mobile", ppem: 48.0, theme: "light",
            font_key: "serif", wght: None, width: 1020,
            lines: &[
                "Maps of the coast were engraved in copper.",
                "Chapter IV — Notes on tides & trade winds.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_serif_45_dark", label: "Editorial Serif · 3× Mobile (45px / 15pt) · Dark",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "serif", wght: None, width: 1020,
            lines: &[
                "Autumn leaves gathered along the stone wall.",
                "Botanical Specimens · Plate 19 & Field Index",
            ],
        },
        CellSpec {
            id: "mob3x_lat_mono_39_dark", label: "Monospace Code · 3× Mobile (39px / 13pt) · Dark",
            language: "Latin", typeface: "Mono", font_name: "Noto Sans Mono", scale_bucket: "3x_mobile", ppem: 39.0, theme: "dark",
            font_key: "mono", wght: None, width: 1020,
            lines: &[
                "fn parse_port(s: &str) -> Option<u16> {",
                "  s.trim().parse().ok() // range 1..65535",
            ],
        },
        CellSpec {
            id: "mob3x_jp_sans_42_light", label: "日本語ゴシック · 3× Mobile (42px / 14pt) · Light",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "3x_mobile", ppem: 42.0, theme: "light",
            font_key: "cjk_sans_jp", wght: None, width: 1020,
            lines: &[
                "朝の光が静かな図書館の机に差し込んでいます。",
                "蔵書目録：鬱蒼・響宴・鷹匠・龍脈・鑿岩・鑑定",
            ],
        },
        CellSpec {
            id: "mob3x_jp_serif_45_dark", label: "日本語明朝体 · 3× Mobile (45px / 15pt) · Dark",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "cjk_serif_jp", wght: None, width: 1020,
            lines: &[
                "古都の石畳に降る雨音が遠くの鐘と重なる。",
                "古典集成：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        CellSpec {
            id: "mob3x_zh_serif_sc_45_light", label: "简体宋体 · 3× Mobile (45px / 15pt) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "3x_mobile", ppem: 45.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 1020,
            lines: &[
                "书架上的旧地图记录着百年前的航线与港湾。",
                "校勘字例：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
        CellSpec {
            id: "mob3x_zh_serif_tc_45_dark", label: "繁體明體 · 3× Mobile (45px / 15pt) · Dark",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK TC", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "cjk_serif_tc", wght: None, width: 1020,
            lines: &[
                "書架上的舊地圖記錄著百年前的航線與港灣。",
                "校勘字例：鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴",
            ],
        },
    ];

    let mut manifest = String::from("[\n");
    for (ci, c) in cells.iter().enumerate() {
        let font = fonts[c.font_key];
        let coords = c.wght.map(|w| wght_coords(font, w)).unwrap_or_default();
        let (bg, fg) = if c.theme == "light" { (light_bg, light_fg) } else { (dark_bg, dark_fg) };
        let is_mob3x = c.scale_bucket == "3x_mobile";
        let pad_x = if is_mob3x { 18 } else if c.ppem <= 16.0 { 16 } else { 24 };
        let pad_y = if is_mob3x { 18 } else if c.ppem <= 16.0 { 14 } else { 20 };
        let line_h = if is_mob3x {
            (c.ppem * 1.38).round() as i32
        } else {
            (c.ppem * 1.48).round() as i32
        };

        let (w, h, img_stock) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::Off, bg, fg, c.width, pad_x, pad_y, line_h);
        let (_, _, img_auto) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::Auto, bg, fg, c.width, pad_x, pad_y, line_h);
        let (_, _, img_v2) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::AutoNeedV2, bg, fg, c.width, pad_x, pad_y, line_h);

        let f_stock = format!("{}_stock.png", c.id);
        let f_auto = format!("{}_auto.png", c.id);
        let f_v2 = format!("{}_v2.png", c.id);
        save_rgb_png(&stim_dir.join(&f_stock), w, h, &img_stock);
        save_rgb_png(&stim_dir.join(&f_auto), w, h, &img_auto);
        save_rgb_png(&stim_dir.join(&f_v2), w, h, &img_v2);

        let comma = if ci + 1 < cells.len() { "," } else { "" };
        manifest.push_str(&format!(
            "  {{\"id\":\"{}\",\"label\":\"{}\",\"language\":\"{}\",\"typeface\":\"{}\",\"font_name\":\"{}\",\"scale\":\"{}\",\"ppem\":{:.0},\"theme\":\"{}\",\"w\":{},\"h\":{},\"stock\":\"stimuli/{}\",\"auto\":\"stimuli/{}\",\"v2\":\"stimuli/{}\"}}{comma}\n",
            c.id, c.label, c.language, c.typeface, c.font_name, c.scale_bucket, c.ppem, c.theme, w, h, f_stock, f_auto, f_v2
        ));
    }
    manifest.push_str("]\n");
    fs::write(out_dir.join("cells_manifest.json"), manifest).expect("write cells_manifest.json");
    println!("  Wrote {} neutral cells ({} PNGs = {} balanced 3-way Stock/Auto/AutoNeedV2 pairs).", cells.len(), cells.len() * 3, cells.len() * 3);
}

// ===============================================================================================
// PART A2: GENERATE VERSIONED V2 NATURAL-READING STIMULI (3-5 LINES, 37 CELLS = 111 PNGs)
// Preserves v1 stimuli/ and cells_manifest.json completely untouched for longitudinal comparability.
// ===============================================================================================
fn generate_public_stimuli_v2(out_dir: &Path, fonts: &HashMap<&str, &FontRef<'_>>) {
    println!("=== PART A2: GENERATING V2 NATURAL-READING STIMULI (37 CELLS = 111 PNGs, FROZEN MODES) ===");
    let stim_dir = out_dir.join("stimuli_v2");
    fs::create_dir_all(&stim_dir).expect("create stimuli_v2 dir");

    let light_bg = [255u8, 255, 255];
    let light_fg = [17u8, 17, 17];
    let dark_bg = [10u8, 10, 10];
    let dark_fg = [237u8, 237, 237];

    // 100% neutral natural-reading prose & realistic code (3-5 lines per specimen).
    // 12 cells each for 1x, 2x, and 3x_mobile (36 unique pairs per scale = 24 default + 12 continue).
    let cells: Vec<CellSpec<'_>> = vec![
        // ==================== 1x STANDARD (12 cells: 6 Light / 6 Dark) ====================
        CellSpec {
            id: "lat_sans_1x_light", label: "Sans Regular · 1× (14px) · Light",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "inter", wght: None, width: 500,
            lines: &[
                "The evening ferry crossed the harbor just before dusk, its wake",
                "catching the last pale reflection from the lighthouse on the point.",
                "Passengers gathered along the upper rail as the wind settled down",
                "and the distant piers came slowly into view across the water.",
                "Service #4829 · Gate B12 · Scheduled arrival 18:45 local time.",
            ],
        },
        CellSpec {
            id: "lat_sans_1x_dark", label: "Sans Regular · 1× (14px) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "inter", wght: None, width: 500,
            lines: &[
                "After midnight the observatory settled into a steady quiet, broken",
                "only by the soft hum of the tracking motors rotating the dome.",
                "Field notebooks from three seasons lay open beside the logbook,",
                "filled with careful sketches, dates, and weather measurements.",
                "Archive 1984–2026 · Volumes 12, 18, and 45 catalogued.",
            ],
        },
        CellSpec {
            id: "lat_thin_1x_dark", label: "Sans Thin 200 · 1× (14px) · Dark",
            language: "Latin", typeface: "Thin", font_name: "Inter Thin 200", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "inter", wght: Some(200.0), width: 500,
            lines: &[
                "Quiet morning light moved slowly across the timber gallery floor,",
                "tracing the edges of linen canvases arranged along the north wall.",
                "Curators paused to check the spacing of each printed wall label",
                "before unlocking the courtyard doors for the Friday opening.",
            ],
        },
        CellSpec {
            id: "lat_serif_1x_light", label: "Editorial Serif · 1× (14px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "serif", wght: None, width: 500,
            lines: &[
                "Early charts of the archipelago were engraved by hand on copper",
                "plates and printed in small editions for coastal navigators.",
                "In the margins, surveyors recorded seasonal currents, anchorage",
                "depths, and landmarks visible from ten miles offshore in clear air.",
                "Chapter IV — Notes on coastal tides and trade winds, 1892.",
            ],
        },
        CellSpec {
            id: "lat_serif_1x_dark", label: "Editorial Serif · 1× (14px) · Dark",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "serif", wght: None, width: 500,
            lines: &[
                "Autumn leaves gathered in dry drifts along the garden stone wall",
                "while carpenters repaired the cedar shutters before the first frost.",
                "Inside the study, brass lamps cast a warm circle over pressed",
                "botanical folios, field pencils, and correspondence from abroad.",
                "Botanical Specimens · Plate 19 & Regional Index.",
            ],
        },
        CellSpec {
            id: "lat_mono_1x_dark", label: "Monospace Code · 1× (14px) · Dark",
            language: "Latin", typeface: "Mono", font_name: "Noto Sans Mono", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "mono", wght: None, width: 500,
            lines: &[
                "fn parse_host_port(raw: &str) -> Option<(&str, u16)> {",
                "    let (host, port_str) = raw.rsplit_once(':')?;",
                "    let port: u16 = port_str.trim().parse().ok()?;",
                "    if host.is_empty() || port == 0 { return None; }",
                "    Some((host, port))",
            ],
        },
        CellSpec {
            id: "jp_sans_1x_light", label: "日本語ゴシック · 1× (14px) · Light",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_sans_jp", wght: None, width: 500,
            lines: &[
                "朝の光が静かな図書館の机に差し込み、古い地図の細かな線が",
                "やわらかく浮かび上がりました。窓の外では並木道の葉が揺れ、",
                "開館を待つ利用者の足音が石畳に響いています。係員は書架の",
                "目録を整え、展示室に並ぶ資料の順番を丁寧に確認しました。",
            ],
        },
        CellSpec {
            id: "jp_sans_1x_dark", label: "日本語ゴシック · 1× (14px) · Dark",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "cjk_sans_jp", wght: None, width: 500,
            lines: &[
                "夜更けの港に霧が降り始め、遠くの灯台の光が波間に淡く",
                "反射しています。最終便の船が桟橋に着くと、乗客たちは",
                "コートの襟を立てながら静かな通りへと歩いていきました。",
                "海沿いの倉庫街には、潮の香りと穏やかな波音が残ります。",
            ],
        },
        CellSpec {
            id: "jp_serif_1x_light", label: "日本語明朝体 · 1× (14px) · Light",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_serif_jp", wght: None, width: 500,
            lines: &[
                "古都の石畳に降る雨音が、遠くの寺から響く鐘の音と静かに",
                "重なりました。軒先で雨宿りをしながら見上げると、濡れた",
                "瓦の連なりが夕暮れの空に溶けていきます。季節の移ろいを",
                "記した古い随筆の一節が、ふと心に浮かぶ穏やかな午後でした。",
            ],
        },
        CellSpec {
            id: "zh_sans_1x_light", label: "简体黑体 · 1× (14px) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 500,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐隐入薄雾之中。码头上",
                "已有早起的渔船整理缆绳，空气里带着微凉的咸湿气息。街角",
                "的面包店刚刚亮起暖黄的灯光，路过的行人放慢了脚步，听着",
                "潮水轻拍石岸的声音，开启安静而从容的一天。",
            ],
        },
        CellSpec {
            id: "zh_sans_1x_dark", label: "简体黑体 · 1× (14px) · Dark",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "cjk_sans_sc", wght: None, width: 500,
            lines: &[
                "傍晚的雨势渐渐停歇，老城区青石板路上的积水映出路灯的",
                "柔和光晕。书店橱窗里陈列着新近整理的地方志与建筑图录，",
                "翻开泛黄的纸页，仍能读到百年前工匠记下的修缮笔记与",
                "四季气候变化，字里行间透着克制而细致的观察。",
            ],
        },
        CellSpec {
            id: "zh_serif_1x_light", label: "简体宋体 · 1× (14px) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 500,
            lines: &[
                "书架上的旧地图记录着百年前的航线与港湾，纸边虽已微卷，",
                "墨色却依然清晰可辨。研究员将测量手稿逐页比对，补充了",
                "沿途山脉、渡口与古桥的方位注记，让尘封多年的旅行日志",
                "重新连接成一幅完整而生动的地理画卷。",
            ],
        },

        // ==================== 2x RETINA (12 cells: 6 Light / 6 Dark) ====================
        CellSpec {
            id: "lat_sans_2x_light", label: "Sans Regular · 2× (24px) · Light",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "inter", wght: None, width: 760,
            lines: &[
                "The evening ferry crossed the harbor just before dusk,",
                "leaving a pale wake toward the point lighthouse. Along",
                "the upper deck, passengers watched the piers appear as",
                "the harbor wind dropped into an easy twilight calm.",
                "Service #4829 · Gate B12 · Arriving 18:45 local time.",
            ],
        },
        CellSpec {
            id: "lat_sans_2x_dark", label: "Sans Regular · 2× (24px) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "inter", wght: None, width: 760,
            lines: &[
                "Rain tapped steadily against the observatory windows",
                "while the tracking motors rotated the dome overhead.",
                "Notebooks from three seasons lay open by the logbook,",
                "filled with careful sketches, dates, and sky readings.",
                "Archive 1984–2026 · Volumes 12, 18, and 45 listed.",
            ],
        },
        CellSpec {
            id: "lat_thin_2x_dark", label: "Sans Thin 200 · 2× (24px) · Dark",
            language: "Latin", typeface: "Thin", font_name: "Inter Thin 200", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "inter", wght: Some(200.0), width: 760,
            lines: &[
                "Quiet morning light moved across the timber studio floor,",
                "tracing the edges of linen frames along the north wall.",
                "Curators checked the alignment of each printed caption",
                "before opening the courtyard doors for Friday visitors.",
            ],
        },
        CellSpec {
            id: "lat_serif_2x_light", label: "Editorial Serif · 2× (24px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "serif", wght: None, width: 760,
            lines: &[
                "Early maps of the archipelago were engraved by hand on",
                "copper plates and printed in modest coastal editions.",
                "In the margins, surveyors noted tides, anchorage depths,",
                "and headlands visible ten miles offshore in clear air.",
                "Chapter IV — Notes on coastal tides and trade winds.",
            ],
        },
        CellSpec {
            id: "lat_serif_2x_dark", label: "Editorial Serif · 2× (24px) · Dark",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "serif", wght: None, width: 760,
            lines: &[
                "Autumn leaves gathered in dry drifts by the stone wall",
                "as carpenters mended the shutters before first frost.",
                "Inside the study, brass lamps warmed pressed botanical",
                "folios, cedar pencils, and letters sent from abroad.",
                "Botanical Specimens · Plate 19 & Regional Index.",
            ],
        },
        CellSpec {
            id: "lat_mono_2x_dark", label: "Monospace Code · 2× (24px) · Dark",
            language: "Latin", typeface: "Mono", font_name: "Noto Sans Mono", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "mono", wght: None, width: 760,
            lines: &[
                "fn parse_port(raw: &str) -> Option<u16> {",
                "    let (host, p) = raw.rsplit_once(':')?;",
                "    let port: u16 = p.trim().parse().ok()?;",
                "    if host.is_empty() || port == 0 { None }",
                "    else { Some(port) }",
            ],
        },
        CellSpec {
            id: "jp_sans_2x_light", label: "日本語ゴシック · 2× (24px) · Light",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_sans_jp", wght: None, width: 760,
            lines: &[
                "朝の光が静かな図書館の机に差し込み、古い地図の線が",
                "やわらかく浮かび上がりました。窓の外では並木が揺れ、",
                "開館を待つ足音が石畳に響きます。係員は書架の目録を",
                "整え、展示資料の順番を一つひとつ確認していました。",
            ],
        },
        CellSpec {
            id: "jp_serif_2x_light", label: "日本語明朝体 · 2× (24px) · Light",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_serif_jp", wght: None, width: 760,
            lines: &[
                "古都の石畳に降る雨音が、遠くの鐘と静かに重なります。",
                "軒先で雨宿りをしながら見上げると、濡れた瓦の連なりが",
                "夕暮れの空に溶けていきました。季節の移ろいを記した",
                "古い随筆の一節が心に浮かぶ、穏やかな午後でした。",
            ],
        },
        CellSpec {
            id: "jp_serif_2x_dark", label: "日本語明朝体 · 2× (24px) · Dark",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "cjk_serif_jp", wght: None, width: 760,
            lines: &[
                "夜更けの港に霧が降り始め、遠くの灯台の光が波間に",
                "淡く反射しています。最終便が桟橋に着くと、乗客は",
                "襟を立てて静かな通りへと歩きました。海沿いの倉庫に",
                "潮の香りと穏やかな波音だけが残る夜でした。",
            ],
        },
        CellSpec {
            id: "zh_sans_sc_2x_light", label: "简体黑体 · 2× (24px) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 760,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐隐入薄雾之中。",
                "码头上早起的渔船正在整理缆绳，空气里带着微凉的",
                "咸湿气息。街角的面包店刚刚亮起暖黄灯光，行人",
                "听着潮水轻拍石岸的声音，开启安静而从容的一天。",
            ],
        },
        CellSpec {
            id: "zh_serif_2x_light", label: "简体宋体 · 2× (24px) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 760,
            lines: &[
                "书架上的旧地图记录着百年前的航线与港湾，纸边虽已",
                "微卷，墨色依然清晰可辨。研究员将测量手稿逐页比对，",
                "补充了沿途山脉、渡口与古桥的方位注记，让旅行日志",
                "重新连接成一幅完整而生动的历史地理画卷。",
            ],
        },
        CellSpec {
            id: "zh_serif_tc_2x_dark", label: "繁體明體 · 2× (24px) · Dark",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK TC", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "cjk_serif_tc", wght: None, width: 760,
            lines: &[
                "書架上的舊地圖記錄著百年前的航線與港灣，紙邊雖已",
                "微捲，墨色依然清晰可辨。研究員將測量手稿逐頁比對，",
                "補充了沿途山脈、渡口與古橋的方位註記，讓旅行日誌",
                "重新連接成一幅完整而生動的歷史地理畫卷。",
            ],
        },

        // ==================== 3x DESKTOP (1 reference cell) ====================
        CellSpec {
            id: "lat_serif_3x_light", label: "Editorial Serif · 3× (36px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "3x", ppem: 36.0, theme: "light",
            font_key: "serif", wght: None, width: 960,
            lines: &[
                "Autumn leaves gathered along the low garden stone wall",
                "while carpenters repaired the cedar shutters for winter.",
                "Inside the study, brass lamps cast a calm circle across",
                "pressed botanical folios and field notes from the coast.",
            ],
        },

        // ==================== 3x MOBILE NATIVE (12 cells: 6 Light / 6 Dark) ====================
        // Directly rasterized at 36-48 ppem (12-16 logical pt @ 3x), width=1020px (340 CSS px @ 3x).
        // 4 natural reading lines each (height 240-300px = 80-100 CSS px), so Sample A & B stay
        // comfortably visible together on every iPhone viewport with zero scrolling.
        CellSpec {
            id: "mob3x_lat_sans_36_light", label: "Sans UI · 3× Mobile (36px / 12pt) · Light",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "3x_mobile", ppem: 36.0, theme: "light",
            font_key: "inter", wght: None, width: 1020,
            lines: &[
                "The evening ferry crossed the harbor before dusk,",
                "leaving a pale wake toward the point lighthouse.",
                "Passengers gathered along the upper rail as the",
                "wind dropped and the piers came slowly into view.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_sans_42_dark", label: "Sans Body · 3× Mobile (42px / 14pt) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Inter Regular", scale_bucket: "3x_mobile", ppem: 42.0, theme: "dark",
            font_key: "inter", wght: None, width: 1020,
            lines: &[
                "Rain tapped softly against the tall windows",
                "while the observatory settled into quiet.",
                "Notebooks from three seasons lay open by",
                "the desk, filled with sketches and dates.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_thin_45_dark", label: "Sans Thin 200 · 3× Mobile (45px / 15pt) · Dark",
            language: "Latin", typeface: "Thin", font_name: "Inter Thin 200", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "inter", wght: Some(200.0), width: 1020,
            lines: &[
                "Quiet morning light moved across the hall,",
                "tracing linen frames along the north wall.",
                "Curators checked each printed wall label",
                "before opening the courtyard on Friday.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_serif_48_light", label: "Editorial Serif · 3× Mobile (48px / 16pt) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "3x_mobile", ppem: 48.0, theme: "light",
            font_key: "serif", wght: None, width: 1020,
            lines: &[
                "Early coastal maps were engraved by",
                "hand on copper plates and printed in",
                "small editions, with tides and clear",
                "anchorages noted along each margin.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_serif_45_dark", label: "Editorial Serif · 3× Mobile (45px / 15pt) · Dark",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "serif", wght: None, width: 1020,
            lines: &[
                "Autumn leaves gathered along the stone",
                "wall while carpenters mended the wood",
                "shutters. Inside, warm brass lamps lit",
                "pressed botanical folios and sketches.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_mono_39_dark", label: "Monospace Code · 3× Mobile (39px / 13pt) · Dark",
            language: "Latin", typeface: "Mono", font_name: "Noto Sans Mono", scale_bucket: "3x_mobile", ppem: 39.0, theme: "dark",
            font_key: "mono", wght: None, width: 1020,
            lines: &[
                "fn parse_port(raw: &str) -> Option<u16> {",
                "  let (_, p) = raw.rsplit_once(':')?;",
                "  let n: u16 = p.trim().parse().ok()?;",
                "  if n > 0 { Some(n) } else { None }",
            ],
        },
        CellSpec {
            id: "mob3x_jp_sans_42_light", label: "日本語ゴシック · 3× Mobile (42px / 14pt) · Light",
            language: "Japanese", typeface: "Sans", font_name: "Noto Sans CJK JP", scale_bucket: "3x_mobile", ppem: 42.0, theme: "light",
            font_key: "cjk_sans_jp", wght: None, width: 1020,
            lines: &[
                "朝の光が静かな図書館の机に差し込み、",
                "古い地図の細かな線が浮かび上がります。",
                "窓の外では並木が揺れ、係員は展示室の",
                "蔵書目録を丁寧に確認していました。",
            ],
        },
        CellSpec {
            id: "mob3x_jp_serif_45_light", label: "日本語明朝体 · 3× Mobile (45px / 15pt) · Light",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "3x_mobile", ppem: 45.0, theme: "light",
            font_key: "cjk_serif_jp", wght: None, width: 1020,
            lines: &[
                "石畳に降る雨音が遠くの鐘と重なり、",
                "濡れた瓦が夕暮れの空に溶けます。",
                "季節の移ろいを記した古い随筆の",
                "一節が心に浮かぶ穏やかな午後です。",
            ],
        },
        CellSpec {
            id: "mob3x_jp_serif_45_dark", label: "日本語明朝体 · 3× Mobile (45px / 15pt) · Dark",
            language: "Japanese", typeface: "Serif", font_name: "Noto Serif CJK JP", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "cjk_serif_jp", wght: None, width: 1020,
            lines: &[
                "夜更けの港に霧が降り始め、遠くの",
                "灯台の光が波間に淡く反射します。",
                "最終便が桟橋に着くと、海沿いの",
                "通りに潮の香りと波音が残りました。",
            ],
        },
        CellSpec {
            id: "mob3x_zh_sans_sc_42_light", label: "简体黑体 · 3× Mobile (42px / 14pt) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "3x_mobile", ppem: 42.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 1020,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐",
                "隐入薄雾之中。早起的渔船整理缆绳，",
                "街角面包店亮起暖黄灯光，行人听着",
                "潮水轻拍石岸，开启安静从容的一天。",
            ],
        },
        CellSpec {
            id: "mob3x_zh_serif_sc_45_light", label: "简体宋体 · 3× Mobile (45px / 15pt) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "3x_mobile", ppem: 45.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 1020,
            lines: &[
                "书架上的旧地图记录着百年前的航线，",
                "纸边虽已微卷，墨色依然清晰可辨。",
                "研究员逐页比对测量手稿，补全了",
                "沿途山脉、渡口与古桥的方位注记。",
            ],
        },
        CellSpec {
            id: "mob3x_zh_serif_tc_45_dark", label: "繁體明體 · 3× Mobile (45px / 15pt) · Dark",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK TC", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "cjk_serif_tc", wght: None, width: 1020,
            lines: &[
                "書架上的舊地圖記錄著百年前的航線，",
                "紙邊雖已微捲，墨色依然清晰可辨。",
                "研究員逐頁比對測量手稿，補全了",
                "沿途山脈、渡口與古橋的方位註記。",
            ],
        },
    ];

    let mut manifest = String::from("[\n");
    for (ci, c) in cells.iter().enumerate() {
        let font = fonts[c.font_key];
        let coords = c.wght.map(|w| wght_coords(font, w)).unwrap_or_default();
        let (bg, fg) = if c.theme == "light" { (light_bg, light_fg) } else { (dark_bg, dark_fg) };
        let is_mob3x = c.scale_bucket == "3x_mobile";
        let pad_x = if is_mob3x { 22 } else if c.ppem <= 16.0 { 18 } else { 24 };
        let pad_y = if is_mob3x { 18 } else if c.ppem <= 16.0 { 14 } else { 20 };
        let line_h = if is_mob3x {
            (c.ppem * 1.38).round() as i32
        } else {
            (c.ppem * 1.46).round() as i32
        };

        let (w, h, img_stock) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::Off, bg, fg, c.width, pad_x, pad_y, line_h);
        let (_, _, img_auto) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::Auto, bg, fg, c.width, pad_x, pad_y, line_h);
        let (_, _, img_v2) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::AutoNeedV2, bg, fg, c.width, pad_x, pad_y, line_h);

        let f_stock = format!("{}_stock.png", c.id);
        let f_auto = format!("{}_auto.png", c.id);
        let f_v2 = format!("{}_v2.png", c.id);
        save_rgb_png(&stim_dir.join(&f_stock), w, h, &img_stock);
        save_rgb_png(&stim_dir.join(&f_auto), w, h, &img_auto);
        save_rgb_png(&stim_dir.join(&f_v2), w, h, &img_v2);

        let comma = if ci + 1 < cells.len() { "," } else { "" };
        manifest.push_str(&format!(
            "  {{\"id\":\"{}\",\"label\":\"{}\",\"language\":\"{}\",\"typeface\":\"{}\",\"font_name\":\"{}\",\"scale\":\"{}\",\"ppem\":{:.0},\"theme\":\"{}\",\"lines\":{},\"stimuli_version\":\"v2\",\"w\":{},\"h\":{},\"stock\":\"stimuli_v2/{}\",\"auto\":\"stimuli_v2/{}\",\"v2\":\"stimuli_v2/{}\"}}{comma}\n",
            c.id, c.label, c.language, c.typeface, c.font_name, c.scale_bucket, c.ppem, c.theme, c.lines.len(), w, h, f_stock, f_auto, f_v2
        ));
    }
    manifest.push_str("]\n");
    fs::write(out_dir.join("cells_manifest_v2.json"), manifest).expect("write cells_manifest_v2.json");
    println!(
        "  Wrote {} v2 natural-reading cells ({} PNGs = {} balanced 3-way Stock/Auto/AutoNeedV2 pairs).",
        cells.len(),
        cells.len() * 3,
        cells.len() * 3
    );
}

fn generate_public_stimuli_v3(out_dir: &Path, fonts: &HashMap<&str, &FontRef<'_>>) {
    println!("=== PART A3: GENERATING V3 HIGH-CRAFT SCREEN-FONT STIMULI (37 CELLS = 111 PNGs, FROZEN MODES) ===");
    let stim_dir = out_dir.join("stimuli_v3");
    fs::create_dir_all(&stim_dir).expect("create stimuli_v3 dir");

    let light_bg = [255u8, 255, 255];
    let light_fg = [17u8, 17, 17];
    let dark_bg = [10u8, 10, 10];
    let dark_fg = [237u8, 237, 237];

    // 100% neutral natural-reading prose & realistic code using well-respected screen typefaces:
    // IBM Plex Sans, Geist Sans, IBM Plex Sans Light (300), Literata (opsz 12), IBM Plex Serif,
    // Source Serif 4 SmText, JetBrains Mono, BIZ UDPGothic, BIZ UDPMincho, Shippori Mincho,
    // and Noto Sans/Serif CJK SC/TC.
    let cells: Vec<CellSpec<'_>> = vec![
        // ==================== 1x STANDARD (12 cells: 6 Light / 6 Dark) ====================
        CellSpec {
            id: "lat_sans_1x_light", label: "IBM Plex Sans · 1× (14px) · Light",
            language: "Latin", typeface: "Sans", font_name: "IBM Plex Sans", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "plex_sans", wght: None, width: 520,
            lines: &[
                "The evening ferry crossed the harbor just before dusk, its wake",
                "catching the last pale reflection from the lighthouse on the point.",
                "Passengers gathered along the upper rail as the wind settled down",
                "and the distant piers came slowly into view across the water.",
                "Service #4829 · Gate B12 · Scheduled arrival 18:45 local time.",
            ],
        },
        CellSpec {
            id: "lat_sans_1x_dark", label: "Geist Sans · 1× (14px) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Geist Sans", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "geist", wght: None, width: 520,
            lines: &[
                "After midnight the observatory settled into a steady quiet, broken",
                "only by the soft hum of the tracking motors rotating the dome.",
                "Field notebooks from three seasons lay open beside the logbook,",
                "filled with careful sketches, dates, and weather measurements.",
                "Archive 1984–2026 · Volumes 12, 18, and 45 catalogued.",
            ],
        },
        CellSpec {
            id: "lat_thin_1x_dark", label: "IBM Plex Sans Light · 1× (14px) · Dark",
            language: "Latin", typeface: "Light", font_name: "IBM Plex Sans Light 300", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "plex_sans", wght: Some(300.0), width: 520,
            lines: &[
                "Quiet morning light moved slowly across the timber gallery floor,",
                "tracing the edges of linen canvases arranged along the north wall.",
                "Curators paused to check the spacing of each printed wall label",
                "before unlocking the courtyard doors for the Friday opening.",
            ],
        },
        CellSpec {
            id: "lat_serif_1x_light", label: "Literata Serif · 1× (14px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Literata", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "literata", wght: None, width: 520,
            lines: &[
                "Early charts of the archipelago were engraved by hand on",
                "copper plates and printed in small editions for navigators.",
                "In the margins, surveyors recorded seasonal currents, clear",
                "anchorages, and headlands visible ten miles from the coast.",
                "Chapter IV — Notes on coastal tides and trade winds, 1892.",
            ],
        },
        CellSpec {
            id: "lat_serif_1x_dark", label: "IBM Plex Serif · 1× (14px) · Dark",
            language: "Latin", typeface: "Serif", font_name: "IBM Plex Serif", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "plex_serif", wght: None, width: 520,
            lines: &[
                "Autumn leaves gathered in dry drifts along the stone wall",
                "while carpenters repaired cedar shutters before first frost.",
                "Inside the study, brass lamps cast a warm circle over pressed",
                "botanical folios, field pencils, and letters from abroad.",
                "Botanical Specimens · Plate 19 & Regional Index.",
            ],
        },
        CellSpec {
            id: "lat_mono_1x_dark", label: "JetBrains Mono · 1× (14px) · Dark",
            language: "Latin", typeface: "Mono", font_name: "JetBrains Mono", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "jetbrains_mono", wght: None, width: 520,
            lines: &[
                "fn parse_host_port(raw: &str) -> Option<(&str, u16)> {",
                "    let (host, port_str) = raw.rsplit_once(':')?;",
                "    let port: u16 = port_str.trim().parse().ok()?;",
                "    if host.is_empty() || port == 0 { return None; }",
                "    Some((host, port))",
            ],
        },
        CellSpec {
            id: "jp_sans_1x_light", label: "BIZ UDPゴシック · 1× (14px) · Light",
            language: "Japanese", typeface: "Sans", font_name: "BIZ UDPGothic", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "biz_gothic", wght: None, width: 520,
            lines: &[
                "朝の光が静かな図書館の机に差し込み、古い地図の細かな線が",
                "やわらかく浮かび上がりました。窓の外では並木道の葉が揺れ、",
                "開館を待つ利用者の足音が石畳に響いています。係員は書架の",
                "目録を整え、展示室に並ぶ資料の順番を丁寧に確認しました。",
            ],
        },
        CellSpec {
            id: "jp_sans_1x_dark", label: "BIZ UDPゴシック · 1× (14px) · Dark",
            language: "Japanese", typeface: "Sans", font_name: "BIZ UDPGothic", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "biz_gothic", wght: None, width: 520,
            lines: &[
                "夜更けの港に霧が降り始め、遠くの灯台の光が波間に淡く",
                "反射しています。最終便の船が桟橋に着くと、乗客たちは",
                "コートの襟を立てながら静かな通りへと歩いていきました。",
                "海沿いの倉庫街には、潮の香りと穏やかな波音が残ります。",
            ],
        },
        CellSpec {
            id: "jp_serif_1x_light", label: "BIZ UDP明朝 · 1× (14px) · Light",
            language: "Japanese", typeface: "Serif", font_name: "BIZ UDPMincho", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "biz_mincho", wght: None, width: 520,
            lines: &[
                "古都の石畳に降る雨音が、遠くの寺から響く鐘の音と静かに",
                "重なりました。軒先で雨宿りをしながら見上げると、濡れた",
                "瓦の連なりが夕暮れの空に溶けていきます。季節の移ろいを",
                "記した古い随筆の一節が、ふと心に浮かぶ穏やかな午後でした。",
            ],
        },
        CellSpec {
            id: "zh_sans_1x_light", label: "简体黑体 · 1× (14px) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 520,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐隐入薄雾之中。码头上",
                "已有早起的渔船整理缆绳，空气里带着微凉的咸湿气息。街角",
                "的面包店刚刚亮起暖黄的灯光，路过的行人放慢了脚步，听着",
                "潮水轻拍石岸的声音，开启安静而从容的一天。",
            ],
        },
        CellSpec {
            id: "zh_sans_1x_dark", label: "简体黑体 · 1× (14px) · Dark",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "dark",
            font_key: "cjk_sans_sc", wght: None, width: 520,
            lines: &[
                "傍晚的雨势渐渐停歇，老城区青石板路上的积水映出路灯的",
                "柔和光晕。书店橱窗里陈列着新近整理的地方志与建筑图录，",
                "翻开泛黄的纸页，仍能读到百年前工匠记下的修缮笔记与",
                "四季气候变化，字里行间透着克制而细致的观察。",
            ],
        },
        CellSpec {
            id: "zh_serif_1x_light", label: "简体宋体 · 1× (14px) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "1x", ppem: 14.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 520,
            lines: &[
                "书架上的旧地图记录着百年前的航线与港湾，纸边虽已微卷，",
                "墨色却依然清晰可辨。研究员将测量手稿逐页比对，补充了",
                "沿途山脉、渡口与古桥的方位注记，让尘封多年的旅行日志",
                "重新连接成一幅完整而生动的地理画卷。",
            ],
        },

        // ==================== 2x RETINA (12 cells: 6 Light / 6 Dark) ====================
        CellSpec {
            id: "lat_sans_2x_light", label: "IBM Plex Sans · 2× (24px) · Light",
            language: "Latin", typeface: "Sans", font_name: "IBM Plex Sans", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "plex_sans", wght: None, width: 780,
            lines: &[
                "The evening ferry crossed the harbor just before dusk,",
                "leaving a pale wake toward the point lighthouse. Along",
                "the upper deck, passengers watched the piers appear as",
                "the harbor wind dropped into an easy twilight calm.",
                "Service #4829 · Gate B12 · Arriving 18:45 local time.",
            ],
        },
        CellSpec {
            id: "lat_sans_2x_dark", label: "Geist Sans · 2× (24px) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Geist Sans", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "geist", wght: None, width: 780,
            lines: &[
                "Rain tapped steadily against the observatory windows",
                "while the tracking motors rotated the dome overhead.",
                "Notebooks from three seasons lay open by the logbook,",
                "filled with careful sketches, dates, and sky readings.",
                "Archive 1984–2026 · Volumes 12, 18, and 45 listed.",
            ],
        },
        CellSpec {
            id: "lat_thin_2x_dark", label: "IBM Plex Sans Light · 2× (24px) · Dark",
            language: "Latin", typeface: "Light", font_name: "IBM Plex Sans Light 300", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "plex_sans", wght: Some(300.0), width: 780,
            lines: &[
                "Quiet morning light moved across the timber studio floor,",
                "tracing the edges of linen frames along the north wall.",
                "Curators checked the alignment of each printed caption",
                "before opening the courtyard doors for Friday visitors.",
            ],
        },
        CellSpec {
            id: "lat_serif_2x_light", label: "Literata Serif · 2× (24px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Literata", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "literata", wght: None, width: 780,
            lines: &[
                "Early maps of the archipelago were engraved by hand",
                "on copper plates and printed in modest coastal runs.",
                "In the margins, surveyors noted tides, calm depths,",
                "and headlands visible ten miles offshore in clear air.",
                "Chapter IV — Notes on coastal tides and trade winds.",
            ],
        },
        CellSpec {
            id: "lat_serif_2x_dark", label: "IBM Plex Serif · 2× (24px) · Dark",
            language: "Latin", typeface: "Serif", font_name: "IBM Plex Serif", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "plex_serif", wght: None, width: 780,
            lines: &[
                "Autumn leaves gathered in dry drifts by the stone wall",
                "as carpenters mended cedar shutters before first frost.",
                "Inside the study, brass lamps warmed pressed botanical",
                "folios, cedar pencils, and letters sent from abroad.",
                "Botanical Specimens · Plate 19 & Regional Index.",
            ],
        },
        CellSpec {
            id: "lat_mono_2x_dark", label: "JetBrains Mono · 2× (24px) · Dark",
            language: "Latin", typeface: "Mono", font_name: "JetBrains Mono", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "jetbrains_mono", wght: None, width: 780,
            lines: &[
                "fn parse_port(raw: &str) -> Option<u16> {",
                "    let (host, p) = raw.rsplit_once(':')?;",
                "    let port: u16 = p.trim().parse().ok()?;",
                "    if host.is_empty() || port == 0 { None }",
                "    else { Some(port) }",
            ],
        },
        CellSpec {
            id: "jp_sans_2x_light", label: "BIZ UDPゴシック · 2× (24px) · Light",
            language: "Japanese", typeface: "Sans", font_name: "BIZ UDPGothic", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "biz_gothic", wght: None, width: 780,
            lines: &[
                "朝の光が静かな図書館の机に差し込み、古い地図の線が",
                "やわらかく浮かび上がりました。窓の外では並木が揺れ、",
                "開館を待つ足音が石畳に響きます。係員は書架の目録を",
                "整え、展示資料の順番を一つひとつ確認していました。",
            ],
        },
        CellSpec {
            id: "jp_serif_2x_light", label: "BIZ UDP明朝 · 2× (24px) · Light",
            language: "Japanese", typeface: "Serif", font_name: "BIZ UDPMincho", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "biz_mincho", wght: None, width: 780,
            lines: &[
                "古都の石畳に降る雨音が、遠くの鐘と静かに重なります。",
                "軒先で雨宿りをしながら見上げると、濡れた瓦の連なりが",
                "夕暮れの空に溶けていきました。季節の移ろいを記した",
                "古い随筆の一節が心に浮かぶ、穏やかな午後でした。",
            ],
        },
        CellSpec {
            id: "jp_serif_2x_dark", label: "しっぽり明朝 · 2× (24px) · Dark",
            language: "Japanese", typeface: "Serif", font_name: "Shippori Mincho", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "shippori_mincho", wght: None, width: 780,
            lines: &[
                "夜更けの港に霧が降り始め、遠くの灯台の光が波間に",
                "淡く反射しています。最終便が桟橋に着くと、乗客は",
                "襟を立てて静かな通りへと歩きました。海沿いの倉庫に",
                "潮の香りと穏やかな波音だけが残る夜でした。",
            ],
        },
        CellSpec {
            id: "zh_sans_sc_2x_light", label: "简体黑体 · 2× (24px) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 780,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐隐入薄雾之中。",
                "码头上早起的渔船正在整理缆绳，空气里带着微凉的",
                "咸湿气息。街角的面包店刚刚亮起暖黄灯光，行人",
                "听着潮水轻拍石岸的声音，开启安静而从容的一天。",
            ],
        },
        CellSpec {
            id: "zh_serif_2x_light", label: "简体宋体 · 2× (24px) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "2x", ppem: 24.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 780,
            lines: &[
                "书架上的旧地图记录着百年前的航线与港湾，纸边虽已",
                "微卷，墨色依然清晰可辨。研究员将测量手稿逐页比对，",
                "补充了沿途山脉、渡口与古桥的方位注记，让旅行日志",
                "重新连接成一幅完整而生动的历史地理画卷。",
            ],
        },
        CellSpec {
            id: "zh_serif_tc_2x_dark", label: "繁體明體 · 2× (24px) · Dark",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK TC", scale_bucket: "2x", ppem: 24.0, theme: "dark",
            font_key: "cjk_serif_tc", wght: None, width: 780,
            lines: &[
                "書架上的舊地圖記錄著百年前的航線與港灣，紙邊雖已",
                "微捲，墨色依然清晰可辨。研究員將測量手稿逐頁比對，",
                "補充了沿途山脈、渡口與古橋的方位註記，讓旅行日誌",
                "重新連接成一幅完整而生動的歷史地理畫卷。",
            ],
        },

        // ==================== 3x DESKTOP (1 reference cell) ====================
        CellSpec {
            id: "lat_serif_3x_light", label: "Source Serif 4 SmText · 3× (36px) · Light",
            language: "Latin", typeface: "Serif", font_name: "Source Serif 4 SmText", scale_bucket: "3x", ppem: 36.0, theme: "light",
            font_key: "source_serif_sm", wght: None, width: 960,
            lines: &[
                "Autumn leaves gathered along the garden stone wall",
                "while carpenters mended cedar shutters for winter.",
                "Inside the study, brass lamps cast a warm circle on",
                "pressed botanical folios and notes from the coast.",
            ],
        },

        // ==================== 3x MOBILE NATIVE (12 cells: 6 Light / 6 Dark) ====================
        CellSpec {
            id: "mob3x_lat_sans_36_light", label: "IBM Plex Sans · 3× Mobile (36px / 12pt) · Light",
            language: "Latin", typeface: "Sans", font_name: "IBM Plex Sans", scale_bucket: "3x_mobile", ppem: 36.0, theme: "light",
            font_key: "plex_sans", wght: None, width: 1020,
            lines: &[
                "The evening ferry crossed the harbor before dusk,",
                "leaving a pale wake toward the point lighthouse.",
                "Passengers gathered along the upper rail as the",
                "wind dropped and the piers came slowly into view.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_sans_42_dark", label: "Geist Sans · 3× Mobile (42px / 14pt) · Dark",
            language: "Latin", typeface: "Sans", font_name: "Geist Sans", scale_bucket: "3x_mobile", ppem: 42.0, theme: "dark",
            font_key: "geist", wght: None, width: 1020,
            lines: &[
                "Rain tapped softly against the tall windows",
                "while the observatory settled into quiet.",
                "Notebooks from three seasons lay open by",
                "the desk, filled with sketches and dates.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_thin_45_dark", label: "IBM Plex Sans Light · 3× Mobile (45px / 15pt) · Dark",
            language: "Latin", typeface: "Light", font_name: "IBM Plex Sans Light 300", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "plex_sans", wght: Some(300.0), width: 1020,
            lines: &[
                "Quiet morning light moved across the hall,",
                "tracing linen frames along the north wall.",
                "Curators checked each printed wall label",
                "before opening the courtyard on Friday.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_serif_48_light", label: "Literata Serif · 3× Mobile (48px / 16pt) · Light",
            language: "Latin", typeface: "Serif", font_name: "Literata", scale_bucket: "3x_mobile", ppem: 48.0, theme: "light",
            font_key: "literata", wght: None, width: 1020,
            lines: &[
                "Early coastal maps were engraved by",
                "hand on copper plates and printed in",
                "small editions, with tides and clear",
                "anchorages noted along each margin.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_serif_45_dark", label: "IBM Plex Serif · 3× Mobile (45px / 15pt) · Dark",
            language: "Latin", typeface: "Serif", font_name: "IBM Plex Serif", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "plex_serif", wght: None, width: 1020,
            lines: &[
                "Autumn leaves gathered along the stone",
                "wall while carpenters mended the wood",
                "shutters. Inside, warm brass lamps lit",
                "pressed botanical folios and sketches.",
            ],
        },
        CellSpec {
            id: "mob3x_lat_mono_39_dark", label: "JetBrains Mono · 3× Mobile (39px / 13pt) · Dark",
            language: "Latin", typeface: "Mono", font_name: "JetBrains Mono", scale_bucket: "3x_mobile", ppem: 39.0, theme: "dark",
            font_key: "jetbrains_mono", wght: None, width: 1020,
            lines: &[
                "fn parse_port(raw: &str) -> Option<u16> {",
                "  let (_, p) = raw.rsplit_once(':')?;",
                "  let n: u16 = p.trim().parse().ok()?;",
                "  if n > 0 { Some(n) } else { None }",
            ],
        },
        CellSpec {
            id: "mob3x_jp_sans_42_light", label: "BIZ UDPゴシック · 3× Mobile (42px / 14pt) · Light",
            language: "Japanese", typeface: "Sans", font_name: "BIZ UDPGothic", scale_bucket: "3x_mobile", ppem: 42.0, theme: "light",
            font_key: "biz_gothic", wght: None, width: 1020,
            lines: &[
                "朝の光が静かな図書館の机に差し込み、",
                "古い地図の細かな線が浮かび上がります。",
                "窓の外では並木が揺れ、係員は展示室の",
                "蔵書目録を丁寧に確認していました。",
            ],
        },
        CellSpec {
            id: "mob3x_jp_serif_45_light", label: "BIZ UDP明朝 · 3× Mobile (45px / 15pt) · Light",
            language: "Japanese", typeface: "Serif", font_name: "BIZ UDPMincho", scale_bucket: "3x_mobile", ppem: 45.0, theme: "light",
            font_key: "biz_mincho", wght: None, width: 1020,
            lines: &[
                "石畳に降る雨音が遠くの鐘と重なり、",
                "濡れた瓦が夕暮れの空に溶けます。",
                "季節の移ろいを記した古い随筆の",
                "一節が心に浮かぶ穏やかな午後です。",
            ],
        },
        CellSpec {
            id: "mob3x_jp_serif_45_dark", label: "しっぽり明朝 · 3× Mobile (45px / 15pt) · Dark",
            language: "Japanese", typeface: "Serif", font_name: "Shippori Mincho", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "shippori_mincho", wght: None, width: 1020,
            lines: &[
                "夜更けの港に霧が降り始め、遠くの",
                "灯台の光が波間に淡く反射します。",
                "最終便が桟橋に着くと、海沿いの",
                "通りに潮の香りと波音が残りました。",
            ],
        },
        CellSpec {
            id: "mob3x_zh_sans_sc_42_light", label: "简体黑体 · 3× Mobile (42px / 14pt) · Light",
            language: "Chinese", typeface: "Sans", font_name: "Noto Sans CJK SC", scale_bucket: "3x_mobile", ppem: 42.0, theme: "light",
            font_key: "cjk_sans_sc", wght: None, width: 1020,
            lines: &[
                "清晨的海风吹过港口，远处的灯塔渐渐",
                "隐入薄雾之中。早起的渔船整理缆绳，",
                "街角面包店亮起暖黄灯光，行人听着",
                "潮水轻拍石岸，开启安静从容的一天。",
            ],
        },
        CellSpec {
            id: "mob3x_zh_serif_sc_45_light", label: "简体宋体 · 3× Mobile (45px / 15pt) · Light",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK SC", scale_bucket: "3x_mobile", ppem: 45.0, theme: "light",
            font_key: "cjk_serif_sc", wght: None, width: 1020,
            lines: &[
                "书架上的旧地图记录着百年前的航线，",
                "纸边虽已微卷，墨色依然清晰可辨。",
                "研究员逐页比对测量手稿，补全了",
                "沿途山脉、渡口与古桥的方位注记。",
            ],
        },
        CellSpec {
            id: "mob3x_zh_serif_tc_45_dark", label: "繁體明體 · 3× Mobile (45px / 15pt) · Dark",
            language: "Chinese", typeface: "Serif", font_name: "Noto Serif CJK TC", scale_bucket: "3x_mobile", ppem: 45.0, theme: "dark",
            font_key: "cjk_serif_tc", wght: None, width: 1020,
            lines: &[
                "書架上的舊地圖記錄著百年前的航線，",
                "紙邊雖已微捲，墨色依然清晰可辨。",
                "研究員逐頁比對測量手稿，補全了",
                "沿途山脈、渡口與古橋的方位註記。",
            ],
        },
    ];

    let mut manifest = String::from("[\n");
    for (ci, c) in cells.iter().enumerate() {
        let font = fonts[c.font_key];
        let coords = c.wght.map(|w| wght_coords(font, w)).unwrap_or_default();
        let (bg, fg) = if c.theme == "light" { (light_bg, light_fg) } else { (dark_bg, dark_fg) };
        let is_mob3x = c.scale_bucket == "3x_mobile";
        let pad_x = if is_mob3x { 22 } else if c.ppem <= 16.0 { 18 } else { 24 };
        let pad_y = if is_mob3x { 18 } else if c.ppem <= 16.0 { 14 } else { 20 };
        let line_h = if is_mob3x {
            (c.ppem * 1.40).round() as i32
        } else {
            (c.ppem * 1.48).round() as i32
        };

        let (w, h, img_stock) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::Off, bg, fg, c.width, pad_x, pad_y, line_h);
        let (_, _, img_auto) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::Auto, bg, fg, c.width, pad_x, pad_y, line_h);
        let (_, _, img_v2) = render_text_canvas(font, c.ppem, &coords, c.lines, PgocMode::AutoNeedV2, bg, fg, c.width, pad_x, pad_y, line_h);

        let f_stock = format!("{}_stock.png", c.id);
        let f_auto = format!("{}_auto.png", c.id);
        let f_v2 = format!("{}_v2.png", c.id);
        save_rgb_png(&stim_dir.join(&f_stock), w, h, &img_stock);
        save_rgb_png(&stim_dir.join(&f_auto), w, h, &img_auto);
        save_rgb_png(&stim_dir.join(&f_v2), w, h, &img_v2);

        let comma = if ci + 1 < cells.len() { "," } else { "" };
        manifest.push_str(&format!(
            "  {{\"id\":\"{}\",\"label\":\"{}\",\"language\":\"{}\",\"typeface\":\"{}\",\"font_name\":\"{}\",\"scale\":\"{}\",\"ppem\":{:.0},\"theme\":\"{}\",\"lines\":{},\"stimuli_version\":\"v3\",\"w\":{},\"h\":{},\"stock\":\"stimuli_v3/{}\",\"auto\":\"stimuli_v3/{}\",\"v2\":\"stimuli_v3/{}\"}}{comma}\n",
            c.id, c.label, c.language, c.typeface, c.font_name, c.scale_bucket, c.ppem, c.theme, c.lines.len(), w, h, f_stock, f_auto, f_v2
        ));
    }
    manifest.push_str("]\n");
    fs::write(out_dir.join("cells_manifest_v3.json"), manifest).expect("write cells_manifest_v3.json");
    println!(
        "  Wrote {} v3 high-craft screen-font cells ({} PNGs = {} balanced 3-way Stock/Auto/AutoNeedV2 pairs).",
        cells.len(),
        cells.len() * 3,
        cells.len() * 3
    );
}

// ===============================================================================================
// PART B: PHASE-DEPENDENT 8x8 AUTHORITY-GRID MAPPING AUDIT (INK-BBOX VS CONTINUOUS OUTLINE-BBOX)
// ===============================================================================================
/// Simulate exact continuous outline-bbox mapping of the identical 64-byte `grid` onto `bmp`
/// (without changing frozen `AutoNeedV2`) to measure the exact difference caused by rasterized
/// ink-bbox +-1 px jumps across all 16 fractional X/Y phases.
#[allow(clippy::too_many_arguments)]
fn polish_with_continuous_outline_bbox(
    buf: &mut [u8],
    bmp: &GlyphBmp,
    grid: &[u8; 64],
    auth: u8,
    params: &PgocParams,
    out_min_x: f64,
    out_max_x: f64,
    out_min_y: f64,
    out_max_y: f64,
    dx: f64,
    dy: f64,
) {
    let beta_s = (params.coverage_beta * params.strength).clamp(0.0, 1.0);
    let eff_q8 = (beta_s * f64::from(auth) * (256.0 / 255.0)).round() as i32;
    if eff_q8 <= 0 || bmp.w == 0 || bmp.h == 0 {
        return;
    }
    let snap = buf.to_vec();
    let span_x = (out_max_x - out_min_x).max(1e-4);
    let span_y = (out_max_y - out_min_y).max(1e-4);

    for row in 0..bmp.h {
        let py_center = (bmp.y_top - 1 - row as i32) as f64 + 0.5;
        let v_f = (((out_max_y + dy) - py_center) / span_y * 7.0).clamp(0.0, 7.0);
        let gy0 = (v_f.floor() as usize).min(6);
        let gy1 = gy0 + 1;
        let fy = ((v_f - gy0 as f64) * 256.0).round() as i32;

        for col in 0..bmp.w {
            let idx = row * bmp.w + col;
            let c = i32::from(snap[idx]);
            if c == 0 || c == 255 {
                continue;
            }
            let l = if col > 0 { i32::from(snap[idx - 1]) } else { 0 };
            let r = if col + 1 < bmp.w { i32::from(snap[idx + 1]) } else { 0 };
            let t = if row > 0 { i32::from(snap[idx - bmp.w]) } else { 0 };
            let b = if row + 1 < bmp.h { i32::from(snap[idx + bmp.w]) } else { 0 };

            let m4 = l.max(r).max(t).max(b);
            if m4 <= 140 {
                continue;
            }
            let gc = if m4 >= 230 { 256 } else { ((m4 - 140) * 256) / 90 };
            let v = (l.min(r) - c).max(t.min(b) - c);
            let gv = if v > 0 {
                let g = 256 - ((v * 230_272) >> 16);
                if g <= 0 { continue; }
                g
            } else {
                256
            };

            let px_center = (bmp.x0 + col as i32) as f64 + 0.5;
            let u_f = ((px_center - (out_min_x + dx)) / span_x * 7.0).clamp(0.0, 7.0);
            let gx0 = (u_f.floor() as usize).min(6);
            let gx1 = gx0 + 1;
            let fx = ((u_f - gx0 as f64) * 256.0).round() as i32;

            let c00 = i32::from(grid[gy0 * 8 + gx0]);
            let c10 = i32::from(grid[gy0 * 8 + gx1]);
            let c01 = i32::from(grid[gy1 * 8 + gx0]);
            let c11 = i32::from(grid[gy1 * 8 + gx1]);
            let top = c00 + (((c10 - c00) * fx) >> 8);
            let bot = c01 + (((c11 - c01) * fx) >> 8);
            let val = top + (((bot - top) * fy) >> 8);
            let g_need = val + (val >> 7);
            if g_need <= 0 {
                continue;
            }
            let conc = (c * (255 - c) + 127) / 255;
            let guard_q8 = (((gv * gc) >> 8) * g_need) >> 8;
            let boost = (eff_q8 * guard_q8 * conc + 32_768) >> 16;
            buf[idx] = (c + boost).min(255) as u8;
        }
    }
}

fn ink_bbox(bmp: &GlyphBmp) -> (usize, usize, usize, usize) {
    let (mut x0, mut x1, mut y0, mut y1) = (bmp.w, 0usize, bmp.h, 0usize);
    for y in 0..bmp.h {
        for x in 0..bmp.w {
            if bmp.cov[y * bmp.w + x] != 0 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    (x0, x1, y0, y1)
}

fn cv_pct(vals: &[f64]) -> f64 {
    if vals.len() < 2 {
        return 0.0;
    }
    let m = vals.iter().sum::<f64>() / vals.len() as f64;
    if m.abs() < 1e-9 {
        return 0.0;
    }
    let var = vals.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / vals.len() as f64;
    100.0 * var.sqrt() / m
}

fn audit_phase_grid_mapping(
    out_dir: &Path,
    inter: &FontRef<'_>,
    serif: &FontRef<'_>,
    cjk_serif_jp: &FontRef<'_>,
) {
    println!("\n=== PART B: PHASE-DEPENDENT 8x8 AUTHORITY-GRID MAPPING AUDIT (16 PHASES) ===");
    let thin_coords = wght_coords(inter, 200.0);
    let cases: Vec<(&str, &FontRef<'_>, &[NormalizedCoord], &str, f32)> = vec![
        ("InterReg_14", inter, &[], "Hegao8sWm", 14.0),
        ("InterReg_24", inter, &[], "Hegao8sWm", 24.0),
        ("InterThin200_24", inter, &thin_coords, "Hegao8sWm", 24.0),
        ("SourceSerif4_14", serif, &[], "HegaoRQW", 14.0),
        ("SourceSerif4_24", serif, &[], "HegaoRQW", 24.0),
        ("CJKSerifDense_14", cjk_serif_jp, &[], "鬱響鷹龍鑑", 14.0),
        ("CJKSerifDense_24", cjk_serif_jp, &[], "鬱響鷹龍鑑", 24.0),
    ];

    let mut csv = String::from(
        "case,ppem,glyphs,ink_bbox_span_jump_glyph_pct,max_grid_cell_shift,max_cov_diff_u8,mean_abs_edge_diff_u8,phase16_ink_cv_inkbbox_pct,phase16_ink_cv_outlinebbox_pct\n",
    );
    let mut sc = PgocScratch::new();

    for (name, font, coords, chars, ppem) in cases {
        let cm = font.charmap();
        let params = PgocParams::auto_need_v2().with_ppem(f64::from(ppem));
        let mut n_glyphs = 0usize;
        let mut n_jumped = 0usize;
        let mut max_cell_shift = 0.0f64;
        let mut max_cov_diff = 0u8;
        let mut sum_edge_diff = 0.0f64;
        let mut cnt_edge_px = 0usize;
        let mut cvs_ink = Vec::new();
        let mut cvs_out = Vec::new();

        for ch in chars.chars() {
            let Some(gid) = cm.map(ch) else { continue };
            let cs = extract_contours(font, gid, ppem, coords);
            let res = compensate_in_scratch(&cs, &params, &mut sc).expect("v2");
            let Some(grid) = sc.local_need_grid().copied() else { continue };
            let mut fp = FlattenPen::new();
            fp.replay_cmds(sc.output_commands());
            if fp.segs.is_empty() { continue; }
            n_glyphs += 1;

            let mut spans_x = Vec::with_capacity(16);
            let mut spans_y = Vec::with_capacity(16);
            let mut inks_inkbbox = Vec::with_capacity(16);
            let mut inks_outbbox = Vec::with_capacity(16);

            for py in 0..4 {
                for px in 0..4 {
                    let dx = px as f64 * 0.25;
                    let dy = py as f64 * 0.25;
                    let x0 = (fp.min_x + dx).floor() as i32 - 1;
                    let x1 = (fp.max_x + dx).ceil() as i32 + 1;
                    let y_bot = (fp.min_y + dy).floor() as i32 - 1;
                    let y_top = (fp.max_y + dy).ceil() as i32 + 1;
                    let w = (x1 - x0).max(1) as usize;
                    let base = rasterize_segs_topdown(&fp.segs, x0, y_bot, y_top, w, dx, dy);

                    let (bx0, bx1, by0, by1) = ink_bbox(&base);
                    if bx0 > bx1 || by0 > by1 { continue; }
                    let sx = (bx1 - bx0).max(1);
                    let sy = (by1 - by0).max(1);
                    spans_x.push(sx);
                    spans_y.push(sy);

                    // Compute max grid-coordinate shift between ink-bbox mapping and exact continuous outline-bbox mapping
                    let out_sx = (fp.max_x - fp.min_x).max(1e-4);
                    let out_sy = (fp.max_y - fp.min_y).max(1e-4);
                    for row in by0..=by1 {
                        let v_ink = ((row - by0) as f64 / sy as f64) * 7.0;
                        let py_c = (base.y_top - 1 - row as i32) as f64 + 0.5;
                        let v_out = (((fp.max_y + dy) - py_c) / out_sy * 7.0).clamp(0.0, 7.0);
                        max_cell_shift = max_cell_shift.max((v_ink - v_out).abs());
                    }
                    for col in bx0..=bx1 {
                        let u_ink = ((col - bx0) as f64 / sx as f64) * 7.0;
                        let px_c = (base.x0 + col as i32) as f64 + 0.5;
                        let u_out = ((px_c - (fp.min_x + dx)) / out_sx * 7.0).clamp(0.0, 7.0);
                        max_cell_shift = max_cell_shift.max((u_ink - u_out).abs());
                    }

                    // Run frozen ink-bbox polish vs proposed continuous outline-bbox polish
                    let mut pol_ink = base.cov.clone();
                    polish_grayscale_bitmap(&mut pol_ink, base.w, base.h, base.w, &params, res.coverage_auth, &mut sc);

                    let mut pol_out = base.cov.clone();
                    polish_with_continuous_outline_bbox(
                        &mut pol_out, &base, &grid, res.coverage_auth, &params,
                        fp.min_x, fp.max_x, fp.min_y, fp.max_y, dx, dy,
                    );

                    for i in 0..base.cov.len() {
                        let d = pol_ink[i].abs_diff(pol_out[i]);
                        max_cov_diff = max_cov_diff.max(d);
                        if base.cov[i] > 0 && base.cov[i] < 255 {
                            sum_edge_diff += f64::from(d);
                            cnt_edge_px += 1;
                        }
                    }
                    inks_inkbbox.push(pol_ink.iter().map(|&v| f64::from(v) / 255.0).sum::<f64>());
                    inks_outbbox.push(pol_out.iter().map(|&v| f64::from(v) / 255.0).sum::<f64>());
                }
            }

            let jumped_x = spans_x.iter().min() != spans_x.iter().max();
            let jumped_y = spans_y.iter().min() != spans_y.iter().max();
            if jumped_x || jumped_y {
                n_jumped += 1;
            }
            cvs_ink.push(cv_pct(&inks_inkbbox));
            cvs_out.push(cv_pct(&inks_outbbox));
        }

        let jump_pct = 100.0 * n_jumped as f64 / n_glyphs.max(1) as f64;
        let mean_edge_diff = sum_edge_diff / cnt_edge_px.max(1) as f64;
        let cv_ink = cvs_ink.iter().sum::<f64>() / cvs_ink.len().max(1) as f64;
        let cv_out = cvs_out.iter().sum::<f64>() / cvs_out.len().max(1) as f64;
        csv.push_str(&format!(
            "{name},{ppem:.0},{n_glyphs},{jump_pct:.1},{max_cell_shift:.3},{max_cov_diff},{mean_edge_diff:.3},{cv_ink:.3},{cv_out:.3}\n"
        ));
        println!(
            "  {name:<18} span_jump={jump_pct:5.1}% | max_grid_shift={max_cell_shift:.2} cells | max_dpx={max_cov_diff:2}/255 (mean_edge={mean_edge_diff:.2}) | CV: inkbbox={cv_ink:.2}% vs outbbox={cv_out:.2}%"
        );
    }

    fs::write(out_dir.join("phase_grid_mapping_audit.csv"), csv).expect("write phase_grid_mapping_audit.csv");
}

// ===============================================================================================
// PART C: PER-GLYPH DENSE CJK LIMITATIONS BREAKDOWN
// ===============================================================================================
fn count_self_isects(cmds: &[ContourCmd]) -> usize {
    let mut fp = FlattenPen::new();
    fp.replay_cmds(cmds);
    let n = fp.segs.len();
    if n < 4 { return 0; }
    let mut hits = 0usize;
    for i in 0..n {
        let a = fp.segs[i];
        for j in (i + 2)..n {
            if i == 0 && j + 1 == n { continue; }
            let b = fp.segs[j];
            if (a.x0 - b.x0).hypot(a.y0 - b.y0) < 1e-4
                || (a.x0 - b.x1).hypot(a.y0 - b.y1) < 1e-4
                || (a.x1 - b.x0).hypot(a.y1 - b.y0) < 1e-4
                || (a.x1 - b.x1).hypot(a.y1 - b.y1) < 1e-4
            {
                continue;
            }
            let (rx, ry) = (a.x1 - a.x0, a.y1 - a.y0);
            let (sx, sy) = (b.x1 - b.x0, b.y1 - b.y0);
            let denom = rx * sy - ry * sx;
            if denom.abs() < 1e-9 { continue; }
            let (qpx, qpy) = (b.x0 - a.x0, b.y0 - a.y0);
            let t = (qpx * sy - qpy * sx) / denom;
            let u = (qpx * ry - qpy * rx) / denom;
            if t > 0.02 && t < 0.98 && u > 0.02 && u < 0.98 {
                hits += 1;
            }
        }
    }
    hits
}

fn count_counter_open(bmp: &GlyphBmp) -> usize {
    if bmp.w < 3 || bmp.h < 3 { return 0; }
    let mut vis = vec![false; bmp.w * bmp.h];
    let mut st = Vec::with_capacity(bmp.w * bmp.h);
    for x in 0..bmp.w {
        for y in [0usize, bmp.h - 1] {
            let idx = y * bmp.w + x;
            if bmp.cov[idx] < 32 && !vis[idx] { vis[idx] = true; st.push((x, y)); }
        }
    }
    for y in 0..bmp.h {
        for x in [0usize, bmp.w - 1] {
            let idx = y * bmp.w + x;
            if bmp.cov[idx] < 32 && !vis[idx] { vis[idx] = true; st.push((x, y)); }
        }
    }
    while let Some((x, y)) = st.pop() {
        for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
            if nx < bmp.w && ny < bmp.h {
                let ni = ny * bmp.w + nx;
                if !vis[ni] && bmp.cov[ni] < 40 { vis[ni] = true; st.push((nx, ny)); }
            }
        }
    }
    (0..bmp.cov.len()).filter(|&i| !vis[i] && bmp.cov[i] < 128).count()
}

fn audit_cjk_limitations(out_dir: &Path, cjk_serif_jp: &FontRef<'_>) {
    println!("\n=== PART C: PER-GLYPH DENSE CJK SERIF LIMITATIONS AUDIT ===");
    let chars = "鬱響鷹龍鑿灣讀驚警議護讓鑑魔鶴";
    let cm = cjk_serif_jp.charmap();
    let mut sc = PgocScratch::new();
    let mut csv = String::from(
        "char,ppem,contours,stock_counters,auto_counters_pct,v2_counters_pct,stock_isects,auto_isects,v2_isects\n",
    );
    for &ppem in &[14.0f32, 24.0] {
        for ch in chars.chars() {
            let Some(gid) = cm.map(ch) else { continue };
            let cs = extract_contours(cjk_serif_jp, gid, ppem, &[]);
            let n_contours = cs.len();
            let flat_stock: Vec<ContourCmd> = cs.iter().flatten().copied().collect();
            let is_stock = count_self_isects(&flat_stock);

            let _ = compensate_in_scratch(&cs, &PgocParams::auto().with_ppem(f64::from(ppem)), &mut sc);
            let is_auto = count_self_isects(sc.output_commands());
            let _ = compensate_in_scratch(&cs, &PgocParams::auto_need_v2().with_ppem(f64::from(ppem)), &mut sc);
            let is_v2 = count_self_isects(sc.output_commands());

            let b_st = rasterize_glyph(cjk_serif_jp, gid, ppem, &[], PgocMode::Off, 0.0, 0.0, &mut sc);
            let b_au = rasterize_glyph(cjk_serif_jp, gid, ppem, &[], PgocMode::Auto, 0.0, 0.0, &mut sc);
            let b_v2 = rasterize_glyph(cjk_serif_jp, gid, ppem, &[], PgocMode::AutoNeedV2, 0.0, 0.0, &mut sc);

            let c_st = count_counter_open(&b_st);
            let c_au_pct = if c_st > 0 { 100.0 * count_counter_open(&b_au) as f64 / c_st as f64 } else { 100.0 };
            let c_v2_pct = if c_st > 0 { 100.0 * count_counter_open(&b_v2) as f64 / c_st as f64 } else { 100.0 };

            csv.push_str(&format!(
                "{ch},{ppem:.0},{n_contours},{c_st},{c_au_pct:.1},{c_v2_pct:.1},{is_stock},{is_auto},{is_v2}\n"
            ));
            if matches!(ch, '鬱' | '鑿' | '鷹' | '龍' | '鑑') {
                println!(
                    "  '{ch}' {ppem:2.0}ppem (contours={n_contours:2}): counters Auto={c_au_pct:5.1}% V2={c_v2_pct:5.1}% | isects Stock={is_stock} Auto={is_auto:2} V2={is_v2:2}"
                );
            }
        }
    }
    fs::write(out_dir.join("cjk_limitations_detail.csv"), csv).expect("write cjk_limitations_detail.csv");
}

fn main() {
    let out_dir = Path::new("/tmp/clearstem-release-prep/experiments/pgoc/human_eval");
    fs::create_dir_all(out_dir).expect("create human_eval dir");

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
    let cjk_sans_bytes = load_font_bytes(&["/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"]);
    let cjk_serif_bytes = load_font_bytes(&["/usr/share/fonts/noto-cjk/NotoSerifCJK-Regular.ttc"]);

    let inter = FontRef::new(&inter_bytes).expect("inter");
    let serif = FontRef::new(&serif_bytes).expect("serif");
    let mono = FontRef::new(&mono_bytes).expect("mono");
    let cjk_sans_jp = FontRef::from_index(&cjk_sans_bytes, 0).expect("cjk sans jp");
    let cjk_sans_sc = FontRef::from_index(&cjk_sans_bytes, 2).expect("cjk sans sc");
    let cjk_serif_jp = FontRef::from_index(&cjk_serif_bytes, 0).expect("cjk serif jp");
    let cjk_serif_sc = FontRef::from_index(&cjk_serif_bytes, 2).expect("cjk serif sc");
    let cjk_serif_tc = FontRef::from_index(&cjk_serif_bytes, 3).expect("cjk serif tc");

    let mut fonts: HashMap<&str, &FontRef<'_>> = HashMap::new();
    fonts.insert("inter", &inter);
    fonts.insert("serif", &serif);
    fonts.insert("mono", &mono);
    fonts.insert("cjk_sans_jp", &cjk_sans_jp);
    fonts.insert("cjk_sans_sc", &cjk_sans_sc);
    fonts.insert("cjk_serif_jp", &cjk_serif_jp);
    fonts.insert("cjk_serif_sc", &cjk_serif_sc);
    fonts.insert("cjk_serif_tc", &cjk_serif_tc);

    let v2_only = std::env::args().any(|a| a == "--v2-only");
    let v3_only = std::env::args().any(|a| a == "--v3-only");
    if v3_only {
        let plex_sans_bytes = load_font_bytes(&[
            "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/IBMPlexSans-Variable.ttf",
        ]);
        let geist_bytes = load_font_bytes(&[
            "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/Geist-Variable.ttf",
        ]);
        let literata_bytes = load_font_bytes(&[
            "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/Literata-Variable.ttf",
        ]);
        let plex_serif_bytes = load_font_bytes(&[
            "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/IBMPlexSerif-Regular.ttf",
        ]);
        let source_serif_sm_bytes = load_font_bytes(&[
            "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/SourceSerif4SmText-Regular.otf",
        ]);
        let jetbrains_mono_bytes = load_font_bytes(&[
            "/tmp/clearstem-release-prep/experiments/pgoc/webgpu_demo/fonts/JetBrainsMono-Variable.ttf",
        ]);
        let biz_gothic_bytes = load_font_bytes(&[
            "/tmp/clearstem-cjk-ofl/BIZUDPGothic-Regular.ttf",
        ]);
        let biz_mincho_bytes = load_font_bytes(&[
            "/tmp/clearstem-cjk-ofl/BIZUDPMincho-Regular.ttf",
        ]);
        let shippori_mincho_bytes = load_font_bytes(&[
            "/tmp/clearstem-cjk-ofl/ShipporiMincho-Regular.ttf",
        ]);
        let plex_sans = FontRef::new(&plex_sans_bytes).expect("plex_sans");
        let geist = FontRef::new(&geist_bytes).expect("geist");
        let literata = FontRef::new(&literata_bytes).expect("literata");
        let plex_serif = FontRef::new(&plex_serif_bytes).expect("plex_serif");
        let source_serif_sm = FontRef::new(&source_serif_sm_bytes).expect("source_serif_sm");
        let jetbrains_mono = FontRef::new(&jetbrains_mono_bytes).expect("jetbrains_mono");
        let biz_gothic = FontRef::new(&biz_gothic_bytes).expect("biz_gothic");
        let biz_mincho = FontRef::new(&biz_mincho_bytes).expect("biz_mincho");
        let shippori_mincho = FontRef::new(&shippori_mincho_bytes).expect("shippori_mincho");
        fonts.insert("plex_sans", &plex_sans);
        fonts.insert("geist", &geist);
        fonts.insert("literata", &literata);
        fonts.insert("plex_serif", &plex_serif);
        fonts.insert("source_serif_sm", &source_serif_sm);
        fonts.insert("jetbrains_mono", &jetbrains_mono);
        fonts.insert("biz_gothic", &biz_gothic);
        fonts.insert("biz_mincho", &biz_mincho);
        fonts.insert("shippori_mincho", &shippori_mincho);
        generate_public_stimuli_v3(out_dir, &fonts);
    } else if v2_only {
        generate_public_stimuli_v2(out_dir, &fonts);
    } else {
        generate_public_stimuli(out_dir, &fonts);
        generate_public_stimuli_v2(out_dir, &fonts);
        audit_phase_grid_mapping(out_dir, &inter, &serif, &cjk_serif_jp);
        audit_cjk_limitations(out_dir, &cjk_serif_jp);
    }
    println!("\nPUBLIC EVAL PREP COMPLETE -> {}", out_dir.display());
}
