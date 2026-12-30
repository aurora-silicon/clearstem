#![forbid(unsafe_code)]

use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::time::Instant;

use clearstem::DarkeningParams;
use clearstem::skrifa_ext::{EmboldenPen, weight_from_font};
use fontations_bench::metrics::{
    CorpusFace, GlyphBitmap, ZenoPen, bitmap_diff_pixels, bitmap_ink_and_energy,
    check_exact_bearing_cbox_clip, count_open_counters, parse_shaped_tsv, rasterize_commands,
    rasterize_commands_into,
};
use fontations_bench::safeguard::{ClearstemScratch, SafeEmboldenPen, SafeEmboldenScratchPen};
use fontations_bench::{edge_cases, heldout, isolate, render_grid};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, HintingInstance, HintingMode, OutlineGlyphCollection};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use swash::zeno::Scratch;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BenchMode {
    HintedStrong,
    HintedSmooth,
    Hintless,
    Clearstem,
    ClearstemSafe,
}

impl BenchMode {
    const CANONICAL: [BenchMode; 4] = [
        BenchMode::HintedStrong,
        BenchMode::HintedSmooth,
        BenchMode::Hintless,
        BenchMode::Clearstem,
    ];

    const ALL: [BenchMode; 5] = [
        BenchMode::HintedStrong,
        BenchMode::HintedSmooth,
        BenchMode::Hintless,
        BenchMode::Clearstem,
        BenchMode::ClearstemSafe,
    ];

    fn name(self) -> &'static str {
        match self {
            BenchMode::HintedStrong => "skrifa_hinted_strong",
            BenchMode::HintedSmooth => "skrifa_hinted_smooth",
            BenchMode::Hintless => "skrifa_hintless",
            BenchMode::Clearstem => "skrifa_clearstem",
            BenchMode::ClearstemSafe => "skrifa_clearstem_safe",
        }
    }
}

fn draw_glyph_mode(
    outlines: &OutlineGlyphCollection<'_>,
    gid: GlyphId,
    ppem: f32,
    loc: &Location,
    mode: BenchMode,
    hinter: Option<&HintingInstance>,
    eff_weight: f32,
    params: &DarkeningParams,
    pen: &mut ZenoPen,
    cscratch: &mut ClearstemScratch,
) -> Option<Option<f32>> {
    pen.clear();
    let og = outlines.get(gid)?;
    match mode {
        BenchMode::HintedStrong | BenchMode::HintedSmooth => {
            let h = hinter?;
            let adj = og.draw(h, pen).ok()?;
            Some(adj.advance_width)
        }
        BenchMode::Hintless => {
            let adj = og
                .draw(DrawSettings::unhinted(Size::new(ppem), loc), pen)
                .ok()?;
            Some(adj.advance_width)
        }
        BenchMode::Clearstem => {
            let mut emb = EmboldenPen::new(core::mem::take(pen), *params, ppem, eff_weight);
            let adj = og
                .draw(DrawSettings::unhinted(Size::new(ppem), loc), &mut emb)
                .ok()?;
            let (inner, _) = emb.finish();
            *pen = inner;
            Some(adj.advance_width)
        }
        BenchMode::ClearstemSafe => {
            let mut emb = SafeEmboldenScratchPen::new(
                core::mem::take(pen),
                cscratch,
                *params,
                ppem,
                eff_weight,
            );
            let adj = og
                .draw(DrawSettings::unhinted(Size::new(ppem), loc), &mut emb)
                .ok()?;
            let (inner, _) = emb.finish();
            *pen = inner;
            Some(adj.advance_width)
        }
    }
}

fn make_hinter(
    outlines: &OutlineGlyphCollection<'_>,
    ppem: f32,
    loc: &Location,
    mode: BenchMode,
) -> Option<HintingInstance> {
    match mode {
        BenchMode::HintedStrong => {
            HintingInstance::new(outlines, Size::new(ppem), loc, HintingMode::Strong).ok()
        }
        BenchMode::HintedSmooth => HintingInstance::new(
            outlines,
            Size::new(ppem),
            loc,
            HintingMode::Smooth {
                lcd_subpixel: None,
                preserve_linear_metrics: true,
            },
        )
        .ok(),
        _ => None,
    }
}

fn run_bench(
    faces: &[CorpusFace],
    out_summary: &str,
    out_ppem: &str,
    out_safeguard: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut sum_csv = File::create(out_summary)?;
    let mut ppem_csv = File::create(out_ppem)?;
    let mut safe_csv = File::create(out_safeguard)?;

    let header = "id,label,category,script,driver,has_bytecode,weight,n_shaped_glyphs,mode,mean_norm_ink,norm_ink_cv_pct,max_step_pct,worst_step_ppem,cliff_count_10pct,glyph_max_step_pct,glyph_worst_ppem,glyph_cliff_count_10pct,counters_preserved_10_pct,counters_preserved_12_pct,counters_preserved_14_pct,counter_area_ratio_12,adv_drift_max_pct,cbox_clip_count,subpixel_energy_cv_pct,subpixel_energy_swing_pct,us_per_glyph";
    writeln!(sum_csv, "{header}")?;
    writeln!(safe_csv, "{header}")?;
    writeln!(
        ppem_csv,
        "id,category,script,driver,has_bytecode,weight,ppem,norm_skrifa_strong,norm_skrifa_smooth,norm_skrifa_hintless,norm_skrifa_clearstem"
    )?;

    const PP_MIN: usize = 8;
    const PP_MAX: usize = 32;
    const NP: usize = PP_MAX - PP_MIN + 1;
    const C_SIZES: [usize; 3] = [10, 12, 14];
    const SHIFTS: [f32; 4] = [0.0, 0.25, 0.50, 0.75];

    let params = DarkeningParams::DEFAULT;
    let mut scratch = Scratch::new();
    let mut cscratch = ClearstemScratch::with_capacity(256, 512, 32);
    let mut buf = Vec::with_capacity(4096);
    let mut pen = ZenoPen::default();
    let mut faces_done = 0usize;

    for face in faces {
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
        let ngids = face.sample_gids.len();
        let ncgids = face.counter_gids.len();

        let mut norm_ink = [[0.0f64; NP]; 5];
        let mut glyph_norm = vec![vec![[0.0f64; NP]; ngids]; 5];
        let mut adv_drift_max = [0.0f64; 5];
        let mut clip_count = [0usize; 5];

        // 1. Sweep 8..=32 ppem across all 5 Skrifa modes
        for (mi, &mode) in BenchMode::ALL.iter().enumerate() {
            for pp in PP_MIN..=PP_MAX {
                let pp_f = pp as f32;
                let inv_area = 1.0 / ((pp as f64) * (pp as f64));
                let hinter = make_hinter(&outlines, pp_f, &loc, mode);
                let gmetrics = font.glyph_metrics(Size::new(pp_f), &loc);

                let mut sum_ink = 0.0f64;
                for (gi, &gid_u32) in face.sample_gids.iter().enumerate() {
                    let gid = GlyphId::from(gid_u32);
                    let adj_adv = draw_glyph_mode(
                        &outlines,
                        gid,
                        pp_f,
                        &loc,
                        mode,
                        hinter.as_ref(),
                        eff_weight,
                        &params,
                        &mut pen,
                        &mut cscratch,
                    );
                    if adj_adv.is_none() {
                        glyph_norm[mi][gi][pp - PP_MIN] = 0.0;
                        continue;
                    }
                    let bm: GlyphBitmap =
                        rasterize_commands(&pen.commands, 0.0, &mut scratch, &mut buf);
                    let (gink, _) = bitmap_ink_and_energy(&bm);
                    sum_ink += gink;
                    glyph_norm[mi][gi][pp - PP_MIN] = gink * inv_area;
                    clip_count[mi] += check_exact_bearing_cbox_clip(&bm, pen.cbox());

                    if (10..=24).contains(&pp) {
                        if let Some(lin_px) = gmetrics.advance_width(gid) {
                            if lin_px > 1e-6 {
                                let adv_px = adj_adv.flatten().unwrap_or(lin_px);
                                let drift =
                                    ((adv_px as f64 - lin_px as f64).abs() / lin_px as f64) * 100.0;
                                if drift > adv_drift_max[mi] {
                                    adv_drift_max[mi] = drift;
                                }
                            }
                        }
                    }
                }
                norm_ink[mi][pp - PP_MIN] = (sum_ink / ngids as f64) * inv_area;
            }
        }

        for pp in PP_MIN..=PP_MAX {
            let k = pp - PP_MIN;
            writeln!(
                ppem_csv,
                "{},{},{},{},{},{},{},{:.6},{:.6},{:.6},{:.6}",
                face.id,
                face.category,
                face.script,
                face.driver,
                face.has_bytecode,
                face.weight,
                pp,
                norm_ink[0][k],
                norm_ink[1][k],
                norm_ink[2][k],
                norm_ink[3][k]
            )?;
        }

        // 2. Exact multi-hole counter baseline @ 10, 12, 14 ppem (reference = skrifa_hintless)
        let mut base_holes = vec![vec![0usize; ncgids]; 3];
        let mut base_total_holes = [0usize; 3];
        let mut base_total_area = [0usize; 3];
        for (si, &csz) in C_SIZES.iter().enumerate() {
            for (gi, &gid_u32) in face.counter_gids.iter().enumerate() {
                let gid = GlyphId::from(gid_u32);
                if draw_glyph_mode(
                    &outlines,
                    gid,
                    csz as f32,
                    &loc,
                    BenchMode::Hintless,
                    None,
                    eff_weight,
                    &params,
                    &mut pen,
                    &mut cscratch,
                )
                .is_some()
                {
                    let bm = rasterize_commands(&pen.commands, 0.0, &mut scratch, &mut buf);
                    let (h, a) = count_open_counters(&bm);
                    base_holes[si][gi] = h;
                    base_total_holes[si] += h;
                    base_total_area[si] += a;
                }
            }
        }

        // 3. Per-mode metrics
        for (mi, &mode) in BenchMode::ALL.iter().enumerate() {
            let mean: f64 = norm_ink[mi].iter().sum::<f64>() / NP as f64;
            let var: f64 = norm_ink[mi]
                .iter()
                .map(|&v| {
                    let d = v - mean;
                    d * d
                })
                .sum::<f64>()
                / NP as f64;
            let cv_pct = if mean > 1e-9 {
                var.sqrt() / mean * 100.0
            } else {
                0.0
            };

            let mut max_step = 0.0f64;
            let mut worst_pp = PP_MIN;
            let mut cliffs10 = 0usize;
            for k in 0..(NP - 1) {
                let v0 = norm_ink[mi][k];
                if v0 <= 1e-9 {
                    continue;
                }
                let step = (norm_ink[mi][k + 1] - v0).abs() / v0 * 100.0;
                if step > max_step {
                    max_step = step;
                    worst_pp = PP_MIN + k;
                }
                if step >= 10.0 {
                    cliffs10 += 1;
                }
            }

            let mut g_max_step = 0.0f64;
            let mut g_worst_pp = PP_MIN;
            let mut g_cliffs10 = 0usize;
            for gi in 0..ngids {
                for k in 0..(NP - 1) {
                    let v0 = glyph_norm[mi][gi][k];
                    let v1 = glyph_norm[mi][gi][k + 1];
                    if v0 <= 1e-9 {
                        continue;
                    }
                    let step = (v1 - v0).abs() / v0 * 100.0;
                    if step > g_max_step {
                        g_max_step = step;
                        g_worst_pp = PP_MIN + k;
                    }
                    if step >= 10.0 {
                        g_cliffs10 += 1;
                    }
                }
            }

            // Counter preservation @ 10, 12, 14 ppem
            let mut pres_pct = [100.0f64; 3];
            let mut area_ratio_12 = 1.0f64;
            for (si, &csz) in C_SIZES.iter().enumerate() {
                let hinter = make_hinter(&outlines, csz as f32, &loc, mode);
                let mut kept_holes = 0usize;
                let mut mode_area = 0usize;
                for (gi, &gid_u32) in face.counter_gids.iter().enumerate() {
                    let bh = base_holes[si][gi];
                    if bh == 0 {
                        continue;
                    }
                    let gid = GlyphId::from(gid_u32);
                    if draw_glyph_mode(
                        &outlines,
                        gid,
                        csz as f32,
                        &loc,
                        mode,
                        hinter.as_ref(),
                        eff_weight,
                        &params,
                        &mut pen,
                        &mut cscratch,
                    )
                    .is_some()
                    {
                        let bm = rasterize_commands(&pen.commands, 0.0, &mut scratch, &mut buf);
                        let (h, a) = count_open_counters(&bm);
                        kept_holes += h.min(bh);
                        mode_area += a;
                    }
                }
                pres_pct[si] = if base_total_holes[si] > 0 {
                    100.0 * kept_holes as f64 / base_total_holes[si] as f64
                } else {
                    100.0
                };
                if si == 1 && base_total_area[1] > 0 {
                    area_ratio_12 = mode_area as f64 / base_total_area[1] as f64;
                }
            }

            // Fractional subpixel contrast-energy variation @ 14 ppem
            let hinter14 = make_hinter(&outlines, 14.0, &loc, mode);
            let mut sum_ecv = 0.0f64;
            let mut sum_eswing = 0.0f64;
            for &gid_u32 in &face.sample_gids {
                let gid = GlyphId::from(gid_u32);
                let ok = draw_glyph_mode(
                    &outlines,
                    gid,
                    14.0,
                    &loc,
                    mode,
                    hinter14.as_ref(),
                    eff_weight,
                    &params,
                    &mut pen,
                    &mut cscratch,
                )
                .is_some();
                let mut energies = [0.0f64; 4];
                if ok {
                    for (si, &dx) in SHIFTS.iter().enumerate() {
                        let bm = rasterize_commands(&pen.commands, dx, &mut scratch, &mut buf);
                        energies[si] = bitmap_ink_and_energy(&bm).1;
                    }
                }
                let emean = 0.25 * energies.iter().sum::<f64>();
                let evar = 0.25
                    * energies
                        .iter()
                        .map(|&e| {
                            let d = e - emean;
                            d * d
                        })
                        .sum::<f64>();
                let emin = energies.iter().copied().fold(f64::INFINITY, f64::min);
                let emax = energies.iter().copied().fold(0.0f64, f64::max);
                if emean > 1e-6 {
                    sum_ecv += evar.sqrt() / emean * 100.0;
                }
                if emax > 1e-6 {
                    sum_eswing += (emax - emin) / emax * 100.0;
                }
            }
            let subpx_e_cv = sum_ecv / ngids as f64;
            let subpx_e_swing = sum_eswing / ngids as f64;

            // Uncached rasterization performance @ 14 ppem (120 iters, matching corpus_bench.c)
            const ITERS: usize = 120;
            let t0 = Instant::now();
            let mut sink_acc = 0u64;
            for _ in 0..ITERS {
                for &gid_u32 in &face.sample_gids {
                    let gid = GlyphId::from(gid_u32);
                    if draw_glyph_mode(
                        &outlines,
                        gid,
                        14.0,
                        &loc,
                        mode,
                        hinter14.as_ref(),
                        eff_weight,
                        &params,
                        &mut pen,
                        &mut cscratch,
                    )
                    .is_some()
                    {
                        let (w, h) = rasterize_commands_into(&pen.commands, 0.0, &mut scratch, &mut buf);
                        sink_acc = sink_acc.wrapping_add((w as u64) ^ (h as u64));
                    }
                }
            }
            let elapsed_us = t0.elapsed().as_secs_f64() * 1e6;
            std::hint::black_box(sink_acc);
            let us_per_glyph = elapsed_us / (ITERS * ngids) as f64;

            let row = format!(
                "{},\"{}\",{},{},{},{},{},{},{},{:.6},{:.3},{:.3},{},{},{:.3},{},{},{:.1},{:.1},{:.1},{:.4},{:.3},{},{:.3},{:.3},{:.3}",
                face.id,
                face.label,
                face.category,
                face.script,
                face.driver,
                face.has_bytecode,
                face.weight,
                ngids,
                mode.name(),
                mean,
                cv_pct,
                max_step,
                worst_pp,
                cliffs10,
                g_max_step,
                g_worst_pp,
                g_cliffs10,
                pres_pct[0],
                pres_pct[1],
                pres_pct[2],
                area_ratio_12,
                adv_drift_max[mi],
                clip_count[mi],
                subpx_e_cv,
                subpx_e_swing,
                us_per_glyph
            );

            if BenchMode::CANONICAL.contains(&mode) {
                writeln!(sum_csv, "{row}")?;
            }
            if matches!(mode, BenchMode::Clearstem | BenchMode::ClearstemSafe) {
                writeln!(safe_csv, "{row}")?;
            }
        }

        faces_done += 1;
    }

    println!(
        "Skrifa 6-metric sweep complete: {faces_done} faces x 4 canonical modes (+ safeguard) written to {out_summary}"
    );
    Ok(())
}

/// Dedicated 69-face uncached latency + bit-exact equivalence benchmark comparing:
///   1. `skrifa_hinted_smooth`
///   2. `skrifa_hintless`
///   3. `skrifa_clearstem_safeguarded_alloc`   (per-glyph allocation baseline)
///   4. `skrifa_clearstem_safeguarded_scratch` (reusable `ClearstemScratch`)
fn run_bench_scratch(
    faces: &[CorpusFace],
    out_csv: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut csv = File::create(out_csv)?;
    writeln!(
        csv,
        "id,label,category,script,driver,weight,n_glyphs,skrifa_hinted_smooth_us,skrifa_hintless_us,skrifa_clearstem_safeguarded_alloc_us,skrifa_clearstem_safeguarded_scratch_us,scratch_vs_alloc_speedup_x,darkening_overhead_reduction_pct,alloc_vs_scratch_diff_pixels,bit_exact_glyph_checks"
    )?;

    const ITERS: usize = 200;
    const CHECK_SIZES: [f32; 5] = [8.0, 10.0, 12.0, 14.0, 24.0];
    const PHASES: [f32; 4] = [0.0, 0.25, 0.50, 0.75];

    let params = DarkeningParams::DEFAULT;
    let mut zscratch = Scratch::new();
    let mut cscratch = ClearstemScratch::with_capacity(512, 1024, 64);
    let mut buf = Vec::with_capacity(4096);
    let mut pen = ZenoPen::default();
    let mut pen_alloc = ZenoPen::default();

    let mut sum_smooth = 0.0f64;
    let mut sum_hintless = 0.0f64;
    let mut sum_alloc = 0.0f64;
    let mut sum_scratch = 0.0f64;
    let mut tt_smooth = 0.0f64;
    let mut tt_hintless = 0.0f64;
    let mut tt_alloc = 0.0f64;
    let mut tt_scratch = 0.0f64;
    let mut tt_n = 0usize;
    let mut cff_smooth = 0.0f64;
    let mut cff_hintless = 0.0f64;
    let mut cff_alloc = 0.0f64;
    let mut cff_scratch = 0.0f64;
    let mut cff_n = 0usize;

    let mut total_diff_pixels = 0usize;
    let mut total_checks = 0usize;
    let mut scratch_reallocs_during_timing = 0usize;

    for face in faces {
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
        let ngids = face.sample_gids.len();
        let hinter14 = make_hinter(&outlines, 14.0, &loc, BenchMode::HintedSmooth);

        // 1. Exhaustive bit-exact equivalence verification: alloc vs scratch
        //    across sample + counter glyphs x 5 sizes x 4 subpixel phases
        let mut face_diffs = 0usize;
        let mut face_checks = 0usize;
        let mut all_gids = face.sample_gids.clone();
        for &cg in &face.counter_gids {
            if !all_gids.contains(&cg) {
                all_gids.push(cg);
            }
        }
        for &pp_f in &CHECK_SIZES {
            for &gid_u32 in &all_gids {
                let Some(og) = outlines.get(GlyphId::from(gid_u32)) else {
                    continue;
                };
                pen_alloc.clear();
                let mut emb_a = SafeEmboldenPen::new(
                    core::mem::take(&mut pen_alloc),
                    params,
                    pp_f,
                    eff_weight,
                );
                let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut emb_a);
                let (inner_a, d_a) = emb_a.finish();
                pen_alloc = inner_a;

                pen.clear();
                let mut emb_s = SafeEmboldenScratchPen::new(
                    core::mem::take(&mut pen),
                    &mut cscratch,
                    params,
                    pp_f,
                    eff_weight,
                );
                let _ = og.draw(DrawSettings::unhinted(Size::new(pp_f), &loc), &mut emb_s);
                let (inner_s, d_s) = emb_s.finish();
                pen = inner_s;

                assert_eq!(d_a, d_s, "darkening mismatch on {}", face.id);
                assert_eq!(
                    pen_alloc.commands, pen.commands,
                    "outline commands mismatch on {}",
                    face.id
                );

                for &dx in &PHASES {
                    let bm_a = rasterize_commands(&pen_alloc.commands, dx, &mut zscratch, &mut buf);
                    let bm_s = rasterize_commands(&pen.commands, dx, &mut zscratch, &mut buf);
                    face_diffs += bitmap_diff_pixels(&bm_a, &bm_s);
                    face_checks += 1;
                }
            }
        }
        total_diff_pixels += face_diffs;
        total_checks += face_checks;

        // 2. Uncached timing @ 14 ppem (200 iters) across the 4 modes
        let mut sink = 0u64;

        // 2a. skrifa_hinted_smooth
        let t0 = Instant::now();
        for _ in 0..ITERS {
            for &gid_u32 in &face.sample_gids {
                if let (Some(og), Some(h)) = (outlines.get(GlyphId::from(gid_u32)), hinter14.as_ref()) {
                    pen.clear();
                    if og.draw(h, &mut pen).is_ok() {
                        let (w, h_px) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                        sink = sink.wrapping_add((w as u64) ^ (h_px as u64));
                    }
                }
            }
        }
        let us_smooth = t0.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;

        // 2b. skrifa_hintless
        let t1 = Instant::now();
        for _ in 0..ITERS {
            for &gid_u32 in &face.sample_gids {
                if let Some(og) = outlines.get(GlyphId::from(gid_u32)) {
                    pen.clear();
                    if og.draw(DrawSettings::unhinted(Size::new(14.0), &loc), &mut pen).is_ok() {
                        let (w, h_px) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                        sink = sink.wrapping_add((w as u64) ^ (h_px as u64));
                    }
                }
            }
        }
        let us_hintless = t1.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;

        // 2c. skrifa_clearstem_safeguarded_alloc
        let t2 = Instant::now();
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
                    let (w, h_px) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    sink = sink.wrapping_add((w as u64) ^ (h_px as u64));
                }
            }
        }
        let us_alloc = t2.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;

        // 2d. skrifa_clearstem_safeguarded_scratch (warmed up from step 1)
        let caps_before = cscratch.capacities();
        let ptrs_before = cscratch.buffer_ptrs();
        let t3 = Instant::now();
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
                    let (w, h_px) = rasterize_commands_into(&pen.commands, 0.0, &mut zscratch, &mut buf);
                    sink = sink.wrapping_add((w as u64) ^ (h_px as u64));
                }
            }
        }
        let us_scratch = t3.elapsed().as_secs_f64() * 1e6 / (ITERS * ngids) as f64;
        if cscratch.capacities() != caps_before || cscratch.buffer_ptrs() != ptrs_before {
            scratch_reallocs_during_timing += 1;
        }
        std::hint::black_box(sink);

        let speedup = us_alloc / us_scratch.max(1e-9);
        let alloc_overhead = (us_alloc - us_hintless).max(1e-9);
        let scratch_overhead = (us_scratch - us_hintless).max(0.0);
        let overhead_red_pct = (1.0 - scratch_overhead / alloc_overhead) * 100.0;

        sum_smooth += us_smooth;
        sum_hintless += us_hintless;
        sum_alloc += us_alloc;
        sum_scratch += us_scratch;
        if face.driver == "TrueType" {
            tt_smooth += us_smooth;
            tt_hintless += us_hintless;
            tt_alloc += us_alloc;
            tt_scratch += us_scratch;
            tt_n += 1;
        } else {
            cff_smooth += us_smooth;
            cff_hintless += us_hintless;
            cff_alloc += us_alloc;
            cff_scratch += us_scratch;
            cff_n += 1;
        }

        writeln!(
            csv,
            "{},\"{}\",{},{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.1},{},{}",
            face.id,
            face.label,
            face.category,
            face.script,
            face.driver,
            face.weight,
            ngids,
            us_smooth,
            us_hintless,
            us_alloc,
            us_scratch,
            speedup,
            overhead_red_pct,
            face_diffs,
            face_checks
        )?;
    }

    let n = faces.len().max(1) as f64;
    let m_smooth = sum_smooth / n;
    let m_hintless = sum_hintless / n;
    let m_alloc = sum_alloc / n;
    let m_scratch = sum_scratch / n;
    let overhead_alloc = m_alloc - m_hintless;
    let overhead_scratch = m_scratch - m_hintless;
    let overhead_reduction = (1.0 - overhead_scratch / overhead_alloc.max(1e-9)) * 100.0;

    println!("=== 69-Face Reusable-Scratch Benchmark (14 ppem, {ITERS} iters) ===");
    println!("  skrifa_hinted_smooth               : {m_smooth:.3} us/gl");
    println!("  skrifa_hintless                    : {m_hintless:.3} us/gl");
    println!("  skrifa_clearstem_safeguarded_alloc : {m_alloc:.3} us/gl (+{overhead_alloc:.3} us darkening overhead)");
    println!("  skrifa_clearstem_safeguarded_scratch: {m_scratch:.3} us/gl (+{overhead_scratch:.3} us darkening overhead)");
    println!(
        "  Total speedup (alloc -> scratch)   : {:.2}x ({:.1}% darkening overhead eliminated; {:.2}x faster than hinted_smooth)",
        m_alloc / m_scratch.max(1e-9),
        overhead_reduction,
        m_smooth / m_scratch.max(1e-9)
    );
    if tt_n > 0 {
        let tn = tt_n as f64;
        println!(
            "  TrueType (n={tt_n:2}): smooth={:.3} | hintless={:.3} | alloc={:.3} | scratch={:.3} us/gl ({:.2}x vs alloc, {:.2}x vs smooth)",
            tt_smooth / tn,
            tt_hintless / tn,
            tt_alloc / tn,
            tt_scratch / tn,
            tt_alloc / tt_scratch.max(1e-9),
            tt_smooth / tt_scratch.max(1e-9)
        );
    }
    if cff_n > 0 {
        let cn = cff_n as f64;
        println!(
            "  CFF/CFF2 (n={cff_n:2}): smooth={:.3} | hintless={:.3} | alloc={:.3} | scratch={:.3} us/gl ({:.2}x vs alloc, {:.2}x vs smooth)",
            cff_smooth / cn,
            cff_hintless / cn,
            cff_alloc / cn,
            cff_scratch / cn,
            cff_alloc / cff_scratch.max(1e-9),
            cff_smooth / cff_scratch.max(1e-9)
        );
    }
    println!("  Bit-exact alloc vs scratch checks  : {total_checks} glyph-size-phase renders -> {total_diff_pixels} diff pixels");
    println!("  Scratch reallocations in timing    : {scratch_reallocs_during_timing}");
    println!("Results written to {out_csv}");

    assert_eq!(total_diff_pixels, 0, "alloc vs scratch MUST be bit-exact!");
    assert_eq!(
        scratch_reallocs_during_timing, 0,
        "scratch MUST perform zero reallocations during steady-state timing loop"
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "Usage:\n  {} bench <shaped_glyphs.tsv> <skrifa_summary.csv> <skrifa_ppem.csv> <safeguard.csv>\n  {} bench-scratch <shaped_glyphs.tsv> <skrifa_scratch_bench.csv>\n  {} heldout <heldout_shaped_glyphs.tsv> <heldout_validation.csv>\n  {} isolate <shaped_glyphs.tsv> <ft_iso_helper> <ft_ld_path> <isolation.csv>\n  {} edge-cases <shaped_glyphs.tsv> <edge_cases.csv>\n  {} render-grid <shaped_glyphs.tsv> <ft_iso_helper> <ft_ld_path> <same_font_pixel_grid.png>",
            args[0], args[0], args[0], args[0], args[0], args[0]
        );
        std::process::exit(1);
    }

    let faces = parse_shaped_tsv(&args[2])?;
    match args[1].as_str() {
        "bench" => run_bench(&faces, &args[3], &args[4], &args[5])?,
        "bench-scratch" => run_bench_scratch(&faces, &args[3])?,
        "heldout" => heldout::run_heldout_validation(&faces, &args[3])?,
        "isolate" => isolate::run_isolation(&faces, &args[3], &args[4], &args[5])?,
        "edge-cases" => edge_cases::run_edge_cases(&faces, &args[3])?,
        "render-grid" => render_grid::run_render_grid(&faces, &args[3], &args[4], &args[5])?,
        other => {
            eprintln!("Unknown subcommand: {other}");
            std::process::exit(2);
        }
    }
    Ok(())
}
