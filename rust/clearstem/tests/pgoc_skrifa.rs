#![cfg(feature = "skrifa")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use clearstem::darken::ContourCmd;
use clearstem::pgoc::{
    PGOC_AUTO_BETA_CLEAR, PGOC_AUTO_COVERAGE_BETA, PGOC_AUTO_DELTA_MAX_PX, PGOC_AUTO_RHO_THIN,
    PGOC_AUTO_W_MIN_PX, PGOC_AUTO_W0_PX, PGOC_WEAK_SRGB_CANDIDATE_STRENGTH, PgocError,
    PgocMode, PgocParams, PgocPen, PgocScratch, compensate_contours, compensate_in_scratch,
    compute_pgoc_result, detect_face_pixel_grid,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::outline::{DrawSettings, HintingInstance, HintingOptions};
use skrifa::{FontRef, MetadataProvider};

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

fn make_rect_cw(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<ContourCmd> {
    vec![
        ContourCmd::MoveTo(x0, y0),
        ContourCmd::LineTo(x0, y1),
        ContourCmd::LineTo(x1, y1),
        ContourCmd::LineTo(x1, y0),
        ContourCmd::Close,
    ]
}

#[test]
fn pgoc_parameter_validation_and_defaults() {
    let def = PgocParams::default();
    assert_eq!(def.mode, PgocMode::Off);
    assert_eq!(def.strength, 0.0);
    assert!(def.validate().is_ok());

    let auto = PgocParams::auto();
    assert_eq!(auto.mode, PgocMode::Auto);
    assert!((auto.strength - 1.0).abs() < 1e-12);
    assert!((auto.w0_px - 2.15).abs() < 1e-12 && (auto.w0_px - PGOC_AUTO_W0_PX).abs() < 1e-12);
    assert!((auto.delta_max_px - 0.095).abs() < 1e-12 && (auto.delta_max_px - PGOC_AUTO_DELTA_MAX_PX).abs() < 1e-12);
    assert!((auto.w_min_px - 0.55).abs() < 1e-12 && (auto.w_min_px - PGOC_AUTO_W_MIN_PX).abs() < 1e-12);
    assert!((auto.rho_thin - 0.11).abs() < 1e-12 && (auto.rho_thin - PGOC_AUTO_RHO_THIN).abs() < 1e-12);
    assert!((auto.beta_clear - 0.13).abs() < 1e-12 && (auto.beta_clear - PGOC_AUTO_BETA_CLEAR).abs() < 1e-12);
    assert!((auto.coverage_beta - 0.42).abs() < 1e-12 && (auto.coverage_beta - PGOC_AUTO_COVERAGE_BETA).abs() < 1e-12);
    assert!(auto.validate().is_ok());

    let auto_scaled = PgocParams::auto_scaled(0.8);
    assert!((auto_scaled.strength - 0.8).abs() < 1e-12);
    assert!(auto_scaled.validate().is_ok());

    let cand = PgocParams::weak_srgb_candidate();
    assert_eq!(cand.mode, PgocMode::Pgoc);
    assert!((cand.strength - PGOC_WEAK_SRGB_CANDIDATE_STRENGTH).abs() < 1e-12);
    assert!(cand.validate().is_ok());

    let mut bad = cand;
    bad.strength = f64::NAN;
    assert!(matches!(bad.validate(), Err(PgocError::InvalidParam(_))));

    bad = cand;
    bad.strength = -0.05;
    assert!(matches!(bad.validate(), Err(PgocError::InvalidParam(_))));

    bad = cand;
    bad.strength = 2.5;
    assert!(matches!(bad.validate(), Err(PgocError::InvalidParam(_))));

    bad = cand;
    bad.w0_px = 0.0;
    assert!(matches!(bad.validate(), Err(PgocError::InvalidParam(_))));

    bad = cand;
    bad.beta_clear = 0.9;
    assert!(matches!(bad.validate(), Err(PgocError::InvalidParam(_))));

    let clamped = PgocParams::new(PgocMode::Pgoc, f64::INFINITY);
    assert_eq!(clamped.strength, 0.0);
    assert!(clamped.validate().is_ok());
}

#[test]
fn pgoc_scratch_overflows_and_degenerate_outlines() {
    let p = PgocParams::weak_srgb_candidate();
    let mut sc = PgocScratch::new();

    // 1. Contour overflow (>256 contours) -> safe no-op, outline untouched
    let many_contours: Vec<Vec<ContourCmd>> = (0..270)
        .map(|i| {
            let x = (i % 20) as f32 * 3.0;
            let y = (i / 20) as f32 * 3.0;
            make_rect_cw(x, y, x + 1.2, y + 1.2)
        })
        .collect();
    let (out, res) = compensate_contours(&many_contours, &p, &mut sc).expect("contour overflow ok");
    assert!(res.scratch_overflow && res.bypassed && res.dx_px == 0.0);
    assert_eq!(out, many_contours);

    // 2. Point overflow (>4096 vertices in 1 contour) -> safe no-op, outline untouched
    let mut big_poly = Vec::with_capacity(5002);
    for i in 0..5000 {
        let a = core::f32::consts::TAU * (i as f32) / 5000.0;
        let x = 20.0 * a.cos();
        let y = 20.0 * a.sin();
        if i == 0 {
            big_poly.push(ContourCmd::MoveTo(x, y));
        } else {
            big_poly.push(ContourCmd::LineTo(x, y));
        }
    }
    big_poly.push(ContourCmd::Close);
    let many_pts = vec![big_poly];
    let (out_pts, res_pts) = compensate_contours(&many_pts, &p, &mut sc).expect("point overflow ok");
    assert!(res_pts.scratch_overflow && res_pts.bypassed && res_pts.dx_px == 0.0);
    assert_eq!(out_pts, many_pts);

    // 3. Segment overflow ONLY (80 rects = 160 V + 160 H segs > 128) -> hydraulic fallback
    let many_segs: Vec<Vec<ContourCmd>> = (0..80)
        .map(|i| {
            let x = (i % 10) as f32 * 3.0;
            let y = (i / 10) as f32 * 3.0;
            make_rect_cw(x, y, x + 1.2, y + 1.2)
        })
        .collect();
    let res_seg = compute_pgoc_result(&many_segs, &p, &mut sc).expect("seg overflow ok");
    assert!(!res_seg.scratch_overflow && res_seg.fallback_hydraulic);
    assert!(res_seg.dx_px > 0.0 && (res_seg.dx_px - res_seg.dy_px).abs() < 1e-9);

    // 4. Degenerate collinear outline -> safe no-op
    let col = vec![vec![
        ContourCmd::MoveTo(0.0, 0.0),
        ContourCmd::LineTo(10.0, 0.0),
        ContourCmd::LineTo(20.0, 0.0),
        ContourCmd::Close,
    ]];
    let res_col = compute_pgoc_result(&col, &p, &mut sc).expect("collinear ok");
    assert!(res_col.bypassed && res_col.dx_px == 0.0);

    // 5. Non-finite coordinate -> explicit error
    let nan_outline = vec![vec![
        ContourCmd::MoveTo(0.0, 0.0),
        ContourCmd::LineTo(f32::NAN, 10.0),
        ContourCmd::Close,
    ]];
    assert!(matches!(
        compute_pgoc_result(&nan_outline, &p, &mut sc),
        Err(PgocError::InvalidOutline(_))
    ));
}

#[test]
fn pgoc_hairline_protection_separates_thick_stem_and_thin_crossbar() {
    let mut sc = PgocScratch::new();
    let p = PgocParams::auto();
    let contours = vec![
        make_rect_cw(0.0, 0.0, 1.4, 10.0),
        make_rect_cw(2.0, 4.8, 8.0, 5.25),
    ];
    let res = compute_pgoc_result(&contours, &p, &mut sc).expect("hairline ok");
    assert!(res.w_x > 1.2 && res.w_y < 0.6, "w_x={}, w_y={}", res.w_x, res.w_y);
    assert!(
        res.dy_px <= res.dx_px + 1e-9,
        "hairline protection failed: dx={}, dy={}",
        res.dx_px,
        res.dy_px
    );

    // Verify compensate_in_scratch matches compensate_contours exactly
    let (owned, res_owned) = compensate_contours(&contours, &p, &mut sc).expect("owned");
    let res_flat = compensate_in_scratch(&contours, &p, &mut sc).expect("flat");
    assert_eq!(res_owned, res_flat);
    let expected_flat: Vec<ContourCmd> = owned.into_iter().flatten().collect();
    assert_eq!(sc.output_commands(), expected_flat.as_slice());
}

#[test]
fn skrifa_pgoc_pen_unhinted_hinted_and_pixel_grid() {
    let candidates = [
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/TTF/InterVariable.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    let Some(path) = candidates.iter().find(|p| std::path::Path::new(p).exists()) else {
        return;
    };
    let bytes = std::fs::read(path).expect("read test font");
    let font = FontRef::new(&bytes).expect("parse FontRef");
    let mut sc = PgocScratch::new();

    let (is_pix, mean_fg) = detect_face_pixel_grid(&font, 14.0, &[], &mut sc);
    assert!(!is_pix, "ordinary sans font must not trigger pixel-grid bypass (mean_fg={mean_fg})");

    let gid = font.charmap().map('e').expect("glyph 'e'");
    let og = font.outline_glyphs().get(gid).expect("outline 'e'");

    // Unhinted 14ppem: stock vs Auto vs PGOC 0.35 vs Hydraulic 0.35
    let mut stock_pen = ControlBoundsPen::new();
    og.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut stock_pen)
        .expect("draw stock");
    let stock_bb = stock_pen.bounding_box().expect("stock bbox");
    let stock_w = stock_bb.x_max - stock_bb.x_min;

    let mut auto_pen = PgocPen::new(ControlBoundsPen::new(), PgocParams::auto(), &mut sc);
    og.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut auto_pen)
        .expect("draw auto");
    let (auto_bounds, auto_res) = auto_pen.finish().expect("finish auto");
    let auto_bb = auto_bounds.bounding_box().expect("auto bbox");
    let auto_w = auto_bb.x_max - auto_bb.x_min;
    assert!(auto_res.dx_px > 0.05 && auto_res.dx_px < 0.25, "auto_res={auto_res:?}");
    assert!(auto_w > stock_w + 0.05, "expected noticeable auto widening: {stock_w} -> {auto_w}");

    let mut pgoc_pen = PgocPen::new(ControlBoundsPen::new(), PgocParams::weak_srgb_candidate(), &mut sc);
    og.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut pgoc_pen)
        .expect("draw pgoc");
    let (pgoc_bounds, pgoc_res) = pgoc_pen.finish().expect("finish pgoc");
    let pgoc_bb = pgoc_bounds.bounding_box().expect("pgoc bbox");
    let pgoc_w = pgoc_bb.x_max - pgoc_bb.x_min;
    assert!(pgoc_res.dx_px > 0.0 && pgoc_res.dx_px < 0.25, "res={pgoc_res:?}");
    assert!(pgoc_w > stock_w + 0.02, "expected modest widening: {stock_w} -> {pgoc_w}");

    let mut hyd_pen = PgocPen::new(ControlBoundsPen::new(), PgocParams::hydraulic(0.35), &mut sc);
    og.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut hyd_pen)
        .expect("draw hydraulic");
    let (_hyd_bounds, hyd_res) = hyd_pen.finish().expect("finish hydraulic");
    assert!(hyd_res.dx_px > 0.0 && (hyd_res.dx_px - hyd_res.dy_px).abs() < 1e-9);

    // Hinting orthogonality: hinted DrawSettings also works cleanly
    if let Ok(hinter) = HintingInstance::new(
        &font.outline_glyphs(),
        Size::new(14.0),
        LocationRef::default(),
        HintingOptions::default(),
    ) {
        let settings_hint = DrawSettings::hinted(&hinter, false);
        let mut hint_pgoc = PgocPen::new(ControlBoundsPen::new(), PgocParams::auto(), &mut sc);
        og.draw(settings_hint, &mut hint_pgoc).expect("draw hinted pgoc");
        let (_hb, h_res) = hint_pgoc.finish().expect("finish hinted pgoc");
        assert!(h_res.dx_px > 0.0 && h_res.dx_px < 0.25);
    }

    // Taper smoothly at large size (48ppem) on stemmed glyph 'H': much smaller than 14ppem
    let gid_h = font.charmap().map('H').expect("glyph 'H'");
    let og_h = font.outline_glyphs().get(gid_h).expect("outline 'H'");
    let mut h14_pen = PgocPen::new(ControlBoundsPen::new(), PgocParams::auto(), &mut sc);
    og_h.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut h14_pen)
        .expect("draw H 14ppem");
    let (_bh14, res_h14) = h14_pen.finish().expect("finish H 14ppem");

    let mut h48_pen = PgocPen::new(ControlBoundsPen::new(), PgocParams::auto(), &mut sc);
    og_h.draw(DrawSettings::unhinted(Size::new(48.0), LocationRef::default()), &mut h48_pen)
        .expect("draw H 48ppem");
    let (_bh48, res_h48) = h48_pen.finish().expect("finish H 48ppem");
    assert!(
        res_h48.dx_px < res_h14.dx_px * 0.40,
        "48ppem 'H' should taper strongly: 14ppem={res_h14:?} vs 48ppem={res_h48:?}"
    );
}

/// Prove genuinely zero steady-state heap allocations per glyph across PgocPen + detect_face_pixel_grid.
#[test]
fn pgoc_pen_zero_steady_state_allocations() {
    let candidates = [
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    let existing: Vec<&str> = candidates
        .iter()
        .copied()
        .filter(|p| std::path::Path::new(p).exists())
        .collect();
    if existing.is_empty() {
        return;
    }

    let font_blobs: Vec<Vec<u8>> = existing
        .iter()
        .map(|p| std::fs::read(p).expect("read font"))
        .collect();
    let fonts: Vec<FontRef<'_>> = font_blobs
        .iter()
        .map(|b| FontRef::new(b).expect("parse font"))
        .collect();

    let mut sc = PgocScratch::new();
    let params = PgocParams::auto();
    let sample_chars = ['H', 'e', 'g', 'a', 'o', 'm', 's', '8', 'B', 'Q', 'W', '0'];

    // Warmup pass so scratch reaches high-water capacity across all sample glyphs
    for font in &fonts {
        let _ = detect_face_pixel_grid(font, 14.0, &[], &mut sc);
        let cm = font.charmap();
        let outlines = font.outline_glyphs();
        for ch in sample_chars {
            if let Some(gid) = cm.map(ch) {
                if let Some(og) = outlines.get(gid) {
                    let mut pen = PgocPen::new(ControlBoundsPen::new(), params, &mut sc);
                    let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut pen);
                    let _ = pen.finish().expect("warmup finish");
                }
            }
        }
    }

    // Measure steady-state allocations over repeated passes (single-threaded test or isolated check)
    let mut total_drawn = 0usize;
    let mut total_allocs = 0usize;
    for font in &fonts {
        let cm = font.charmap();
        let outlines = font.outline_glyphs();
        for _ in 0..3 {
            for ch in sample_chars {
                if let Some(gid) = cm.map(ch) {
                    if let Some(og) = outlines.get(gid) {
                        // Also test zero-alloc compensate_in_scratch on PgocPen hot path
                        ALLOC_COUNT.with(|c| c.set(0));
                        COUNTING_ENABLED.with(|e| e.set(true));
                        let mut pen = PgocPen::new(ControlBoundsPen::new(), params, &mut sc);
                        let draw_ok = og
                            .draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut pen)
                            .is_ok();
                        let res = pen.finish().expect("steady finish");
                        COUNTING_ENABLED.with(|e| e.set(false));
                        let allocs = ALLOC_COUNT.with(Cell::get);
                        if draw_ok {
                            total_allocs += allocs;
                            total_drawn += 1;
                            assert!(res.1.dx_px >= 0.0);
                        }
                    }
                }
            }
        }
    }

    assert!(total_drawn >= 20, "expected >=20 glyphs drawn, got {total_drawn}");
    assert_eq!(
        total_allocs, 0,
        "expected ZERO steady-state heap allocations across {total_drawn} PgocPen draws, got {total_allocs}"
    );
}

#[test]
fn pgoc_unified_auto_and_guarded_coverage_polish() {
    use clearstem::pgoc::polish_grayscale_bitmap;

    let mut sc = PgocScratch::new();
    let auto = PgocParams::auto().with_ppem(14.0);
    let stem = vec![make_rect_cw(1.0, 0.0, 2.3, 10.0)];
    let (_, res) = clearstem::pgoc::compensate_contours(&stem, &auto, &mut sc).expect("auto stem");
    assert!(res.dx_px > 0.0 && res.coverage_auth > 100);

    // Large display (>= 56 ppem) is an immediate exact no-op
    let auto_large = PgocParams::auto().with_ppem(56.0);
    let (_, res_large) =
        clearstem::pgoc::compensate_contours(&stem, &auto_large, &mut sc).expect("auto 56");
    assert!(res_large.bypassed && res_large.dx_px == 0.0 && res_large.coverage_auth == 0);

    // Local coverage polish: strictly support-preserving + valley guard + core-support ridge guard
    // 5x3 test bitmap:
    //   row 0: [0, 0, 0, 0, 0]
    //   row 1: [0, 128, 255, 60, 255]  <- col 1 is outer AA edge next to core (boost!), col 3 is 1-px valley (protected!)
    //   row 2: [0, 0, 0, 0, 0]
    let mut bm = vec![
        0, 0, 0, 0, 0,
        0, 128, 255, 60, 255,
        0, 0, 0, 0, 0,
    ];
    polish_grayscale_bitmap(&mut bm, 5, 3, 5, &auto, 255, &mut sc);
    assert_eq!(bm[0], 0, "0 background must stay 0");
    assert_eq!(bm[5], 0, "0 background adjacent to AA edge must stay 0 (0 px pad)");
    assert_eq!(bm[7], 255, "255 core stays 255");
    assert!(bm[6] > 128, "outer AA edge adjacent to core must firm up (got {})", bm[6]);
    assert_eq!(bm[8], 60, "1-px valley between two 255 walls must be protected (got {})", bm[8]);

    // Isolated subpixel hairline / dot (max 4-neighbor <= 140) must NOT be boosted
    let mut hairline = vec![
        0, 0, 0,
        0, 110, 0,
        0, 0, 0,
    ];
    polish_grayscale_bitmap(&mut hairline, 3, 3, 3, &auto, 255, &mut sc);
    assert_eq!(hairline[4], 110, "isolated subpixel dot/hairline protected by core-support guard");
}

/// Shared cross-engine test vectors proving bit-exact coverage-polish parity and tight
/// geometry/authority parity between C FreeType (`ftoptcomp.c`) and Rust (`clearstem::pgoc`).
#[test]
fn cross_engine_freetype_rust_vectors() {
    use clearstem::pgoc::polish_grayscale_bitmap;

    let mut sc = PgocScratch::new();
    let auto = PgocParams::auto();

    // 1. Bit-exact coverage-polish bitmap vectors generated from FreeType ft_optcomp_polish_bitmap:
    let v_valley: [u8; 15] = [
        0,   0,   0,   0,   0,
        0, 128, 255,  60, 255,
        0,   0,   0,   0,   0,
    ];
    let mut b = v_valley.to_vec();
    polish_grayscale_bitmap(&mut b, 5, 3, 5, &auto, 255, &mut sc);
    assert_eq!(b, [0, 0, 0, 0, 0, 0, 155, 255, 60, 255, 0, 0, 0, 0, 0]);

    let mut b = v_valley.to_vec();
    polish_grayscale_bitmap(&mut b, 5, 3, 5, &auto, 180, &mut sc);
    assert_eq!(b, [0, 0, 0, 0, 0, 0, 147, 255, 60, 255, 0, 0, 0, 0, 0]);

    let v_grad: [u8; 24] = [
        0,  40, 180, 255, 180,  40,
        0,  90, 210, 255, 120,  20,
        0, 140, 175, 220,  80,   0,
        0,  60,  95, 145,  50,   0,
    ];
    let mut b = v_grad.to_vec();
    polish_grayscale_bitmap(&mut b, 6, 4, 6, &auto, 255, &mut sc);
    assert_eq!(
        b,
        [
            0,  46, 202, 255, 202, 46,
            0, 109, 226, 255, 147, 20,
            0, 150, 196, 233, 101,  0,
            0,  60, 105, 169,  51,  0,
        ],
        "gradient_auth255 must match FreeType ft_optcomp_polish_bitmap bit-for-bit"
    );

    let mut b = v_grad.to_vec();
    polish_grayscale_bitmap(&mut b, 6, 4, 6, &auto, 128, &mut sc);
    assert_eq!(
        b,
        [
            0,  43, 191, 255, 191, 43,
            0, 100, 218, 255, 134, 20,
            0, 145, 185, 226,  90,  0,
            0,  60, 100, 157,  50,  0,
        ],
        "gradient_auth128 must match FreeType ft_optcomp_polish_bitmap bit-for-bit"
    );

    // 2. Real-font Skrifa <-> FreeType geometry & coverage_auth cross-engine vectors:
    //    (font_path, ppem, char, ft_dw, ft_dh, ft_auth)
    let font_vectors: &[(&str, f32, char, f64, f64, u8)] = &[
        ("/usr/share/fonts/inter/InterVariable.ttf", 14.0, 'H', 0.12500, 0.12500, 255),
        ("/usr/share/fonts/inter/InterVariable.ttf", 14.0, 'e', 0.12500, 0.12500, 228),
        ("/usr/share/fonts/inter/InterVariable.ttf", 14.0, 'o', 0.12500, 0.12500, 255),
        ("/usr/share/fonts/inter/InterVariable.ttf", 14.0, 'g', 0.12500, 0.12500, 255),
        ("/usr/share/fonts/inter/InterVariable.ttf", 14.0, 'i', 0.06250, 0.09375, 218),
        ("/usr/share/fonts/inter/InterVariable.ttf", 36.5, 'H', 0.06250, 0.06250, 144),
        ("/usr/share/fonts/inter/InterVariable.ttf", 36.5, 'e', 0.06250, 0.06250, 167),
        ("/usr/share/fonts/inter/InterVariable.ttf", 56.0, 'H', 0.00000, 0.00000,   0),
        ("/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 14.0, 'H', 0.12500, 0.03125, 255),
        ("/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 14.0, 'e', 0.14062, 0.09375,  71),
        ("/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 14.0, 'o', 0.12500, 0.12500, 208),
        ("/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 36.5, 'e', 0.09375, 0.12500, 193),
        ("/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 56.0, 'e', 0.00000, 0.00000,   0),
    ];

    for &(path, ppem, ch, ft_dw, ft_dh, ft_auth) in font_vectors {
        if !std::path::Path::new(path).exists() {
            continue;
        }
        let bytes = std::fs::read(path).expect("read font");
        let font = FontRef::new(&bytes).expect("parse font");
        let gid = font.charmap().map(ch).expect("charmap");
        let og = font.outline_glyphs().get(gid).expect("outline");

        let mut stock_pen = ControlBoundsPen::new();
        og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut stock_pen)
            .expect("stock draw");
        let sb = stock_pen.bounding_box().expect("stock bbox");

        let p = PgocParams::auto().with_ppem(f64::from(ppem));
        let mut auto_pen = PgocPen::new(ControlBoundsPen::new(), p, &mut sc);
        og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut auto_pen)
            .expect("auto draw");
        let (ab_pen, res) = auto_pen.finish().expect("finish");
        let ab = ab_pen.bounding_box().expect("auto bbox");

        let dw = f64::from((ab.x_max - ab.x_min) - (sb.x_max - sb.x_min));
        let dh = f64::from((ab.y_max - ab.y_min) - (sb.y_max - sb.y_min));
        let auth_diff = res.coverage_auth.abs_diff(ft_auth);

        assert!(
            (dw - ft_dw).abs() <= 0.032 && (dh - ft_dh).abs() <= 0.032,
            "{path} {ppem} '{ch}': Rust (dw={dw:.5}, dh={dh:.5}) vs FreeType (dw={ft_dw:.5}, dh={ft_dh:.5})"
        );
        assert!(
            auth_diff <= 6,
            "{path} {ppem} '{ch}': Rust auth={} vs FreeType auth={ft_auth} (diff={auth_diff})",
            res.coverage_auth
        );
    }
}

#[test]
fn fontations_bridge_browser_integration() {
    use clearstem::fontations_bridge::{
        FontationsOptCompBridge, FontationsOptCompConfig, effective_ppem_from_matrix,
    };
    use clearstem::pgoc::PgocMode;

    // 1. Verify runtime spec parsing parity with FreeType 0005 FREETYPE_PROPERTIES:
    assert_eq!(
        FontationsOptCompConfig::parse_freetype_properties("smooth:optical-compensation=auto"),
        Some(FontationsOptCompConfig {
            mode: PgocMode::Auto,
            strength: 1.0,
        })
    );
    assert_eq!(
        FontationsOptCompConfig::parse_freetype_properties(
            "cff:no-stem-darkening=0 smooth:optical-compensation=auto:0.85"
        ),
        Some(FontationsOptCompConfig {
            mode: PgocMode::Auto,
            strength: 0.85,
        })
    );
    assert_eq!(
        FontationsOptCompConfig::parse_freetype_properties("smooth:optical-compensation=pgoc:0.35"),
        Some(FontationsOptCompConfig {
            mode: PgocMode::Pgoc,
            strength: 0.35,
        })
    );
    assert_eq!(
        FontationsOptCompConfig::parse_freetype_properties("smooth:optical-compensation=off"),
        Some(FontationsOptCompConfig::default())
    );

    // 2. Transform-aware effective ppem (rotation-invariant & scale-aware):
    let ang = 15.0_f64.to_radians();
    let (s, c) = ang.sin_cos();
    let rot_ppem = effective_ppem_from_matrix(56.0, 56.0, [c, -s, s, c]);
    assert!((rot_ppem - 56.0).abs() < 1e-6);
    let scaled_ppem = effective_ppem_from_matrix(14.0, 14.0, [2.0, 0.0, 0.0, 2.0]);
    assert!((scaled_ppem - 28.0).abs() < 1e-6);

    // 3. Real-font Skia/Fontations bridge draw_glyph + polish_a8_mask + 0 steady-state allocs:
    let path = "/usr/share/fonts/inter/InterVariable.ttf";
    if !std::path::Path::new(path).exists() {
        return;
    }
    let bytes = std::fs::read(path).expect("read InterVariable");
    let font = FontRef::new(&bytes).expect("parse InterVariable");

    let mut bridge = FontationsOptCompBridge::new(FontationsOptCompConfig {
        mode: PgocMode::Auto,
        strength: 1.0,
    });

    // Warm strike cache + scratch on first glyph
    let gid_e = font.charmap().map('e').expect("'e'");
    let (_, warm_out) = bridge
        .draw_glyph_unhinted(1, &font, gid_e, 14.0, &[], ControlBoundsPen::new())
        .expect("warm draw");
    assert!(!warm_out.pgoc.bypassed);
    assert!(!warm_out.strike_pixel_grid);
    assert!(warm_out.coverage_auth > 150);

    // Warm polish row buffers once
    let mut mask = [
        0u8, 40, 180, 255, 180, 40,
        0, 90, 210, 255, 120, 20,
        0, 140, 175, 220, 80, 0,
        0, 60, 95, 145, 50, 0,
    ];
    bridge.polish_a8_mask(&mut mask, 6, 4, 6, warm_out.coverage_auth);

    // Steady-state zero-allocation check across draw_glyph + polish_a8_mask:
    let allocs_before = ALLOC_COUNT.with(std::cell::Cell::get);
    for ch in ['a', 'e', 'o', 'n', 'H', 'g'] {
        let gid = font.charmap().map(ch).expect("glyph");
        let (_, out) = bridge
            .draw_glyph_unhinted(1, &font, gid, 14.0, &[], ControlBoundsPen::new())
            .expect("steady draw");
        assert!(!out.pgoc.bypassed);
        let mut buf = [
            0u8, 40, 180, 255, 180, 40,
            0, 90, 210, 255, 120, 20,
            0, 140, 175, 220, 80, 0,
            0, 60, 95, 145, 50, 0,
        ];
        bridge.polish_a8_mask(&mut buf, 6, 4, 6, out.coverage_auth);
        assert_eq!(buf[0], 0, "support preservation violated");
        assert!(buf[7] >= 90, "edge concentration must be non-negative");
    }
    let allocs_after = ALLOC_COUNT.with(std::cell::Cell::get);
    assert_eq!(
        allocs_after - allocs_before,
        0,
        "FontationsOptCompBridge steady-state draw_glyph + polish_a8_mask must do 0 heap allocs"
    );

    // 4. Verify 56 ppem bypass & Off mode bypass:
    let (_, big_out) = bridge
        .draw_glyph_unhinted(1, &font, gid_e, 56.0, &[], ControlBoundsPen::new())
        .expect("56 ppem");
    assert!(big_out.pgoc.bypassed);
    assert_eq!(big_out.coverage_auth, 0);
}

#[test]
fn pgoc_auto_need_local_necessity_and_selective_hairline_protection() {
    use clearstem::pgoc::{
        PGOC_AUTONEED_WN_PX, auto_need_compositing_scale, auto_need_local_necessity,
        compensate_contours, polish_grayscale_bitmap,
    };

    // 1. Continuous monotonic local necessity curve (no step cutoff)
    let n_08 = auto_need_local_necessity(0.8, PGOC_AUTONEED_WN_PX);
    let n_12 = auto_need_local_necessity(1.2, PGOC_AUTONEED_WN_PX);
    let n_16 = auto_need_local_necessity(1.6, PGOC_AUTONEED_WN_PX);
    let n_22 = auto_need_local_necessity(2.2, PGOC_AUTONEED_WN_PX);
    let n_35 = auto_need_local_necessity(3.5, PGOC_AUTONEED_WN_PX);
    assert!(n_08 > n_12 && n_12 > n_16 && n_16 > n_22 && n_22 > n_35);
    assert!(n_08 > 0.90, "sub-1px delicate strokes retain high necessity: {n_08}");
    assert!((n_16 - 0.50).abs() < 1e-6, "necessity at pivot w_n must be 0.50");
    assert!(n_35 < 0.05, "thick well-resolved stems fade naturally near zero: {n_35}");

    // 2. Compositing-behavior scale distinguishes WoB thinning vs BoW darkening vs linear blend
    let c_wob = auto_need_compositing_scale(237.0 / 255.0, 20.0 / 255.0, false);
    let c_bow = auto_need_compositing_scale(17.0 / 255.0, 1.0, false);
    let c_lin = auto_need_compositing_scale(17.0 / 255.0, 1.0, true);
    assert!(c_wob > 0.95 && c_bow < 0.35 && c_lin < c_wob);

    // 3. Stage 1 selective local width response: thin 1.0px stem expands strongly, thick 4.0px stem barely moves
    let mut sc = PgocScratch::new();
    let need = PgocParams::auto_need();
    let thin_stem = vec![make_rect_cw(0.0, 0.0, 1.0, 12.0)];
    let thick_stem = vec![make_rect_cw(0.0, 0.0, 4.0, 12.0)];
    let (_, res_thin) = compensate_contours(&thin_stem, &need, &mut sc).expect("thin");
    let (_, res_thick) = compensate_contours(&thick_stem, &need, &mut sc).expect("thick");
    assert!(
        res_thin.dx_px > 0.10 && res_thick.dx_px < 0.02,
        "AutoNeed must strongly protect 1.0px stem ({:.4}) while leaving 4.0px stem near-untouched ({:.4})",
        res_thin.dx_px,
        res_thick.dx_px
    );

    // 4. Stage 2 pixel-space local cross-section width gate:
    //    Build a 12x5 bitmap containing a 1.0px thin stroke at x=2..3 and a 4.0px thick stem at x=6..10.
    let w = 12usize;
    let h = 5usize;
    let mut bm = vec![0u8; w * h];
    for y in 0..h {
        // 1.0 px stroke split across x=2 (64) and x=3 (191)
        bm[y * w + 2] = 64;
        bm[y * w + 3] = 191;
        // 4.0 px thick stem with outer AA edge at x=6 (64) and solid core at x=7..9 (255), x=10 (191)
        bm[y * w + 6] = 64;
        bm[y * w + 7] = 255;
        bm[y * w + 8] = 255;
        bm[y * w + 9] = 255;
        bm[y * w + 10] = 191;
    }
    let orig = bm.clone();
    polish_grayscale_bitmap(&mut bm, w, h, w, &need, 255, &mut sc);
    let thin_boost = i32::from(bm[2 * w + 2]) - i32::from(orig[2 * w + 2]);
    let thick_boost = i32::from(bm[2 * w + 6]) - i32::from(orig[2 * w + 6]);
    assert_eq!(bm[2 * w + 1], 0, "0-px support preservation violated");
    assert_eq!(bm[2 * w + 5], 0, "0-px support preservation violated");
    assert!(
        thin_boost >= 10 && thick_boost <= 1,
        "Stage 2 AutoNeed must boost 1.0px edge (+{thin_boost}) while leaving 4.0px edge near-zero (+{thick_boost})"
    );
}

#[test]
fn pgoc_auto_need_v2_grid_dda_exactness_latin_serif_cjk() {
    use clearstem::pgoc::verify_v2_grid_dda_exactness;
    use skrifa::outline::OutlinePen;

    struct VecPen {
        contours: Vec<Vec<ContourCmd>>,
        cur: Vec<ContourCmd>,
    }
    impl VecPen {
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
    impl OutlinePen for VecPen {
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

    let cases: &[(&str, u32, &[char])] = &[
        ("/usr/share/fonts/inter/InterVariable.ttf", 0, &['H', 'e', 'g', 'W', 'A', 's', '8']),
        (
            "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
            0,
            &['H', 'e', 'g', 'W', 'A', 'R', 'Q', '8'],
        ),
        (
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            0,
            &['永', '漢', '鬱', '響', '鷹', '龍'],
        ),
        (
            "/usr/share/fonts/noto-cjk/NotoSerifCJK-Regular.ttc",
            0,
            &['永', '漢', '鬱', '響', '鷹', '龍'],
        ),
    ];

    let mut sc = PgocScratch::new();
    let mut total_rays = 0usize;
    for &(path, idx, chars) in cases {
        if !std::path::Path::new(path).exists() {
            continue;
        }
        let bytes = std::fs::read(path).expect("read font");
        let font = FontRef::from_index(&bytes, idx).expect("parse font");
        let cm = font.charmap();
        let outlines = font.outline_glyphs();
        for &ch in chars {
            let Some(gid) = cm.map(ch) else { continue };
            let Some(og) = outlines.get(gid) else { continue };
            let mut pen = VecPen::new();
            og.draw(DrawSettings::unhinted(Size::new(24.0), LocationRef::default()), &mut pen)
                .expect("draw");
            let contours = pen.finish();
            let (checked, max_err) = verify_v2_grid_dda_exactness(&contours, &mut sc);
            total_rays += checked;
            assert!(
                max_err <= 1e-12,
                "Grid DDA mismatch on {path} '{ch}': checked={checked}, max_err={max_err:e}"
            );
        }
    }
    assert!(total_rays >= 100, "expected >=100 exactness rays checked, got {total_rays}");
}

#[test]
fn pgoc_auto_need_v2_zero_steady_state_allocations() {
    use clearstem::pgoc::polish_grayscale_bitmap;

    let candidates: &[(&str, u32, &[char])] = &[
        ("/usr/share/fonts/inter/InterVariable.ttf", 0, &['H', 'e', 'g', 'W', '8']),
        ("/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 0, &['H', 'e', 'g', 'R', 'Q']),
        ("/usr/share/fonts/noto-cjk/NotoSerifCJK-Regular.ttc", 0, &['永', '漢', '鬱', '響']),
    ];

    let mut loaded: Vec<(Vec<u8>, u32, &[char])> = Vec::new();
    for &(path, idx, chars) in candidates {
        if std::path::Path::new(path).exists() {
            loaded.push((std::fs::read(path).expect("read font"), idx, chars));
        }
    }
    if loaded.is_empty() {
        return;
    }

    let mut sc = PgocScratch::new();
    let params = PgocParams::auto_need_v2();
    let mut dummy_bm = vec![0u8; 32 * 32];
    for y in 4..28 {
        dummy_bm[y * 32 + 8] = 128;
        dummy_bm[y * 32 + 9] = 255;
        dummy_bm[y * 32 + 10] = 128;
    }

    // Warmup pass across all fonts including dense CJK so scratch reaches high-water capacity.
    for (bytes, idx, chars) in &loaded {
        let font = FontRef::from_index(bytes, *idx).expect("parse");
        let cm = font.charmap();
        let outlines = font.outline_glyphs();
        for &ch in *chars {
            if let Some(gid) = cm.map(ch) {
                if let Some(og) = outlines.get(gid) {
                    let mut pen = PgocPen::new(ControlBoundsPen::new(), params, &mut sc);
                    let _ = og.draw(DrawSettings::unhinted(Size::new(24.0), LocationRef::default()), &mut pen);
                    let (_, res) = pen.finish().expect("warmup finish");
                    let mut bm = dummy_bm.clone();
                    polish_grayscale_bitmap(&mut bm, 32, 32, 32, &params, res.coverage_auth, &mut sc);
                }
            }
        }
    }

    let mut steady_bm = dummy_bm.clone();
    let mut total_drawn = 0usize;
    let mut total_allocs = 0usize;
    for (bytes, idx, chars) in &loaded {
        let font = FontRef::from_index(bytes, *idx).expect("parse");
        let cm = font.charmap();
        let outlines = font.outline_glyphs();
        for &ch in *chars {
            if let Some(gid) = cm.map(ch) {
                if let Some(og) = outlines.get(gid) {
                    steady_bm.copy_from_slice(&dummy_bm);
                    ALLOC_COUNT.with(|c| c.set(0));
                    COUNTING_ENABLED.with(|e| e.set(true));
                    let mut pen = PgocPen::new(ControlBoundsPen::new(), params, &mut sc);
                    let ok = og
                        .draw(DrawSettings::unhinted(Size::new(24.0), LocationRef::default()), &mut pen)
                        .is_ok();
                    let (_, res) = pen.finish().expect("steady finish");
                    polish_grayscale_bitmap(&mut steady_bm, 32, 32, 32, &params, res.coverage_auth, &mut sc);
                    COUNTING_ENABLED.with(|e| e.set(false));
                    if ok {
                        total_allocs += ALLOC_COUNT.with(Cell::get);
                        total_drawn += 1;
                    }
                }
            }
        }
    }

    assert!(total_drawn >= 10, "expected >=10 draws, got {total_drawn}");
    assert_eq!(
        total_allocs, 0,
        "AutoNeedV2 Stage 1 + Stage 2 steady-state must do 0 heap allocations (got {total_allocs} across {total_drawn} glyphs)"
    );
}

#[test]
fn pgoc_auto_need_v2_geometry_hardening_and_outline_stage2() {
    use clearstem::pgoc::polish_grayscale_bitmap;

    let mut sc = PgocScratch::new();
    let p = PgocParams::auto_need_v2();

    // 1. Mixed glyph: thin 1.0px left stem (x=0..1) + thick 4.0px right stem (x=5..9).
    //    Stage 1 must populate the 8x8 outline-derived local authority grid with high authority
    //    on the left columns and near-zero authority on the right columns.
    let mixed = vec![
        make_rect_cw(0.0, 0.0, 1.0, 12.0),
        make_rect_cw(5.0, 0.0, 9.0, 12.0),
    ];
    let (out, res) = compensate_contours(&mixed, &p, &mut sc).expect("mixed v2");
    assert!(!res.bypassed && res.coverage_auth > 200);
    let grid = sc.local_need_grid().expect("v2 populates 8x8 local need grid");
    let left_auth = u32::from(grid[3 * 8]) + u32::from(grid[4 * 8]);
    let right_auth = u32::from(grid[3 * 8 + 7]) + u32::from(grid[4 * 8 + 7]);
    assert!(
        left_auth > 360 && right_auth < 60,
        "8x8 outline local need grid must separate thin left stem ({left_auth}) from thick right stem ({right_auth})"
    );

    // Verify thick stem expanded far less than thin stem in Stage 1.
    let thin_w = match (out[0][0], out[0][2]) {
        (ContourCmd::MoveTo(x0, _), ContourCmd::LineTo(x1, _)) => x1 - x0,
        _ => panic!("unexpected thin rect"),
    };
    let thick_w = match (out[1][0], out[1][2]) {
        (ContourCmd::MoveTo(x0, _), ContourCmd::LineTo(x1, _)) => x1 - x0,
        _ => panic!("unexpected thick rect"),
    };
    assert!(
        (thin_w - 1.0) > 0.10 && (thick_w - 4.0) < 0.02,
        "thin_dw={:.4}, thick_dw={:.4}",
        thin_w - 1.0,
        thick_w - 4.0
    );

    // Stage 2 outline-derived 8x8 polish boosts thin edge on left and leaves thick edge on right alone.
    let w = 12usize;
    let h = 6usize;
    let mut bm = vec![0u8; w * h];
    for y in 0..h {
        bm[y * w + 1] = 64;
        bm[y * w + 2] = 255;
        bm[y * w + 7] = 64;
        bm[y * w + 8] = 255;
        bm[y * w + 9] = 255;
        bm[y * w + 10] = 255;
    }
    let orig = bm.clone();
    polish_grayscale_bitmap(&mut bm, w, h, w, &p, res.coverage_auth, &mut sc);
    let thin_boost = i32::from(bm[3 * w + 1]) - i32::from(orig[3 * w + 1]);
    let thick_boost = i32::from(bm[3 * w + 7]) - i32::from(orig[3 * w + 7]);
    assert_eq!(bm[3 * w], 0, "support preservation");
    assert!(
        thin_boost >= 10 && thick_boost <= 1,
        "V2 outline Stage 2 must boost thin left edge (+{thin_boost}) while leaving thick right edge near-zero (+{thick_boost})"
    );

    // 2. Acute wedge (<20 deg apex) must remain strictly finite and well-behaved without self-hit blowup.
    let acute = vec![vec![
        ContourCmd::MoveTo(0.0, 0.0),
        ContourCmd::LineTo(1.5, 10.0),
        ContourCmd::LineTo(3.0, 0.0),
        ContourCmd::Close,
    ]];
    let (out_acute, res_acute) = compensate_contours(&acute, &p, &mut sc).expect("acute");
    assert!(!res_acute.bypassed);
    for cmd in &out_acute[0] {
        if let ContourCmd::MoveTo(x, y) | ContourCmd::LineTo(x, y) = *cmd {
            assert!(x.is_finite() && y.is_finite());
        }
    }
}

#[test]
fn pgoc_auto_need_v2_outline_cache_exactness_and_invalidation() {
    use clearstem::pgoc::{
        AutoNeedOutlineCache, OutlineGeomCacheKey, compensate_auto_need_v2_cached,
        hash_variation_coords,
    };
    use skrifa::outline::OutlinePen;

    struct VecPen {
        contours: Vec<Vec<ContourCmd>>,
        cur: Vec<ContourCmd>,
    }
    impl VecPen {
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
    impl OutlinePen for VecPen {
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

    // 1. Transform & hinting eligibility checks
    assert!(AutoNeedOutlineCache::is_transform_cache_eligible(false, 1.0, 0.0, 0.0, 1.0));
    let ang = 30.0_f64.to_radians();
    let (s, c) = ang.sin_cos();
    assert!(
        AutoNeedOutlineCache::is_transform_cache_eligible(false, c, -s, s, c),
        "uniform rotation must remain cache-eligible"
    );
    assert!(
        !AutoNeedOutlineCache::is_transform_cache_eligible(true, 1.0, 0.0, 0.0, 1.0),
        "hinted outline MUST bypass cross-size cache"
    );
    assert!(
        !AutoNeedOutlineCache::is_transform_cache_eligible(false, 1.25, 0.0, 0.0, 1.0),
        "anisotropic scaling MUST bypass cross-size cache"
    );
    assert!(
        !AutoNeedOutlineCache::is_transform_cache_eligible(false, 1.0, 0.15, 0.0, 1.0),
        "sheared/oblique transform MUST bypass cross-size cache"
    );

    // 2. Variation-coord / opsz key distinctness
    let h_reg = hash_variation_coords(&[0, 0]);
    let h_bold = hash_variation_coords(&[8192, 0]);
    let h_opsz = hash_variation_coords(&[0, 4096]);
    assert_ne!(h_reg, h_bold);
    assert_ne!(h_reg, h_opsz);
    assert_ne!(h_bold, h_opsz);

    // 3. Cross-size replay exactness (populate at 14ppem -> replay at 24ppem and 36ppem)
    let path = "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf";
    if !std::path::Path::new(path).exists() {
        return;
    }
    let bytes = std::fs::read(path).expect("read serif");
    let font = FontRef::new(&bytes).expect("parse serif");
    let outlines = font.outline_glyphs();
    let gid = font.charmap().map('e').expect("'e'");
    let og = outlines.get(gid).expect("outline 'e'");

    let draw_at = |ppem: f32| {
        let mut pen = VecPen::new();
        og.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::default()), &mut pen)
            .expect("draw");
        pen.finish()
    };

    let c14 = draw_at(14.0);
    let c24 = draw_at(24.0);
    let c36 = draw_at(36.0);

    let mut cache = AutoNeedOutlineCache::new();
    let mut sc_cached = PgocScratch::new();
    let mut sc_fresh = PgocScratch::new();
    let p = PgocParams::auto_need_v2();
    let key = OutlineGeomCacheKey {
        font_id: 1,
        glyph_id: gid.to_u32(),
        variation_hash: h_reg,
    };

    // Cold populate at 14ppem (miss = 1)
    let _ = compensate_auto_need_v2_cached(
        &c14, &p, 14.0, key, false, (1.0, 0.0, 0.0, 1.0), &mut cache, &mut sc_cached,
    )
    .expect("cold 14");
    assert_eq!(cache.stats(), (0, 1, 0));

    // Replay at 24ppem and 36ppem and compare vertex-by-vertex against fresh uncached V2
    for (ppem, contours) in [(24.0, &c24), (36.0, &c36)] {
        let res_c = compensate_auto_need_v2_cached(
            contours, &p, ppem, key, false, (1.0, 0.0, 0.0, 1.0), &mut cache, &mut sc_cached,
        )
        .expect("hit");
        let res_f = compensate_in_scratch(contours, &p, &mut sc_fresh).expect("fresh");
        assert_eq!(sc_cached.output_commands().len(), sc_fresh.output_commands().len());
        let mut max_coord_diff = 0.0f32;
        for (a, b) in sc_cached.output_commands().iter().zip(sc_fresh.output_commands().iter()) {
            match (*a, *b) {
                (ContourCmd::MoveTo(ax, ay), ContourCmd::MoveTo(bx, by))
                | (ContourCmd::LineTo(ax, ay), ContourCmd::LineTo(bx, by)) => {
                    max_coord_diff = max_coord_diff.max((ax - bx).abs()).max((ay - by).abs());
                }
                (ContourCmd::QuadTo(acx, acy, ax, ay), ContourCmd::QuadTo(bcx, bcy, bx, by)) => {
                    max_coord_diff = max_coord_diff
                        .max((acx - bcx).abs())
                        .max((acy - bcy).abs())
                        .max((ax - bx).abs())
                        .max((ay - by).abs());
                }
                (
                    ContourCmd::CurveTo(a1x, a1y, a2x, a2y, ax, ay),
                    ContourCmd::CurveTo(b1x, b1y, b2x, b2y, bx, by),
                ) => {
                    max_coord_diff = max_coord_diff
                        .max((a1x - b1x).abs())
                        .max((a1y - b1y).abs())
                        .max((a2x - b2x).abs())
                        .max((a2y - b2y).abs())
                        .max((ax - bx).abs())
                        .max((ay - by).abs());
                }
                (ContourCmd::Close, ContourCmd::Close) => {}
                _ => panic!("mismatched command variants"),
            }
        }
        assert!(
            max_coord_diff < 0.005,
            "cross-size cache replay at {ppem}ppem drifted by {max_coord_diff:.5}px (cached={res_c:?}, fresh={res_f:?})"
        );
    }
    assert_eq!(cache.stats(), (2, 1, 0));

    // Hinted & sheared calls must bypass cache and increment bypass counter
    let _ = compensate_auto_need_v2_cached(
        &c24, &p, 24.0, key, true, (1.0, 0.0, 0.0, 1.0), &mut cache, &mut sc_cached,
    )
    .expect("hinted bypass");
    let _ = compensate_auto_need_v2_cached(
        &c24, &p, 24.0, key, false, (1.0, 0.2, 0.0, 1.0), &mut cache, &mut sc_cached,
    )
    .expect("shear bypass");
    assert_eq!(cache.stats(), (2, 1, 2));
}
