#![cfg(feature = "skrifa")]
use clearstem::{DarkeningParams, macos::Smoothing, skrifa_ext::EmboldenPen};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, pen::ControlBoundsPen},
};

#[test]
fn raster_scale_and_bounds() {
    let Ok(path) = std::env::var("CLEARSTEM_TEST_FONT") else {
        eprintln!("Set CLEARSTEM_TEST_FONT for a real outline");
        return;
    };
    let data = std::fs::read(path).unwrap();
    let font = FontRef::new(&data).unwrap();
    let glyph = font
        .outline_glyphs()
        .get(font.charmap().map('H').unwrap())
        .unwrap();
    for size in [14., 22.75, 24.5, 28., 49., 64.] {
        let mut widths = vec![];
        for (preserve, gray) in [(true, 0.), (false, 0.), (false, 1.)] {
            let mut pen = EmboldenPen::new(
                ControlBoundsPen::new(),
                DarkeningParams::DEFAULT,
                size,
                400.,
            );
            glyph
                .draw(
                    DrawSettings::unhinted(Size::new(size), LocationRef::default()),
                    &mut pen,
                )
                .unwrap();
            let (inner, delta) = pen.finish_macos(Smoothing {
                ppem: [size; 2],
                foreground: [gray; 3],
                strength: 1.,
                preserve,
            });
            let bbox = inner.bounding_box().unwrap();
            let width = bbox.x_max - bbox.x_min;
            widths.push(width);
            assert!((width - widths[0] - delta.sx).abs() < 0.001);
        }
        assert!(widths[2] >= widths[1] && widths[1] > widths[0]);
    }
}
