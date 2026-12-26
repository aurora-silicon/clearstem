//! Scaler vs Rasterizer vs Compositing Isolation Experiment.
//!
//! Feeds BOTH FreeType hintless outlines AND Skrifa hintless outlines into the exact same
//! Zeno scanline rasterizer, and compares against FreeType's native `ftgrays` rasterizer
//! on the exact same FreeType outlines, plus evaluates `SkMaskGamma` compositing impact.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::process::Command as ProcCommand;

use clearstem::DarkeningParams;
use clearstem::mode::{CoverageLut, Mode, blend_srgb_with_mode};
use clearstem::skrifa_ext::{EmboldenPen, weight_from_font};
use skrifa::instance::Size;
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use swash::zeno::{Command, Point, Scratch};

use crate::metrics::{
    CorpusFace, GlyphBitmap, ZenoPen, bitmap_ink_and_energy, rasterize_commands,
};

fn parse_ft_outline(spec: &str) -> Vec<Command> {
    let mut cmds = Vec::new();
    let mut in_contour = false;
    for tok in spec.split(';').filter(|s| !s.trim().is_empty()) {
        let parts: Vec<&str> = tok.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "M" if parts.len() >= 3 => {
                if in_contour {
                    cmds.push(Command::Close);
                }
                let x: f32 = parts[1].parse().unwrap_or(0.0);
                let y: f32 = parts[2].parse().unwrap_or(0.0);
                cmds.push(Command::MoveTo(Point::new(x, y)));
                in_contour = true;
            }
            "L" if parts.len() >= 3 => {
                let x: f32 = parts[1].parse().unwrap_or(0.0);
                let y: f32 = parts[2].parse().unwrap_or(0.0);
                cmds.push(Command::LineTo(Point::new(x, y)));
            }
            "Q" if parts.len() >= 5 => {
                let cx: f32 = parts[1].parse().unwrap_or(0.0);
                let cy: f32 = parts[2].parse().unwrap_or(0.0);
                let x: f32 = parts[3].parse().unwrap_or(0.0);
                let y: f32 = parts[4].parse().unwrap_or(0.0);
                cmds.push(Command::QuadTo(Point::new(cx, cy), Point::new(x, y)));
            }
            "C" if parts.len() >= 7 => {
                let c1x: f32 = parts[1].parse().unwrap_or(0.0);
                let c1y: f32 = parts[2].parse().unwrap_or(0.0);
                let c2x: f32 = parts[3].parse().unwrap_or(0.0);
                let c2y: f32 = parts[4].parse().unwrap_or(0.0);
                let x: f32 = parts[5].parse().unwrap_or(0.0);
                let y: f32 = parts[6].parse().unwrap_or(0.0);
                cmds.push(Command::CurveTo(
                    Point::new(c1x, c1y),
                    Point::new(c2x, c2y),
                    Point::new(x, y),
                ));
            }
            _ => {}
        }
    }
    if in_contour {
        cmds.push(Command::Close);
    }
    cmds
}

pub fn decode_hex(hex: &str) -> Vec<u8> {
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let hex_val = |b: u8| -> u8 {
        match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => 0,
        }
    };
    let mut i = 0;
    while i + 1 < bytes.len() {
        out.push((hex_val(bytes[i]) << 4) | hex_val(bytes[i + 1]));
        i += 2;
    }
    out
}

/// Mean absolute pixel difference (0..255) over the union of two positioned bitmaps.
fn aligned_mad(a: &GlyphBitmap, b: &GlyphBitmap) -> f64 {
    if a.width == 0 && b.width == 0 {
        return 0.0;
    }
    let ax0 = a.left;
    let ax1 = a.left + a.width as i32;
    let ay1 = a.top;
    let ay0 = a.top - a.height as i32;

    let bx0 = b.left;
    let bx1 = b.left + b.width as i32;
    let by1 = b.top;
    let by0 = b.top - b.height as i32;

    let x0 = ax0.min(bx0);
    let x1 = ax1.max(bx1);
    let y0 = ay0.min(by0);
    let y1 = ay1.max(by1);

    let w = (x1 - x0).max(0) as usize;
    let h = (y1 - y0).max(0) as usize;
    if w == 0 || h == 0 {
        return 0.0;
    }

    let mut sum_abs = 0.0f64;
    let mut non_zero_union = 0usize;
    for gy in y0..y1 {
        for gx in x0..x1 {
            let va = if gx >= ax0 && gx < ax1 && gy >= ay0 && gy < ay1 {
                let row = (ay1 - 1 - gy) as usize;
                let col = (gx - ax0) as usize;
                a.data[row * a.width as usize + col]
            } else {
                0
            };
            let vb = if gx >= bx0 && gx < bx1 && gy >= by0 && gy < by1 {
                let row = (by1 - 1 - gy) as usize;
                let col = (gx - bx0) as usize;
                b.data[row * b.width as usize + col]
            } else {
                0
            };
            if va > 0 || vb > 0 {
                non_zero_union += 1;
                sum_abs += (va as i32 - vb as i32).abs() as f64;
            }
        }
    }
    if non_zero_union == 0 {
        0.0
    } else {
        sum_abs / non_zero_union as f64
    }
}

fn extract_outline_geom(cmds: &[Command]) -> (usize, usize, Vec<(f32, f32)>, (f32, f32, f32, f32)) {
    let mut contours = 0usize;
    let mut segments = 0usize;
    let mut pts = Vec::new();
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut push_p = |p: Point| {
        pts.push((p.x, p.y));
        if p.x < min_x { min_x = p.x; }
        if p.x > max_x { max_x = p.x; }
        if p.y < min_y { min_y = p.y; }
        if p.y > max_y { max_y = p.y; }
    };
    for &c in cmds {
        match c {
            Command::MoveTo(p) => {
                contours += 1;
                push_p(p);
            }
            Command::LineTo(p) => {
                segments += 1;
                push_p(p);
            }
            Command::QuadTo(c0, p) => {
                segments += 1;
                push_p(c0);
                push_p(p);
            }
            Command::CurveTo(c0, c1, p) => {
                segments += 1;
                push_p(c0);
                push_p(c1);
                push_p(p);
            }
            Command::Close => {}
        }
    }
    if pts.is_empty() {
        (0, 0, pts, (0.0, 0.0, 0.0, 0.0))
    } else {
        (contours, segments, pts, (min_x, min_y, max_x, max_y))
    }
}

/// Directed symmetric nearest-point Hausdorff distance between two vertex sets (works even if
/// FreeType and Skrifa emit slightly different degenerate closing LineTo segments).
fn symmetric_vertex_hausdorff(a: &[(f32, f32)], b: &[(f32, f32)]) -> (f64, f64) {
    if a.is_empty() || b.is_empty() {
        return (0.0, 0.0);
    }
    let mut max_d = 0.0f64;
    let mut sum_d = 0.0f64;
    let mut n = 0usize;
    for &(ax, ay) in a {
        let mut best = f64::INFINITY;
        for &(bx, by) in b {
            let d = ((ax - bx) as f64).hypot((ay - by) as f64);
            if d < best {
                best = d;
            }
        }
        if best > max_d {
            max_d = best;
        }
        sum_d += best;
        n += 1;
    }
    for &(bx, by) in b {
        let mut best = f64::INFINITY;
        for &(ax, ay) in a {
            let d = ((ax - bx) as f64).hypot((ay - by) as f64);
            if d < best {
                best = d;
            }
        }
        if best > max_d {
            max_d = best;
        }
        sum_d += best;
        n += 1;
    }
    (max_d, sum_d / n.max(1) as f64)
}

/// Effective perceived ink density after compositing coverage mask on BoW or WoB with a given Mode.
fn composited_perceived_ink(bm: &GlyphBitmap, lut: &CoverageLut, fg: [u8; 3], bg: [u8; 3]) -> f64 {
    let mut sum = 0.0f64;
    let bg_l = bg[0] as f64;
    let fg_l = fg[0] as f64;
    let denom = (fg_l - bg_l).abs().max(1.0);
    for &alpha in &bm.data {
        if alpha == 0 {
            continue;
        }
        let px = blend_srgb_with_mode(lut, fg, bg, alpha);
        sum += (px[0] as f64 - bg_l).abs() / denom;
    }
    sum
}

pub fn run_isolation(
    faces: &[CorpusFace],
    ft_helper: &str,
    ft_ld_path: &str,
    out_csv: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let by_id: HashMap<&str, &CorpusFace> = faces.iter().map(|f| (f.id.as_str(), f)).collect();

    // Build the 7-font isolation set
    let mut iso_faces: Vec<(String, String, String, u32, i32, Vec<u32>)> = Vec::new();
    for id in [
        "inter_var_400",
        "ibm_plex_sans_reg",
        "noto_sans_reg",
        "source_serif_reg",
        "noto_cjk_jp_reg",
        "noto_sans_arabic_reg",
    ] {
        if let Some(f) = by_id.get(id) {
            iso_faces.push((
                f.id.clone(),
                f.label.clone(),
                f.path.clone(),
                f.face_index,
                f.wght_override,
                f.sample_gids.clone(),
            ));
        }
    }

    // Add Liberation Sans Regular from system fonts
    let lib_path = "/usr/share/fonts/liberation/LiberationSans-Regular.ttf";
    if let Ok(bytes) = fs::read(lib_path) {
        if let Ok(font) = FontRef::from_index(&bytes, 0) {
            let gids: Vec<u32> = "HeanogsmRM"
                .chars()
                .filter_map(|c| font.charmap().map(c).map(|g| g.to_u32()))
                .collect();
            iso_faces.push((
                "liberation_sans_reg".to_string(),
                "Liberation Sans Regular".to_string(),
                lib_path.to_string(),
                0,
                0,
                gids,
            ));
        }
    }

    let mut csv = fs::File::create(out_csv)?;
    writeln!(
        csv,
        "id,label,ppem,ft_contours_avg,sk_contours_avg,ft_segments_avg,sk_segments_avg,outline_cbox_max_err_px,outline_vertex_max_err_px,outline_vertex_mean_err_px,ink_ft_ftgrays,ink_ft_zeno,ink_skrifa_zeno,rasterizer_ink_delta_pct,scaler_ink_delta_pct,rasterizer_mad_u8,scaler_mad_u8,swing_ft_ftgrays_pct,swing_ft_zeno_pct,swing_skrifa_zeno_pct,bow_stock_ink,bow_gamma18_ink,bow_coretext_ink,bow_accurate_ink,wob_stock_ink,wob_gamma18_ink,wob_coretext_ink,wob_accurate_ink,bow_clearstem_coretext_ink,wob_clearstem_coretext_ink,gamma18_bow_shift_pct,coretext_bow_shift_pct,clearstem_outline_shift_pct"
    )?;

    let lut_stock = CoverageLut::new(Mode::Stock);
    let lut_gamma18 = CoverageLut::new(Mode::Linear {
        gamma: 1.8,
        contrast: 0.0,
    });
    let lut_coretext = CoverageLut::new(Mode::CoreText);
    let lut_accurate = CoverageLut::new(Mode::Accurate);

    let mut scratch = Scratch::new();
    let mut buf = Vec::new();
    let ppem = 14u32;
    let shifts = [0.0f32, 0.25, 0.50, 0.75];

    println!("=== Scaler vs Rasterizer vs SkMaskGamma Isolation (@ 14 ppem) ===");
    for (id, label, path, fidx, wght, gids) in &iso_faces {
        let gid_arg = gids
            .iter()
            .map(|g| g.to_string())
            .collect::<Vec<_>>()
            .join(",");

        let mut cmd = ProcCommand::new(ft_helper);
        cmd.args([
            "iso",
            path,
            &fidx.to_string(),
            &wght.to_string(),
            &ppem.to_string(),
            &gid_arg,
        ]);
        if !ft_ld_path.is_empty() {
            cmd.env("LD_LIBRARY_PATH", ft_ld_path);
        }
        let output = cmd.output()?;
        if !output.status.success() {
            eprintln!("WARN: ft_iso_helper failed for {id}");
            continue;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);

        let mut ft_outlines: HashMap<u32, Vec<Command>> = HashMap::new();
        let mut ft_bmps: HashMap<(u32, usize), GlyphBitmap> = HashMap::new();

        for line in stdout.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.is_empty() {
                continue;
            }
            if cols[0] == "OUTLINE" && cols.len() >= 4 {
                let gid: u32 = cols[1].parse().unwrap_or(0);
                ft_outlines.insert(gid, parse_ft_outline(cols[3]));
            } else if cols[0] == "BMP" && cols.len() >= 9 {
                let gid: u32 = cols[1].parse().unwrap_or(0);
                let sidx: usize = cols[2].parse().unwrap_or(0);
                let bm = GlyphBitmap {
                    left: cols[3].parse().unwrap_or(0),
                    top: cols[4].parse().unwrap_or(0),
                    width: cols[5].parse().unwrap_or(0),
                    height: cols[6].parse().unwrap_or(0),
                    data: decode_hex(cols[8]),
                };
                ft_bmps.insert((gid, sidx), bm);
            }
        }

        let bytes = fs::read(path)?;
        let font = FontRef::from_index(&bytes, *fidx)?;
        let outlines = font.outline_glyphs();
        let loc = if *wght > 0 {
            font.axes().location([(Tag::new(b"wght"), *wght as f32)])
        } else {
            font.axes().location(std::iter::empty::<(Tag, f32)>())
        };
        let eff_weight = weight_from_font(&font, loc.coords());

        let mut sum_ft_c = 0usize;
        let mut sum_sk_c = 0usize;
        let mut sum_ft_s = 0usize;
        let mut sum_sk_s = 0usize;
        let mut max_cbox_err = 0.0f64;
        let mut max_vtx_err = 0.0f64;
        let mut sum_vtx_err = 0.0f64;

        let mut sum_ink_ft_ft = 0.0;
        let mut sum_ink_ft_zn = 0.0;
        let mut sum_ink_sk_zn = 0.0;
        let mut sum_ink_sk_cs = 0.0;
        let mut sum_mad_ras = 0.0;
        let mut sum_mad_scl = 0.0;
        let mut sum_sw_ft_ft = 0.0;
        let mut sum_sw_ft_zn = 0.0;
        let mut sum_sw_sk_zn = 0.0;

        let mut bow_stock = 0.0;
        let mut bow_g18 = 0.0;
        let mut bow_ct = 0.0;
        let mut bow_acc = 0.0;
        let mut wob_stock = 0.0;
        let mut wob_g18 = 0.0;
        let mut wob_ct = 0.0;
        let mut wob_acc = 0.0;
        let mut bow_cs_ct = 0.0;
        let mut wob_cs_ct = 0.0;
        let mut count = 0usize;

        for &gid in gids {
            let Some(ft_cmds) = ft_outlines.get(&gid) else {
                continue;
            };
            let Some(ft_bm0) = ft_bmps.get(&(gid, 0)) else {
                continue;
            };
            let Some(sk_glyph) = outlines.get(GlyphId::from(gid)) else {
                continue;
            };

            let mut sk_pen = ZenoPen::default();
            sk_glyph.draw(DrawSettings::unhinted(Size::new(ppem as f32), &loc), &mut sk_pen)?;

            // 1. Pre-rasterization outline geometry diff (FreeType vs Skrifa)
            let (fc, fs_n, fpts, fbox) = extract_outline_geom(ft_cmds);
            let (sc, ss_n, spts, sbox) = extract_outline_geom(&sk_pen.commands);
            sum_ft_c += fc;
            sum_sk_c += sc;
            sum_ft_s += fs_n;
            sum_sk_s += ss_n;
            let cbox_err = (fbox.0 - sbox.0)
                .abs()
                .max((fbox.1 - sbox.1).abs())
                .max((fbox.2 - sbox.2).abs())
                .max((fbox.3 - sbox.3).abs()) as f64;
            if cbox_err > max_cbox_err {
                max_cbox_err = cbox_err;
            }
            let (vmax, vmean) = symmetric_vertex_hausdorff(&fpts, &spts);
            if vmax > max_vtx_err {
                max_vtx_err = vmax;
            }
            sum_vtx_err += vmean;

            let mut emb = EmboldenPen::new(
                ZenoPen::default(),
                DarkeningParams::DEFAULT,
                ppem as f32,
                eff_weight,
            );
            sk_glyph.draw(DrawSettings::unhinted(Size::new(ppem as f32), &loc), &mut emb)?;
            let (sk_cs_pen, _) = emb.finish();

            let ft_zn0 = rasterize_commands(ft_cmds, 0.0, &mut scratch, &mut buf);
            let sk_zn0 = rasterize_commands(&sk_pen.commands, 0.0, &mut scratch, &mut buf);
            let sk_cs0 = rasterize_commands(&sk_cs_pen.commands, 0.0, &mut scratch, &mut buf);

            let (i_ff, _) = bitmap_ink_and_energy(ft_bm0);
            let (i_fz, _) = bitmap_ink_and_energy(&ft_zn0);
            let (i_sz, _) = bitmap_ink_and_energy(&sk_zn0);
            let (i_cs, _) = bitmap_ink_and_energy(&sk_cs0);

            sum_ink_ft_ft += i_ff;
            sum_ink_ft_zn += i_fz;
            sum_ink_sk_zn += i_sz;
            sum_ink_sk_cs += i_cs;
            sum_mad_ras += aligned_mad(ft_bm0, &ft_zn0);
            sum_mad_scl += aligned_mad(&ft_zn0, &sk_zn0);

            // Subpixel contrast-energy swing across 4 phases
            let mut e_ff = [0.0; 4];
            let mut e_fz = [0.0; 4];
            let mut e_sz = [0.0; 4];
            for (si, &dx) in shifts.iter().enumerate() {
                if let Some(bm) = ft_bmps.get(&(gid, si)) {
                    e_ff[si] = bitmap_ink_and_energy(bm).1;
                }
                let bm_fz = rasterize_commands(ft_cmds, dx, &mut scratch, &mut buf);
                e_fz[si] = bitmap_ink_and_energy(&bm_fz).1;
                let bm_sz = rasterize_commands(&sk_pen.commands, dx, &mut scratch, &mut buf);
                e_sz[si] = bitmap_ink_and_energy(&bm_sz).1;
            }
            let swing = |arr: [f64; 4]| -> f64 {
                let mn = arr.iter().copied().fold(f64::INFINITY, f64::min);
                let mx = arr.iter().copied().fold(0.0f64, f64::max);
                if mx > 1e-6 {
                    (mx - mn) / mx * 100.0
                } else {
                    0.0
                }
            };
            sum_sw_ft_ft += swing(e_ff);
            sum_sw_ft_zn += swing(e_fz);
            sum_sw_sk_zn += swing(e_sz);

            // Compositing isolation on sk_zn0 (hintless) & sk_cs0 (clearstem)
            bow_stock += composited_perceived_ink(&sk_zn0, &lut_stock, [0, 0, 0], [255, 255, 255]);
            bow_g18 += composited_perceived_ink(&sk_zn0, &lut_gamma18, [0, 0, 0], [255, 255, 255]);
            bow_ct += composited_perceived_ink(&sk_zn0, &lut_coretext, [0, 0, 0], [255, 255, 255]);
            bow_acc += composited_perceived_ink(&sk_zn0, &lut_accurate, [0, 0, 0], [255, 255, 255]);
            wob_stock += composited_perceived_ink(&sk_zn0, &lut_stock, [255, 255, 255], [0, 0, 0]);
            wob_g18 += composited_perceived_ink(&sk_zn0, &lut_gamma18, [255, 255, 255], [0, 0, 0]);
            wob_ct += composited_perceived_ink(&sk_zn0, &lut_coretext, [255, 255, 255], [0, 0, 0]);
            wob_acc += composited_perceived_ink(&sk_zn0, &lut_accurate, [255, 255, 255], [0, 0, 0]);
            bow_cs_ct += composited_perceived_ink(&sk_cs0, &lut_coretext, [0, 0, 0], [255, 255, 255]);
            wob_cs_ct += composited_perceived_ink(&sk_cs0, &lut_coretext, [255, 255, 255], [0, 0, 0]);

            count += 1;
        }

        if count == 0 {
            continue;
        }
        let n = count as f64;
        let m_ff = sum_ink_ft_ft / n;
        let m_fz = sum_ink_ft_zn / n;
        let m_sz = sum_ink_sk_zn / n;
        let m_cs = sum_ink_sk_cs / n;

        let ras_delta_pct = (m_fz - m_ff).abs() / m_ff.max(1e-6) * 100.0;
        let scl_delta_pct = (m_sz - m_fz).abs() / m_fz.max(1e-6) * 100.0;
        let g18_bow_shift = (bow_g18 / n - bow_stock / n) / (bow_stock / n).max(1e-6) * 100.0;
        let ct_bow_shift = (bow_ct / n - bow_stock / n) / (bow_stock / n).max(1e-6) * 100.0;
        let cs_outline_shift = (m_cs - m_sz) / m_sz.max(1e-6) * 100.0;

        println!(
            "  {label:28} | geom: cbox_err={max_cbox_err:.5}px vtx_max={max_vtx_err:.5}px (seg {:.1} vs {:.1}) | ras_d={ras_delta_pct:5.3}% (MAD={:4.2}) | scl_d={scl_delta_pct:5.3}% (MAD={:4.2}) | g18_BoW={g18_bow_shift:+6.2}% | cs_out={cs_outline_shift:+6.2}%",
            sum_ft_s as f64 / n,
            sum_sk_s as f64 / n,
            sum_mad_ras / n,
            sum_mad_scl / n
        );

        writeln!(
            csv,
            "{id},\"{label}\",{ppem},{:.2},{:.2},{:.2},{:.2},{max_cbox_err:.6},{max_vtx_err:.6},{:.6},{m_ff:.5},{m_fz:.5},{m_sz:.5},{ras_delta_pct:.4},{scl_delta_pct:.4},{:.3},{:.3},{:.3},{:.3},{:.3},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{g18_bow_shift:.3},{ct_bow_shift:.3},{cs_outline_shift:.3}",
            sum_ft_c as f64 / n,
            sum_sk_c as f64 / n,
            sum_ft_s as f64 / n,
            sum_sk_s as f64 / n,
            sum_vtx_err / n,
            sum_mad_ras / n,
            sum_mad_scl / n,
            sum_sw_ft_ft / n,
            sum_sw_ft_zn / n,
            sum_sw_sk_zn / n,
            bow_stock / n,
            bow_g18 / n,
            bow_ct / n,
            bow_acc / n,
            wob_stock / n,
            wob_g18 / n,
            wob_ct / n,
            wob_acc / n,
            bow_cs_ct / n,
            wob_cs_ct / n,
        )?;
    }

    println!("Isolation CSV written to {out_csv}");
    Ok(())
}
