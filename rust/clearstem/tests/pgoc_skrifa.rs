#![cfg(feature = "skrifa")]

use clearstem::darken::ContourCmd;
use clearstem::pgoc::{
    PGOC_WEAK_SRGB_CANDIDATE_STRENGTH, PgocError, PgocMode, PgocParams, PgocPen, PgocScratch,
    compensate_contours, compute_pgoc_result, detect_face_pixel_grid,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::outline::{DrawSettings, HintingInstance, HintingOptions};
use skrifa::{FontRef, MetadataProvider};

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
    let p = PgocParams::weak_srgb_candidate();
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
}

#[test]
fn skrifa_pgoc_pen_unhinted_hinted_and_pixel_grid() {
    let candidates = [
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

    // Unhinted 14ppem: stock vs PGOC 0.35 vs Hydraulic 0.35
    let mut stock_pen = ControlBoundsPen::new();
    og.draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut stock_pen)
        .expect("draw stock");
    let stock_bb = stock_pen.bounding_box().expect("stock bbox");
    let stock_w = stock_bb.x_max - stock_bb.x_min;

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
        let mut hint_pgoc = PgocPen::new(ControlBoundsPen::new(), PgocParams::weak_srgb_candidate(), &mut sc);
        og.draw(settings_hint, &mut hint_pgoc).expect("draw hinted pgoc");
        let (_hb, h_res) = hint_pgoc.finish().expect("finish hinted pgoc");
        assert!(h_res.dx_px > 0.0 && h_res.dx_px < 0.25);
    }

    // Taper smoothly at large size (48ppem): much smaller than 14ppem
    let settings_48 = DrawSettings::unhinted(Size::new(48.0), LocationRef::default());
    let mut big_pen = PgocPen::new(ControlBoundsPen::new(), PgocParams::weak_srgb_candidate(), &mut sc);
    og.draw(settings_48, &mut big_pen).expect("draw 48ppem");
    let (_bb48, res48) = big_pen.finish().expect("finish 48ppem");
    assert!(
        res48.dx_px < pgoc_res.dx_px * 0.35,
        "48ppem should taper strongly: 14ppem={} vs 48ppem={}",
        pgoc_res.dx_px,
        res48.dx_px
    );
}
