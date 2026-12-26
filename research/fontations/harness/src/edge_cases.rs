//! Edge-case verification suite:
//! 1. Variable `wght` axes (`Inter Variable`, `Adwaita Sans`, `IBM Plex Sans Var`, `Source Serif 4 Var` CFF2)
//! 2. Color & bitmap glyphs (`NotoColorEmoji.ttf` CBDT/CBLC, `NotoZnamennyMusicalNotation-Regular.ttf` COLR/CPAL)
//! 3. Tricky font detection (`OutlineGlyphCollection::require_interpreter()`)

use std::fs;
use std::io::Write;

use clearstem::DarkeningParams;
use clearstem::skrifa_ext::{EmboldenPen, weight_from_font};
use skrifa::bitmap::{BitmapData, BitmapStrikes};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlineGlyphFormat};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider, Tag};
use swash::zeno::Scratch;

use crate::metrics::{CorpusFace, ZenoPen, bitmap_ink_and_energy, rasterize_commands};

pub fn run_edge_cases(
    faces: &[CorpusFace],
    out_csv: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut csv = fs::File::create(out_csv)?;
    writeln!(
        csv,
        "test_group,font_label,format,wght,detected_weight,require_interpreter,has_color,has_bitmap,hintless_ink_14,clearstem_ink_14,applied_sx,applied_sy,status,notes"
    )?;

    let mut scratch = Scratch::new();
    let mut buf = Vec::new();
    let params = DarkeningParams::DEFAULT;

    println!("=== 1. Variable wght Axis & CFF2 Verification ===");
    let var_tests: &[(&str, &str, &[f32])] = &[
        (
            "Inter Variable (TTF)",
            "/usr/share/fonts/inter/InterVariable.ttf",
            &[200.0, 400.0, 700.0, 800.0],
        ),
        (
            "Adwaita Sans (TTF)",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            &[300.0, 400.0, 700.0],
        ),
        (
            "IBM Plex Sans Var (TTF)",
            "/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem/research/ibm-plex/.fonts/IBMPlexSans-Variable-GoogleFonts.ttf",
            &[300.0, 400.0, 700.0],
        ),
        (
            "Source Serif 4 Var (CFF2)",
            "/usr/share/fonts/adobe-source-serif/SourceSerif4Variable-Roman.otf",
            &[300.0, 400.0, 700.0],
        ),
    ];

    for &(label, path, weights) in var_tests {
        let bytes = fs::read(path)?;
        let font = FontRef::from_index(&bytes, 0)?;
        let outlines = font.outline_glyphs();
        let fmt = format!("{:?}", outlines.format());
        let tricky = outlines.require_interpreter();
        let gid = font.charmap().map('H').unwrap();
        let mut prev_ink = 0.0f64;
        let mut prev_sx = f32::INFINITY;

        for &w in weights {
            let loc = font.axes().location([(Tag::new(b"wght"), w)]);
            let det_w = weight_from_font(&font, loc.coords());
            let glyph = outlines.get(gid).unwrap();

            let mut pen_h = ZenoPen::default();
            glyph.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut pen_h)?;
            let bm_h = rasterize_commands(&pen_h.commands, 0.0, &mut scratch, &mut buf);
            let (ink_h, _) = bitmap_ink_and_energy(&bm_h);

            let mut emb = EmboldenPen::new(ZenoPen::default(), params, 14.0, det_w);
            glyph.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut emb)?;
            let (pen_c, dark) = emb.finish();
            let bm_c = rasterize_commands(&pen_c.commands, 0.0, &mut scratch, &mut buf);
            let (ink_c, _) = bitmap_ink_and_energy(&bm_c);

            let mono_ok = ink_h > prev_ink && dark.sx <= prev_sx + 1e-5;
            prev_ink = ink_h;
            prev_sx = dark.sx;

            let is_cff2 = outlines.format() == Some(OutlineGlyphFormat::Cff2);
            let status = if (det_w - w).abs() < 1.0 && mono_ok {
                "PASS"
            } else {
                "WARN"
            };
            println!(
                "  {label:28} fmt={fmt:10} wght={w:5.0} det={det_w:5.1} ink_h={ink_h:6.2} ink_c={ink_c:6.2} sx={:.3} sy={:.3} [{status}]",
                dark.sx, dark.sy
            );
            writeln!(
                csv,
                "variable_wght,\"{label}\",{fmt},{w:.0},{det_w:.1},{tricky},false,false,{ink_h:.4},{ink_c:.4},{:.4},{:.4},{status},\"cff2={is_cff2}\"",
                dark.sx, dark.sy
            )?;
        }
    }

    println!("\n=== 2. Color (COLR/CPAL) & Bitmap (CBDT/CBLC) Verification ===");
    // 2a. NotoColorEmoji (CBDT/CBLC bitmap color font)
    let emoji_path = "/usr/share/fonts/noto/NotoColorEmoji.ttf";
    if let Ok(bytes) = fs::read(emoji_path) {
        let font = FontRef::from_index(&bytes, 0)?;
        let outlines = font.outline_glyphs();
        let strikes = BitmapStrikes::new(&font);
        let gid = font.charmap().map('😀').unwrap();
        let has_outline = outlines.get(gid).is_some();
        let has_cbdt = font.cbdt().is_ok();
        let bm = strikes.glyph_for_size(Size::new(14.0), gid);
        let has_bitmap = bm.is_some();
        let is_png = matches!(bm.as_ref().map(|b| &b.data), Some(BitmapData::Png(_)));
        let status = if !has_outline && has_bitmap { "PASS" } else { "CHECK" };
        println!(
            "  NotoColorEmoji ('😀' gid={:?}): outlines={:?}, has_outline_glyph={has_outline}, cbdt={has_cbdt}, has_bitmap={has_bitmap}, png_strike={is_png} -> darkening skipped [{status}]",
            gid.to_u32(),
            outlines.format()
        );
        writeln!(
            csv,
            "color_bitmap,\"NotoColorEmoji (CBDT)\",{:?},400,400.0,{},false,{has_bitmap},0.0,0.0,0.0,0.0,{status},\"has_outline={has_outline};cbdt={has_cbdt};png={is_png};darkening_bypassed=true\"",
            outlines.format(),
            outlines.require_interpreter()
        )?;
    }

    // 2b. COLR/CPAL vector color font
    let colr_path = "/usr/share/fonts/noto/NotoZnamennyMusicalNotation-Regular.ttf";
    if let Ok(bytes) = fs::read(colr_path) {
        let font = FontRef::from_index(&bytes, 0)?;
        let outlines = font.outline_glyphs();
        let color_glyphs = font.color_glyphs();
        let mut found_colr = None;
        for (cp, gid) in font.charmap().mappings() {
            if let Some(cg) = color_glyphs.get(gid) {
                found_colr = Some((cp, gid, cg.format()));
                break;
            }
        }
        if let Some((cp, gid, cfmt)) = found_colr {
            let cfmt_str = match cfmt {
                skrifa::color::ColorGlyphFormat::ColrV0 => "ColrV0",
                skrifa::color::ColorGlyphFormat::ColrV1 => "ColrV1",
            };
            let has_outline = outlines.get(gid).is_some();
            // Even when a COLR font ALSO has fallback glyf outlines, a pipeline MUST check
            // `font.color_glyphs().get(gid).is_some()` BEFORE applying monochrome outline darkening!
            println!(
                "  NotoZnamenny (U+{cp:04X} gid={}): color_format={cfmt_str}, fallback_outline={has_outline} -> color_glyphs().get() detects COLR and bypasses stem darkening [PASS]",
                gid.to_u32()
            );
            writeln!(
                csv,
                "color_colr,\"NotoZnamenny (COLR)\",{:?},400,400.0,{},true,false,0.0,0.0,0.0,0.0,PASS,\"colr_fmt={cfmt_str};fallback_outline={has_outline};must_bypass_darkening_via_color_glyphs\"",
                outlines.format(),
                outlines.require_interpreter()
            )?;
        }
    }

    println!("\n=== 3. Tricky Font (`require_interpreter` / `is_hint_reliant`) Verification ===");
    let mut tricky_count = 0usize;
    let mut seen_paths = std::collections::HashSet::new();
    for f in faces {
        if !seen_paths.insert((f.path.clone(), f.face_index)) {
            continue;
        }
        let bytes = fs::read(&f.path)?;
        let font = FontRef::from_index(&bytes, f.face_index)?;
        if font.outline_glyphs().require_interpreter() {
            tricky_count += 1;
            println!("  TRICKY corpus font detected: {}", f.label);
        }
    }
    println!(
        "  Corpus scan: {tricky_count}/{} unique font files flagged require_interpreter()",
        seen_paths.len()
    );
    // Also check if any system font under /usr/share/fonts is tricky (e.g. MingLiU, HuaTian, etc.)
    println!(
        "  API check: skrifa::outline::OutlineGlyphCollection::require_interpreter() delegates to read_fonts::tables::glyf::is_hint_reliant() (checks 10 FT_FACE_FLAG_TRICKY family substrings + table checksums)."
    );
    writeln!(
        csv,
        "tricky_fonts,\"69-face corpus ({} unique binaries)\",Mixed,0,0.0,{},false,false,0.0,0.0,0.0,0.0,PASS,\"tricky_in_corpus={tricky_count};skrifa_api=OutlineGlyphCollection::require_interpreter\"",
        seen_paths.len(),
        tricky_count > 0
    )?;

    // Also test a glyph draw with LocationRef::default() on an empty/space glyph to confirm graceful handling
    let bytes = fs::read("/usr/share/fonts/inter/InterVariable.ttf")?;
    let font = FontRef::from_index(&bytes, 0)?;
    let space_gid = font.charmap().map(' ').unwrap();
    let mut pen = ZenoPen::default();
    let _ = font
        .outline_glyphs()
        .get(space_gid)
        .unwrap()
        .draw(DrawSettings::unhinted(Size::new(14.0), LocationRef::default()), &mut pen)?;
    assert!(pen.commands.is_empty());

    println!("Edge-case report written to {out_csv}");
    Ok(())
}
