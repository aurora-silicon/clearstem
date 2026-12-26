#![cfg(all(feature = "parley", feature = "skrifa"))]

use clearstem::parley_ext::darkening_for_glyph_run;
use clearstem::skrifa_ext::{EmboldenPen, weight_from_font};
use clearstem::{DarkeningParams, Mode};
use parley::{
    FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::DrawSettings;
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::{FontRef, MetadataProvider};

#[test]
fn parley_run_and_skrifa_embolden_pen_expand_small_glyph_and_taper_large() {
    let mut font_cx = FontContext::new();
    let mut layout_cx: LayoutContext<[u8; 4]> = LayoutContext::new();

    for (size_px, expect_darken) in [(14.0f32, true), (48.0f32, false)] {
        let mut builder = layout_cx.ranged_builder(&mut font_cx, "H", 1.0, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            std::borrow::Cow::Borrowed("Inter, sans-serif"),
        )));
        builder.push_default(StyleProperty::FontSize(size_px));
        builder.push_default(StyleProperty::FontWeight(FontWeight::NORMAL));

        let mut layout: Layout<[u8; 4]> = builder.build("H");
        layout.break_all_lines(None);

        let mut checked = false;
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let dark = darkening_for_glyph_run(&DarkeningParams::DEFAULT, &glyph_run, 0);
                if expect_darken {
                    assert!(!dark.is_zero(), "expected stem darkening at {size_px}px");
                } else {
                    assert!(dark.is_zero(), "expected zero darkening at {size_px}px, got {dark:?}");
                }

                let font_data = run.font();
                let font_ref = FontRef::from_index(font_data.data.as_ref(), font_data.index)
                    .expect("parse skrifa FontRef from Parley FontData");
                let coords: Vec<NormalizedCoord> = run
                    .normalized_coords()
                    .iter()
                    .map(|&c| NormalizedCoord::from_bits(c.to_bits()))
                    .collect();
                let weight = weight_from_font(&font_ref, &coords);
                assert!((100.0..=900.0).contains(&weight));

                if let Some(glyph) = glyph_run.glyphs().next() {
                    let outlines = font_ref.outline_glyphs();
                    if let Some(og) = outlines.get(skrifa::GlyphId::from(glyph.id)) {
                        let mut stock_pen = ControlBoundsPen::new();
                        og.draw(
                            DrawSettings::unhinted(Size::new(size_px), LocationRef::new(&coords)),
                            &mut stock_pen,
                        )
                        .expect("draw stock");
                        let stock_bb = stock_pen.bounding_box().expect("stock bbox");

                        let mut emb_pen = EmboldenPen::new(
                            ControlBoundsPen::new(),
                            DarkeningParams::DEFAULT,
                            size_px,
                            weight,
                        );
                        og.draw(
                            DrawSettings::unhinted(Size::new(size_px), LocationRef::new(&coords)),
                            &mut emb_pen,
                        )
                        .expect("draw emboldened");
                        let (inner_pen, applied) = emb_pen.finish();
                        let emb_bb = inner_pen.bounding_box().expect("emboldened bbox");

                        let stock_w = stock_bb.x_max - stock_bb.x_min;
                        let emb_w = emb_bb.x_max - emb_bb.x_min;
                        if expect_darken {
                            assert!(!applied.is_zero());
                            assert!(
                                emb_w > stock_w + 0.05,
                                "EmboldenPen should widen 'H' at {size_px}px: {stock_w} -> {emb_w}"
                            );
                        } else {
                            assert!(applied.is_zero());
                            assert!((emb_w - stock_w).abs() < 1e-4);
                        }
                        checked = true;
                    }
                }
            }
        }
        assert!(checked, "expected Parley to lay out at least one glyph for 'H'");
    }

    assert!(Mode::CoreText.recommends_stem_darkening());
    assert!(!Mode::Accurate.recommends_stem_darkening());
}
