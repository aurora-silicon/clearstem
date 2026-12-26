//! End-to-end Parley 0.14 + Swash + Clearstem example.
//!
//! Lays out real text using Parley (`FontContext` + `LayoutContext`), rasterizes each glyph
//! via Swash with Clearstem's adaptive stem darkening, composites in all four Clearstem modes
//! (`stock`, `accurate`, `coretext`, `oled`) on Light and Dark backgrounds, and writes
//! `parley-modes.png` (or the path passed as argv[1]).

use std::fs::File;
use std::io::BufWriter;

use clearstem::parley_ext::darkening_for_glyph_run;
use clearstem::{CoverageLut, DarkeningParams, Mode, blend_srgb_true_linear, blend_srgb_with_mode};
use parley::{
    FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use swash::FontRef as SwashFontRef;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rgb([u8; 3]);

struct PanelSpec<'a> {
    ox: usize,
    oy: usize,
    pw: usize,
    ph: usize,
    bg: [u8; 3],
    fg: [u8; 3],
    accent: [u8; 3],
    title: &'a str,
    mode: Mode,
    use_true_linear: bool,
}

fn draw_panel(
    buf: &mut [u8],
    canvas_w: usize,
    spec: &PanelSpec<'_>,
    font_cx: &mut FontContext,
    layout_cx: &mut LayoutContext<Rgb>,
    scale_cx: &mut ScaleContext,
) {
    let PanelSpec {
        ox,
        oy,
        pw,
        ph,
        bg,
        fg,
        accent,
        title,
        mode,
        use_true_linear,
    } = *spec;
    // Fill panel background
    for y in oy..(oy + ph) {
        for x in ox..(ox + pw) {
            let p = (y * canvas_w + x) * 4;
            buf[p] = bg[0];
            buf[p + 1] = bg[1];
            buf[p + 2] = bg[2];
            buf[p + 3] = 255;
        }
    }

    let text = format!(
        "{title}\nThe quick brown fox jumps over the lazy dog.\nTypography at 14px via Parley + Clearstem: 0123456789."
    );
    let title_end = title.len();

    let mut builder = layout_cx.ranged_builder(font_cx, &text, 1.0, true);
    builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
        std::borrow::Cow::Borrowed("Inter, sans-serif"),
    )));
    builder.push_default(StyleProperty::FontSize(14.0));
    builder.push_default(StyleProperty::Brush(Rgb(fg)));
    builder.push(StyleProperty::FontWeight(FontWeight::SEMI_BOLD), 0..title_end);
    builder.push(StyleProperty::Brush(Rgb(accent)), 0..title_end);

    let mut layout: Layout<Rgb> = builder.build(&text);
    layout.break_all_lines(Some((pw - 24) as f32));

    let lut = CoverageLut::new(mode);
    let params = DarkeningParams::DEFAULT;
    let enable_darken = mode.recommends_stem_darkening();

    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let font_data = run.font();
            let Some(swash_font) = SwashFontRef::from_index(font_data.data.as_ref(), font_data.index as usize) else {
                continue;
            };

            let dark = if enable_darken {
                darkening_for_glyph_run(&params, &glyph_run, 0)
            } else {
                clearstem::StemDarkening::ZERO
            };

            let swash_coords: Vec<i16> = run
                .normalized_coords()
                .iter()
                .map(|c| c.to_bits())
                .collect();
            let mut scaler = scale_cx
                .builder(swash_font)
                .size(run.font_size())
                .hint(false)
                .normalized_coords(&swash_coords)
                .build();

            let color = glyph_run.style().brush.0;
            let mut run_x = glyph_run.offset();
            let run_y = glyph_run.baseline();

            for glyph in glyph_run.glyphs() {
                let gx = run_x + glyph.x;
                let gy = run_y - glyph.y;
                run_x += glyph.advance;

                let mut render = Render::new(&[Source::Outline]);
                render.format(Format::Alpha);
                clearstem::swash_ext::apply_darkening(&mut render, dark);
                let Some(img) = render.render(&mut scaler, glyph.id as u16) else {
                    continue;
                };

                let left = ox as i32 + 12 + gx.round() as i32 + img.placement.left;
                let top = oy as i32 + 12 + gy.round() as i32 - img.placement.top;
                let gw = img.placement.width as usize;
                let gh = img.placement.height as usize;

                for row in 0..gh {
                    let dy = top + row as i32;
                    if dy < oy as i32 || dy >= (oy + ph) as i32 {
                        continue;
                    }
                    for col in 0..gw {
                        let dx = left + col as i32;
                        if dx < ox as i32 || dx >= (ox + pw) as i32 {
                            continue;
                        }
                        let alpha = img.data[row * gw + col];
                        if alpha == 0 {
                            continue;
                        }
                        let p = (dy as usize * canvas_w + dx as usize) * 4;
                        let dst = [buf[p], buf[p + 1], buf[p + 2]];
                        let out = if use_true_linear {
                            blend_srgb_true_linear(color, dst, alpha)
                        } else {
                            blend_srgb_with_mode(&lut, color, dst, alpha)
                        };
                        buf[p] = out[0];
                        buf[p + 1] = out[1];
                        buf[p + 2] = out[2];
                    }
                }
            }
        }
    }
}

fn main() {
    let out_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "parley-modes.png".to_string());

    let mut font_cx = FontContext::new();
    let mut layout_cx: LayoutContext<Rgb> = LayoutContext::new();
    let mut scale_cx = ScaleContext::new();

    let pw = 460usize;
    let ph = 86usize;
    let pad = 8usize;
    let modes = [
        ("1. Stock (naive sRGB, no darkening)", Mode::Stock, false),
        ("2. Accurate (true per-channel IEC linear)", Mode::Accurate, true),
        ("3. CoreText (gamma 1.8 + 0.25 + darken)", Mode::CoreText, false),
        ("4. OLED Perceptual (1.45/0.90 + darken)", Mode::Oled, false),
    ];

    let canvas_w = pw * 2 + pad * 3;
    let canvas_h = ph * modes.len() + pad * (modes.len() + 1);
    let mut buf = vec![24u8; canvas_w * canvas_h * 4];
    for px in buf.chunks_exact_mut(4) {
        px[3] = 255;
    }

    for (i, &(label, mode, true_lin)) in modes.iter().enumerate() {
        let oy = pad + i * (ph + pad);
        draw_panel(
            &mut buf,
            canvas_w,
            &PanelSpec {
                ox: pad,
                oy,
                pw,
                ph,
                bg: [255, 255, 255],
                fg: [20, 20, 24],
                accent: [0, 112, 235],
                title: label,
                mode,
                use_true_linear: true_lin,
            },
            &mut font_cx,
            &mut layout_cx,
            &mut scale_cx,
        );
        draw_panel(
            &mut buf,
            canvas_w,
            &PanelSpec {
                ox: pad * 2 + pw,
                oy,
                pw,
                ph,
                bg: [10, 10, 12],
                fg: [238, 238, 242],
                accent: [90, 175, 255],
                title: label,
                mode,
                use_true_linear: true_lin,
            },
            &mut font_cx,
            &mut layout_cx,
            &mut scale_cx,
        );
    }

    let file = File::create(&out_path).expect("create output PNG");
    let mut enc = png::Encoder::new(BufWriter::new(file), canvas_w as u32, canvas_h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("write PNG header");
    writer.write_image_data(&buf).expect("write PNG pixels");
    println!("Rendered Parley + Clearstem comparison to {out_path} ({canvas_w}x{canvas_h})");
}
