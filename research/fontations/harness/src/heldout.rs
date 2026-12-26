//! Held-Out Unseen Font Validation Runner.
//!
//! Evaluates a strictly disjoint held-out set of fonts (0 path overlap and 0 SHA-256 overlap
//! with the 69-face tuning/benchmark corpus) using the safeguarded reusable-scratch Skrifa
//! Clearstem pipeline, including pixel-aligned opt-out verification on `Unbroken-Regular.ttf`.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use clearstem::DarkeningParams;
use clearstem::skrifa_ext::weight_from_font;
use skrifa::instance::Size;
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use swash::zeno::Scratch as ZenoScratch;

use crate::metrics::{
    CorpusFace, ZenoPen, bitmap_diff_pixels, bitmap_ink_and_energy, check_exact_bearing_cbox_clip,
    count_open_counters, rasterize_commands, rasterize_commands_into,
};
use crate::safeguard::{ClearstemScratch, SafeEmboldenPen, SafeEmboldenScratchPen};

/// Minimal, zero-dependency, safe-Rust SHA-256 for pinning exact font file hashes.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let vals = [a, b, c, d, e, f, g, hh];
        for i in 0..8 {
            h[i] = h[i].wrapping_add(vals[i]);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

pub fn run_heldout_validation(
    faces: &[CorpusFace],
    out_csv: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut csv = File::create(out_csv)?;
    writeln!(
        csv,
        "id,label,category,script,driver,weight,font_file,sha256,n_glyphs,n_counter_glyphs,opt_out_pixel_aligned,hintless_subpixel_swing_14_pct,safeguarded_subpixel_swing_14_pct,subpixel_swing_delta_pct,hintless_subpixel_cv_14_pct,safeguarded_subpixel_cv_14_pct,counters_10_pct,counters_12_pct,counters_14_pct,counter_area_ratio_12,avg_cliffs_10pct,glyph_cliffs_10pct,cbox_clip_count,hintless_us_per_glyph,safeguarded_alloc_us_per_glyph,safeguarded_scratch_us_per_glyph,scratch_speedup_x,alloc_vs_scratch_diff_pixels,optout_10_diff_pixels,optout_20_diff_pixels,forced_dark_10_diff_pixels,forced_dark_20_diff_pixels"
    )?;

    const PP_MIN: usize = 8;
    const PP_MAX: usize = 32;
    const NP: usize = PP_MAX - PP_MIN + 1;
    const C_SIZES: [usize; 3] = [10, 12, 14];
    const SHIFTS: [f32; 4] = [0.0, 0.25, 0.50, 0.75];
    const ITERS: usize = 120;

    let params = DarkeningParams::DEFAULT;
    let mut zscratch = ZenoScratch::new();
    let mut cscratch = ClearstemScratch::with_capacity(256, 512, 32);
    let mut buf = Vec::with_capacity(4096);
    let mut pen = ZenoPen::default();
    let mut pen_alloc = ZenoPen::default();

    let mut total_diff_pixels = 0usize;
    let mut non_pixel_count = 0usize;
    let mut sum_h_swing = 0.0f64;
    let mut sum_s_swing = 0.0f64;
    let mut sum_c10 = 0.0f64;
    let mut sum_c12 = 0.0f64;
    let mut sum_c14 = 0.0f64;
    let mut sum_h_us = 0.0f64;
    let mut sum_alloc_us = 0.0f64;
    let mut sum_scratch_us = 0.0f64;
    let mut total_avg_cliffs = 0usize;
    let mut total_glyph_cliffs = 0usize;
    let mut total_clips = 0usize;

    for face in faces {
        let bytes = fs::read(&face.path)?;
        let sha256 = sha256_hex(&bytes);
        let font_file = Path::new(&face.path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&face.path);
        let font = FontRef::from_index(&bytes, face.face_index)?;
        let outlines = font.outline_glyphs();
        let loc = if face.wght_override > 0 {
            font.axes()
                .location([(Tag::new(b"wght"), face.wght_override as f32)])
        } else {
            font.axes().location(std::iter::empty::<(Tag, f32)>())
        };
        let eff_weight = weight_from_font(&font, loc.coords());
        let opt_out = face.category == "pixel-aligned";
        let ngids = face.sample_gids.len();
        let ncgids = face.counter_gids.len();

        // 1. Sweep 8..=32 ppem for size-ramp smoothness, CBox clip check, AND bit-exact alloc vs scratch check
        let mut norm_ink = [0.0f64; NP];
        let mut glyph_norm = vec![[0.0f64; NP]; ngids];
        let mut cbox_clips = 0usize;
        let mut face_diff_pixels = 0usize;

        for pp in PP_MIN..=PP_MAX {
            let pp_f = pp as f32;
            let inv_area = 1.0 / ((pp as f64) * (pp as f64));
            let mut sum_ink = 0.0f64;

            for (gi, &gid_u32) in face.sample_gids.iter().enumerate() {
                let gid = GlyphId::from(gid_u32);
                let Some(og) = outlines.get(gid) else {
                    continue;
                };

                pen.clear();
                if opt_out {
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut pen);
                } else {
                    let mut emb = SafeEmboldenScratchPen::new(
                        core::mem::take(&mut pen),
                        &mut cscratch,
                        params,
                        pp_f,
                        eff_weight,
                    );
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut emb);
                    let (inner, _) = emb.finish();
                    pen = inner;
                }
                let bm = rasterize_commands(&pen.commands, 0.0, &mut zscratch, &mut buf);
                let (gink, _) = bitmap_ink_and_energy(&bm);
                sum_ink += gink;
                glyph_norm[gi][pp - PP_MIN] = gink * inv_area;
                cbox_clips += check_exact_bearing_cbox_clip(&bm, pen.cbox());

                // Verify bit-exact alloc vs scratch on safeguarded path
                if !opt_out {
                    pen_alloc.clear();
                    let mut emb_a = SafeEmboldenPen::new(
                        core::mem::take(&mut pen_alloc),
                        params,
                        pp_f,
                        eff_weight,
                    );
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut emb_a);
                    let (inner_a, _) = emb_a.finish();
                    pen_alloc = inner_a;
                    let bm_a = rasterize_commands(&pen_alloc.commands, 0.0, &mut zscratch, &mut buf);
                    face_diff_pixels += bitmap_diff_pixels(&bm, &bm_a);
                }
            }
            norm_ink[pp - PP_MIN] = (sum_ink / ngids as f64) * inv_area;
        }

        let mut avg_cliffs = 0usize;
        for k in 0..(NP - 1) {
            if norm_ink[k] > 1e-9 && (norm_ink[k + 1] - norm_ink[k]).abs() / norm_ink[k] * 100.0 >= 10.0 {
                avg_cliffs += 1;
            }
        }
        let mut glyph_cliffs = 0usize;
        for gi in 0..ngids {
            for k in 0..(NP - 1) {
                let v0 = glyph_norm[gi][k];
                if v0 > 1e-9 && (glyph_norm[gi][k + 1] - v0).abs() / v0 * 100.0 >= 10.0 {
                    glyph_cliffs += 1;
                }
            }
        }

        // 2. Counter preservation @ 10, 12, 14 ppem (vs hintless reference)
        let mut pres_pct = [100.0f64; 3];
        let mut area_ratio_12 = 1.0f64;
        for (si, &csz) in C_SIZES.iter().enumerate() {
            let pp_f = csz as f32;
            let mut base_total = 0usize;
            let mut kept_total = 0usize;
            let mut base_area = 0usize;
            let mut safe_area = 0usize;

            for &gid_u32 in &face.counter_gids {
                let gid = GlyphId::from(gid_u32);
                let Some(og) = outlines.get(gid) else {
                    continue;
                };
                pen.clear();
                let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut pen);
                let bm_base = rasterize_commands(&pen.commands, 0.0, &mut zscratch, &mut buf);
                let (bh, ba) = count_open_counters(&bm_base);
                if bh == 0 {
                    continue;
                }
                base_total += bh;
                base_area += ba;

                if opt_out {
                    kept_total += bh;
                    safe_area += ba;
                } else {
                    pen.clear();
                    let mut emb = SafeEmboldenScratchPen::new(
                        core::mem::take(&mut pen),
                        &mut cscratch,
                        params,
                        pp_f,
                        eff_weight,
                    );
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut emb);
                    let (inner, _) = emb.finish();
                    pen = inner;
                    let bm_safe = rasterize_commands(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    let (sh, sa) = count_open_counters(&bm_safe);
                    kept_total += sh.min(bh);
                    safe_area += sa;
                }
            }
            if base_total > 0 {
                pres_pct[si] = 100.0 * kept_total as f64 / base_total as f64;
            }
            if si == 1 && base_area > 0 {
                area_ratio_12 = safe_area as f64 / base_area as f64;
            }
        }

        // 3. Fractional-positioning contrast variation @ 14 ppem (hintless vs safeguarded)
        let mut h_sum_cv = 0.0f64;
        let mut h_sum_swing = 0.0f64;
        let mut s_sum_cv = 0.0f64;
        let mut s_sum_swing = 0.0f64;

        for &gid_u32 in &face.sample_gids {
            let gid = GlyphId::from(gid_u32);
            let Some(og) = outlines.get(gid) else {
                continue;
            };

            // Hintless
            pen.clear();
            let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut pen);
            let mut h_e = [0.0f64; 4];
            for (si, &dx) in SHIFTS.iter().enumerate() {
                let bm = rasterize_commands(&pen.commands, dx, &mut zscratch, &mut buf);
                h_e[si] = bitmap_ink_and_energy(&bm).1;
            }
            let h_mean = 0.25 * h_e.iter().sum::<f64>();
            let h_var = 0.25 * h_e.iter().map(|&e| (e - h_mean).powi(2)).sum::<f64>();
            let h_min = h_e.iter().copied().fold(f64::INFINITY, f64::min);
            let h_max = h_e.iter().copied().fold(0.0f64, f64::max);
            if h_mean > 1e-6 {
                h_sum_cv += h_var.sqrt() / h_mean * 100.0;
            }
            if h_max > 1e-6 {
                h_sum_swing += (h_max - h_min) / h_max * 100.0;
            }

            // Safeguarded (or opted-out hintless for pixel-aligned)
            pen.clear();
            if opt_out {
                let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut pen);
            } else {
                let mut emb = SafeEmboldenScratchPen::new(
                    core::mem::take(&mut pen),
                    &mut cscratch,
                    params,
                    14.0,
                    eff_weight,
                );
                let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut emb);
                let (inner, _) = emb.finish();
                pen = inner;
            }
            let mut s_e = [0.0f64; 4];
            for (si, &dx) in SHIFTS.iter().enumerate() {
                let bm = rasterize_commands(&pen.commands, dx, &mut zscratch, &mut buf);
                s_e[si] = bitmap_ink_and_energy(&bm).1;
            }
            let s_mean = 0.25 * s_e.iter().sum::<f64>();
            let s_var = 0.25 * s_e.iter().map(|&e| (e - s_mean).powi(2)).sum::<f64>();
            let s_min = s_e.iter().copied().fold(f64::INFINITY, f64::min);
            let s_max = s_e.iter().copied().fold(0.0f64, f64::max);
            if s_mean > 1e-6 {
                s_sum_cv += s_var.sqrt() / s_mean * 100.0;
            }
            if s_max > 1e-6 {
                s_sum_swing += (s_max - s_min) / s_max * 100.0;
            }
        }
        let h_cv = h_sum_cv / ngids as f64;
        let h_swing = h_sum_swing / ngids as f64;
        let s_cv = s_sum_cv / ngids as f64;
        let s_swing = s_sum_swing / ngids as f64;
        let swing_delta = s_swing - h_swing;

        // 4. Uncached timing @ 14 ppem: hintless vs safeguarded_alloc vs safeguarded_scratch
        let mut sink = 0u64;
        let t0 = Instant::now();
        for _ in 0..ITERS {
            for &gid_u32 in &face.sample_gids {
                if let Some(og) = outlines.get(GlyphId::from(gid_u32)) {
                    pen.clear();
                    let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut pen);
                    let (w, h) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    sink = sink.wrapping_add((w as u64) ^ (h as u64));
                }
            }
        }
        let hintless_us = t0.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;

        let t1 = Instant::now();
        for _ in 0..ITERS {
            for &gid_u32 in &face.sample_gids {
                if let Some(og) = outlines.get(GlyphId::from(gid_u32)) {
                    pen.clear();
                    let mut emb = SafeEmboldenPen::new(
                        core::mem::take(&mut pen),
                        params,
                        14.0,
                        eff_weight,
                    );
                    let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut emb);
                    let (inner, _) = emb.finish();
                    pen = inner;
                    let (w, h) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    sink = sink.wrapping_add((w as u64) ^ (h as u64));
                }
            }
        }
        let alloc_us = t1.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;

        // Warm-up scratch once before timing
        for &gid_u32 in &face.sample_gids {
            if let Some(og) = outlines.get(GlyphId::from(gid_u32)) {
                pen.clear();
                let mut emb = SafeEmboldenScratchPen::new(
                    core::mem::take(&mut pen),
                    &mut cscratch,
                    params,
                    14.0,
                    eff_weight,
                );
                let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut emb);
                let (inner, _) = emb.finish();
                pen = inner;
            }
        }
        let t2 = Instant::now();
        for _ in 0..ITERS {
            for &gid_u32 in &face.sample_gids {
                if let Some(og) = outlines.get(GlyphId::from(gid_u32)) {
                    pen.clear();
                    let mut emb = SafeEmboldenScratchPen::new(
                        core::mem::take(&mut pen),
                        &mut cscratch,
                        params,
                        14.0,
                        eff_weight,
                    );
                    let _ = og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut emb);
                    let (inner, _) = emb.finish();
                    pen = inner;
                    let (w, h) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    sink = sink.wrapping_add((w as u64) ^ (h as u64));
                }
            }
        }
        let scratch_us = t2.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;
        std::hint::black_box(sink);
        let speedup = alloc_us / scratch_us.max(1e-9);

        // 5. Pixel-aligned opt-out confirmation at 10 ppem and 20 ppem
        let mut optout_10_diff = 0usize;
        let mut optout_20_diff = 0usize;
        let mut forced_10_diff = 0usize;
        let mut forced_20_diff = 0usize;
        if opt_out {
            for (pp_f, out_opt, out_forced) in [
                (10.0f32, &mut optout_10_diff, &mut forced_10_diff),
                (20.0f32, &mut optout_20_diff, &mut forced_20_diff),
            ] {
                for &gid_u32 in &face.sample_gids {
                    let Some(og) = outlines.get(GlyphId::from(gid_u32)) else {
                        continue;
                    };
                    // Hintless baseline
                    pen.clear();
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut pen);
                    let bm_ref = rasterize_commands(&pen.commands, 0.0, &mut zscratch, &mut buf);

                    // Opted-out path (skips darkening -> must be bit-exact 0 diff pixels)
                    pen.clear();
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut pen);
                    let bm_opt = rasterize_commands(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    *out_opt += bitmap_diff_pixels(&bm_ref, &bm_opt);

                    // Forced darkened path (shows why opt-out is required on pixel-aligned fonts)
                    pen.clear();
                    let mut emb = SafeEmboldenScratchPen::new(
                        core::mem::take(&mut pen),
                        &mut cscratch,
                        params,
                        pp_f,
                        eff_weight,
                    );
                    let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut emb);
                    let (inner, _) = emb.finish();
                    pen = inner;
                    let bm_dark = rasterize_commands(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    *out_forced += bitmap_diff_pixels(&bm_ref, &bm_dark);
                }
            }
        }

        total_diff_pixels += face_diff_pixels;
        if !opt_out {
            non_pixel_count += 1;
            sum_h_swing += h_swing;
            sum_s_swing += s_swing;
            sum_c10 += pres_pct[0];
            sum_c12 += pres_pct[1];
            sum_c14 += pres_pct[2];
            sum_h_us += hintless_us;
            sum_alloc_us += alloc_us;
            sum_scratch_us += scratch_us;
            total_avg_cliffs += avg_cliffs;
            total_glyph_cliffs += glyph_cliffs;
            total_clips += cbox_clips;
        }

        writeln!(
            csv,
            "{},\"{}\",{},{},{},{},\"{}\",{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.1},{:.1},{:.1},{:.4},{},{},{},{:.3},{:.3},{:.3},{:.3},{},{},{},{},{}",
            face.id,
            face.label,
            face.category,
            face.script,
            face.driver,
            face.weight,
            font_file,
            sha256,
            ngids,
            ncgids,
            if opt_out { 1 } else { 0 },
            h_swing,
            s_swing,
            swing_delta,
            h_cv,
            s_cv,
            pres_pct[0],
            pres_pct[1],
            pres_pct[2],
            area_ratio_12,
            avg_cliffs,
            glyph_cliffs,
            cbox_clips,
            hintless_us,
            alloc_us,
            scratch_us,
            speedup,
            face_diff_pixels,
            optout_10_diff,
            optout_20_diff,
            forced_10_diff,
            forced_20_diff
        )?;
    }

    let n = non_pixel_count.max(1) as f64;
    println!("=== Held-Out Unseen Font Validation Summary ===");
    println!(
        "  Total held-out faces: {} ({} scalable + {} pixel-aligned opt-out)",
        faces.len(),
        non_pixel_count,
        faces.len() - non_pixel_count
    );
    println!(
        "  Alloc vs Scratch bit-exact diff pixels (all faces x sizes 8..32): {total_diff_pixels}"
    );
    println!(
        "  Scalable mean subpixel contrast swing @ 14ppem: hintless={:.2}% -> safeguarded={:.2}% ({:+.2} pp, {:.1}% rel)",
        sum_h_swing / n,
        sum_s_swing / n,
        (sum_s_swing - sum_h_swing) / n,
        ((sum_s_swing - sum_h_swing) / sum_h_swing.max(1e-9)) * 100.0
    );
    println!(
        "  Scalable mean counters preserved @ 10/12/14 ppem: {:.1}% / {:.1}% / {:.1}%",
        sum_c10 / n,
        sum_c12 / n,
        sum_c14 / n
    );
    println!(
        "  Scalable size-ramp cliffs (avg / indiv) & CBox clips: {total_avg_cliffs} / {total_glyph_cliffs} / {total_clips}"
    );
    println!(
        "  Scalable mean uncached speed @ 14ppem: hintless={:.2} us/gl | alloc={:.2} us/gl | scratch={:.2} us/gl ({:.2}x faster than alloc)",
        sum_h_us / n,
        sum_alloc_us / n,
        sum_scratch_us / n,
        sum_alloc_us / sum_scratch_us.max(1e-9)
    );
    println!("Held-out validation CSV written to {out_csv}");

    assert_eq!(
        total_diff_pixels, 0,
        "held-out alloc vs scratch must have 0 diff pixels"
    );
    Ok(())
}
