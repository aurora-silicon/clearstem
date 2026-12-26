//! Render `same_font_pixel_grid.png`: side-by-side pixel comparison of FreeType vs Skrifa
//! modes on the exact same fonts, glyph IDs, and size (14 ppem), shown at BOTH 1x native and
//! 3x zoomed pixel-exact magnification on Light (BoW) and Dark (WoB) surfaces.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::process::Command as ProcCommand;

use clearstem::DarkeningParams;
use clearstem::mode::{CoverageLut, Mode, blend_srgb_with_mode};
use clearstem::skrifa_ext::{EmboldenPen, weight_from_font};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, HintingInstance, HintingMode};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use swash::zeno::Scratch;

use crate::isolate::decode_hex;
use crate::metrics::{CorpusFace, GlyphBitmap, ZenoPen, rasterize_commands};

struct PositionedGlyph {
    bm: GlyphBitmap,
    advance: f32,
}

fn blit_string(
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    x0: i32,
    baseline_y: i32,
    glyphs: &[PositionedGlyph],
    scale: i32,
    fg: [u8; 3],
    bg: [u8; 3],
    lut: &CoverageLut,
) {
    let mut pen_x = 0.0f32;
    for g in glyphs {
        let gx0 = x0 + ((pen_x.round() as i32) + g.bm.left) * scale;
        let gy0 = baseline_y - g.bm.top * scale;
        let w = g.bm.width as usize;
        let h = g.bm.height as usize;
        for r in 0..h {
            for c in 0..w {
                let alpha = g.bm.data[r * w + c];
                if alpha == 0 {
                    continue;
                }
                let col = blend_srgb_with_mode(lut, fg, bg, alpha);
                for sy in 0..scale {
                    let py = gy0 + r as i32 * scale + sy;
                    if py < 0 || py >= ch as i32 {
                        continue;
                    }
                    for sx in 0..scale {
                        let px = gx0 + c as i32 * scale + sx;
                        if px < 0 || px >= cw as i32 {
                            continue;
                        }
                        let idx = (py as usize * cw + px as usize) * 4;
                        canvas[idx] = col[0];
                        canvas[idx + 1] = col[1];
                        canvas[idx + 2] = col[2];
                        canvas[idx + 3] = 255;
                    }
                }
            }
        }
        pen_x += g.advance;
    }
}

fn fill_rect(
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    rgb: [u8; 3],
) {
    for y in y0..(y0 + h).min(ch) {
        for x in x0..(x0 + w).min(cw) {
            let idx = (y * cw + x) * 4;
            canvas[idx] = rgb[0];
            canvas[idx + 1] = rgb[1];
            canvas[idx + 2] = rgb[2];
            canvas[idx + 3] = 255;
        }
    }
}

/// Simple built-in 14px label renderer using Inter Variable via Skrifa+Zeno so the PNG is self-labeled!
fn draw_label(
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    font: &FontRef<'_>,
    text: &str,
    x0: i32,
    baseline_y: i32,
    size_px: f32,
    fg: [u8; 3],
    bg: [u8; 3],
    scratch: &mut Scratch,
    buf: &mut Vec<u8>,
) {
    let outlines = font.outline_glyphs();
    let loc = font.axes().location([(Tag::new(b"wght"), 600.0)]);
    let metrics = font.glyph_metrics(Size::new(size_px), &loc);
    let lut = CoverageLut::new(Mode::Stock);
    let mut glyphs = Vec::new();
    for ch_c in text.chars() {
        let Some(gid) = font.charmap().map(ch_c) else {
            continue;
        };
        let adv = metrics.advance_width(gid).unwrap_or(size_px * 0.5);
        let mut pen = ZenoPen::default();
        if let Some(og) = outlines.get(gid) {
            let _ = og.draw(DrawSettings::unhinted(Size::new(size_px), &loc), &mut pen);
        }
        let bm = rasterize_commands(&pen.commands, 0.0, scratch, buf);
        glyphs.push(PositionedGlyph { bm, advance: adv });
    }
    blit_string(canvas, cw, ch, x0, baseline_y, &glyphs, 1, fg, bg, &lut);
}

pub fn run_render_grid(
    faces: &[CorpusFace],
    ft_helper: &str,
    ft_ld_path: &str,
    out_png: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let by_id: HashMap<&str, &CorpusFace> = faces.iter().map(|f| (f.id.as_str(), f)).collect();
    let grid_ids = [
        ("inter_var_400", "Inter Var 400"),
        ("ibm_plex_sans_reg", "IBM Plex Sans"),
        ("source_serif_reg", "Source Serif CFF"),
        ("noto_sans_arabic_reg", "Noto Arabic"),
        ("noto_cjk_jp_reg", "Noto CJK JP"),
    ];

    let rows: &[(&str, &str)] = &[
        ("ft_native", "1. FreeType Native (FT_LOAD_DEFAULT)"),
        ("ft_autohint", "2. FreeType Autohint (LIGHT)"),
        ("ft_hintless", "3. FreeType Hintless"),
        ("ft_clearstem", "4. FreeType Clearstem v2.1"),
        ("skrifa_hinted_strong", "5. Skrifa Hinted Strong (Mono)"),
        ("skrifa_hinted_smooth", "6. Skrifa Hinted Smooth (Skia def.)"),
        ("skrifa_hintless", "7. Skrifa Hintless"),
        ("skrifa_clearstem", "8. Skrifa + Clearstem EmboldenPen"),
        ("skrifa_clearstem_ct", "9. Skrifa Clearstem + SkMaskGamma(1.8,0.25)"),
    ];

    let ppem = 14u32;
    let label_font_bytes = fs::read("/usr/share/fonts/inter/InterVariable.ttf")?;
    let label_font = FontRef::from_index(&label_font_bytes, 0)?;

    let left_margin = 310usize;
    let col_w = 264usize;
    let row_h = 74usize;
    let header_h = 68usize;
    let pad = 16usize;

    let canvas_w = left_margin + grid_ids.len() * col_w + pad;
    let canvas_h = header_h + rows.len() * row_h + pad;
    let mut canvas = vec![245u8; canvas_w * canvas_h * 4];
    for px in canvas.chunks_exact_mut(4) {
        px[3] = 255;
    }

    let mut scratch = Scratch::new();
    let mut buf = Vec::new();
    let lut_stock = CoverageLut::new(Mode::Stock);
    let lut_coretext = CoverageLut::new(Mode::CoreText);

    // Title
    draw_label(
        &mut canvas,
        canvas_w,
        canvas_h,
        &label_font,
        "Same-Font Pixel Comparison (14 ppem: 1x native top + 2x zoomed BoW / WoB)",
        16,
        28,
        15.0,
        [20, 20, 26],
        [245, 245, 245],
        &mut scratch,
        &mut buf,
    );

    // Column headers
    for (ci, &(_id, short_lbl)) in grid_ids.iter().enumerate() {
        let cx = left_margin + ci * col_w;
        draw_label(
            &mut canvas,
            canvas_w,
            canvas_h,
            &label_font,
            short_lbl,
            (cx + 8) as i32,
            56,
            13.0,
            [35, 35, 45],
            [245, 245, 245],
            &mut scratch,
            &mut buf,
        );
    }

    // Row labels & cell backgrounds
    for (ri, &(_key, rlabel)) in rows.iter().enumerate() {
        let ry = header_h + ri * row_h;
        let bg_row = if ri % 2 == 0 {
            [250, 250, 252]
        } else {
            [240, 242, 246]
        };
        fill_rect(&mut canvas, canvas_w, canvas_h, 0, ry, canvas_w, row_h, bg_row);
        draw_label(
            &mut canvas,
            canvas_w,
            canvas_h,
            &label_font,
            rlabel,
            14,
            (ry + 42) as i32,
            12.0,
            [25, 25, 32],
            bg_row,
            &mut scratch,
            &mut buf,
        );
    }

    // Render each column (font)
    for (ci, &(fid, _short_lbl)) in grid_ids.iter().enumerate() {
        let Some(face) = by_id.get(fid) else {
            continue;
        };
        // Pick 4 wide CJK glyphs or 6 narrower glyphs so every cell has generous breathing room
        let take_n = if face.script == "cjk" { 4 } else { 6 };
        let gids: Vec<u32> = face.sample_gids.iter().copied().take(take_n).collect();
        let gid_arg = gids
            .iter()
            .map(|g| g.to_string())
            .collect::<Vec<_>>()
            .join(",");

        // Fetch FreeType renders
        let mut cmd = ProcCommand::new(ft_helper);
        cmd.args([
            "grid",
            &face.path,
            &face.face_index.to_string(),
            &face.wght_override.to_string(),
            &ppem.to_string(),
            &gid_arg,
        ]);
        if !ft_ld_path.is_empty() {
            cmd.env("LD_LIBRARY_PATH", ft_ld_path);
        }
        let output = cmd.output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut ft_renders: HashMap<String, Vec<PositionedGlyph>> = HashMap::new();
        for line in stdout.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 9 && cols[0] == "GRID" {
                let mode = cols[1].to_string();
                let bm = GlyphBitmap {
                    left: cols[3].parse().unwrap_or(0),
                    top: cols[4].parse().unwrap_or(0),
                    width: cols[5].parse().unwrap_or(0),
                    height: cols[6].parse().unwrap_or(0),
                    data: decode_hex(cols[8]),
                };
                let adv: f32 = cols[7].parse().unwrap_or(ppem as f32 * 0.6);
                ft_renders
                    .entry(mode)
                    .or_default()
                    .push(PositionedGlyph { bm, advance: adv });
            }
        }

        // Render Skrifa modes
        let bytes = fs::read(&face.path)?;
        let font = FontRef::from_index(&bytes, face.face_index)?;
        let outlines = font.outline_glyphs();
        let loc = if face.wght_override > 0 {
            font.axes()
                .location([(Tag::new(b"wght"), face.wght_override as f32)])
        } else {
            font.axes().location(std::iter::empty::<(Tag, f32)>())
        };
        let eff_weight = weight_from_font(&font, loc.coords());
        let gmetrics = font.glyph_metrics(Size::new(ppem as f32), &loc);

        let hinter_strong =
            HintingInstance::new(&outlines, Size::new(ppem as f32), &loc, HintingMode::Strong)?;
        let hinter_smooth = HintingInstance::new(
            &outlines,
            Size::new(ppem as f32),
            &loc,
            HintingMode::Smooth {
                lcd_subpixel: None,
                preserve_linear_metrics: true,
            },
        )?;

        let mut sk_renders: HashMap<&str, Vec<PositionedGlyph>> = HashMap::new();
        for &mode in &[
            "skrifa_hinted_strong",
            "skrifa_hinted_smooth",
            "skrifa_hintless",
            "skrifa_clearstem",
        ] {
            let mut vec = Vec::new();
            for &gid_u32 in &gids {
                let gid = GlyphId::from(gid_u32);
                let lin_adv = gmetrics.advance_width(gid).unwrap_or(ppem as f32 * 0.6);
                let Some(og) = outlines.get(gid) else {
                    continue;
                };
                let (pen, adv) = match mode {
                    "skrifa_hinted_strong" => {
                        let mut pen = ZenoPen::default();
                        let adj = og.draw(&hinter_strong, &mut pen)?;
                        (pen, adj.advance_width.unwrap_or(lin_adv))
                    }
                    "skrifa_hinted_smooth" => {
                        let mut pen = ZenoPen::default();
                        let _ = og.draw(&hinter_smooth, &mut pen)?;
                        (pen, lin_adv)
                    }
                    "skrifa_hintless" => {
                        let mut pen = ZenoPen::default();
                        let _ = og.draw(DrawSettings::unhinted(Size::new(ppem as f32), &loc), &mut pen)?;
                        (pen, lin_adv)
                    }
                    "skrifa_clearstem" => {
                        let mut emb = EmboldenPen::new(
                            ZenoPen::default(),
                            DarkeningParams::DEFAULT,
                            ppem as f32,
                            eff_weight,
                        );
                        let _ = og.draw(DrawSettings::unhinted(Size::new(ppem as f32), &loc), &mut emb)?;
                        let (pen, _) = emb.finish();
                        (pen, lin_adv)
                    }
                    _ => unreachable!(),
                };
                let bm = rasterize_commands(&pen.commands, 0.0, &mut scratch, &mut buf);
                vec.push(PositionedGlyph { bm, advance: adv });
            }
            sk_renders.insert(mode, vec);
        }

        // Paint each row cell for this column: top half BoW (white), bottom half WoB (dark), 2x zoomed!
        let cx = left_margin + ci * col_w;
        for (ri, &(key, _)) in rows.iter().enumerate() {
            let ry = header_h + ri * row_h;
            let cell_w = col_w - 8;
            let half_h = (row_h - 6) / 2;

            fill_rect(&mut canvas, canvas_w, canvas_h, cx + 4, ry + 2, cell_w, half_h, [255, 255, 255]);
            fill_rect(&mut canvas, canvas_w, canvas_h, cx + 4, ry + 2 + half_h, cell_w, half_h, [18, 18, 22]);

            let (glyphs_opt, lut) = if key == "skrifa_clearstem_ct" {
                (sk_renders.get("skrifa_clearstem"), &lut_coretext)
            } else if key.starts_with("ft_") {
                (ft_renders.get(key), &lut_stock)
            } else {
                (sk_renders.get(key), &lut_stock)
            };

            if let Some(glyphs) = glyphs_opt {
                // Top: Light BoW (1x on left + 2x zoomed on right)
                blit_string(
                    &mut canvas,
                    canvas_w,
                    canvas_h,
                    (cx + 10) as i32,
                    (ry + 24) as i32,
                    glyphs,
                    1,
                    [0, 0, 0],
                    [255, 255, 255],
                    lut,
                );
                blit_string(
                    &mut canvas,
                    canvas_w,
                    canvas_h,
                    (cx + 96) as i32,
                    (ry + 29) as i32,
                    glyphs,
                    2,
                    [0, 0, 0],
                    [255, 255, 255],
                    lut,
                );
                // Bottom: Dark WoB (1x on left + 2x zoomed on right)
                blit_string(
                    &mut canvas,
                    canvas_w,
                    canvas_h,
                    (cx + 10) as i32,
                    (ry + 2 + half_h + 22) as i32,
                    glyphs,
                    1,
                    [255, 255, 255],
                    [18, 18, 22],
                    lut,
                );
                blit_string(
                    &mut canvas,
                    canvas_w,
                    canvas_h,
                    (cx + 96) as i32,
                    (ry + 2 + half_h + 27) as i32,
                    glyphs,
                    2,
                    [255, 255, 255],
                    [18, 18, 22],
                    lut,
                );
            }
        }
    }

    let file = File::create(out_png)?;
    let mut enc = png::Encoder::new(BufWriter::new(file), canvas_w as u32, canvas_h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(&canvas)?;
    println!("Pixel grid PNG written to {out_png} ({canvas_w}x{canvas_h})");
    Ok(())
}
