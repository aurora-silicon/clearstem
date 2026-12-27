use api::{
    units::DevicePoint, ColorU, FontHinting, FontInstanceFlags, FontInstanceKey,
    FontInstancePlatformOptions, FontKey, FontRenderMode, IdNamespace,
};
use std::sync::Arc;
use wr_glyph_rasterizer::{
    platform::font::FontContext, BaseFontInstance, FontInstance, GlyphKey, SubpixelDirection,
};

fn main() {
    let mut ctx = FontContext::new();
    let key = FontKey::new(IdNamespace(0), 1);
    let bytes = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    ctx.add_raw_font(&key, Arc::new(bytes), 0);
    let id = ctx.get_glyph_index(key, 'H').unwrap();
    let glyph = GlyphKey::new(id, DevicePoint::zero(), SubpixelDirection::None);
    let mode = std::env::var("CLEARSTEM_MODE").unwrap();
    for size in [14., 24.5, 64.] {
        for (gamma, contrast) in [(-1, 0), (180, 25)] {
            let opts = FontInstancePlatformOptions {
                gamma,
                enhanced_contrast: contrast,
                hinting: FontHinting::None,
                ..Default::default()
            };
            let base = Arc::new(BaseFontInstance::new(
                FontInstanceKey::new(IdNamespace(0), 1),
                key,
                size,
                None,
                Some(opts),
                vec![],
            ));
            for (label, rgb) in [
                ("black", [0, 0, 0]),
                ("blue", [0, 122, 255]),
                ("white", [255, 255, 255]),
            ] {
                let [r, g, b] = rgb;
                let mut font = FontInstance::new(
                    base.clone(),
                    ColorU::new(r, g, b, 255),
                    FontRenderMode::Alpha,
                    FontInstanceFlags::empty(),
                );
                FontContext::prepare_font(&mut font);
                let dims = ctx.get_glyph_dimensions(&font, &glyph).unwrap();
                let result = ctx.rasterize_glyph(&font, &glyph).unwrap();
                let ink = result
                    .bytes
                    .chunks_exact(4)
                    .map(|p| p[3] as u64)
                    .sum::<u64>();
                println!(
                    "{mode},{size},{gamma},{label},{},{},{ink}",
                    font.color.r, dims.advance
                );
            }
        }
    }
}
