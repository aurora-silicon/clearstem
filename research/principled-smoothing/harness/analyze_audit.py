#!/usr/bin/env python3
"""
Analyze all 12 audited benchmarks for PR #14 and render updated charts.
Computes glyph-level distributions (p50, p90, p99, worst cases), G4-vs-G3
paired glyph discrepancies, chromatic deltaE, pixel-font exact byte-match rates,
H2 smoothness, sensitivity, and factorial attribution.
"""

import csv
import math
import os
import subprocess
from collections import defaultdict

RES = "results"
CH = "charts"
os.makedirs(CH, exist_ok=True)


def load_csv(name):
    with open(os.path.join(RES, name), newline="") as f:
        return list(csv.DictReader(f))


def mean(xs):
    return sum(xs) / len(xs) if xs else 0.0


def pct(xs, p):
    if not xs:
        return 0.0
    s = sorted(xs)
    idx = min(len(s) - 1, max(0, int(round(p / 100.0 * (len(s) - 1)))))
    return s[idx]


def summarize_factorial(rows, title):
    print(f"\n================ {title} ================")
    by_arch = defaultdict(list)
    for r in rows:
        by_arch[r["arch"]].append(r)

    hdr = (
        f"{'Arch':<22} {'LinAdv':>6} {'HntAdv':>6} {'Clip%':>5} {'PhCV%':>5} "
        f"{'Ink/GT':>6} {'WoB/BoW':>7} {'ShH':>5} {'ShV':>5} "
        f"{'HLoss%':>6} {'CArea':>5} {'Aper':>5} {'dx':>5} "
        f"{'s1µs':>5} {'s2µs':>6} {'rsµs':>5} {'cpµs':>5} {'Allc':>4} {'Cch':>3}"
    )
    print(hdr)
    print("-" * len(hdr))
    out = {}
    for arch, rs in by_arch.items():
        d = {
            "lin_adv": max(float(r["ft_linear_adv_err_px"]) for r in rs),
            "hnt_adv": max(float(r["ft_hinted_adv_err_px"]) for r in rs),
            "clip": mean([float(r["clip_rate_pct"]) for r in rs]),
            "cv": mean([float(r["phase_cv_pct"]) for r in rs]),
            "ink_gt": mean([float(r["bow_ink_vs_gt"]) for r in rs]),
            "wob_bow": mean([float(r["wob_bow_ratio"]) for r in rs]),
            "sh_h": mean([float(r["edge_sh_h"]) for r in rs]),
            "sh_v": mean([float(r["edge_sh_v"]) for r in rs]),
            "hloss": mean([float(r["hole_loss_pct"]) for r in rs]),
            "carea": mean([float(r["counter_area_ratio"]) for r in rs]),
            "aper": mean([float(r["aperture_area_ratio"]) for r in rs]),
            "dx": mean([float(r["mean_dx_px"]) for r in rs]),
            "s1": mean([float(r["s1_us"]) for r in rs]),
            "s2": mean([float(r["s2_us"]) for r in rs]),
            "rs": mean([float(r["s3_rast_us"]) for r in rs]),
            "cp": mean([float(r["s3_comp_us"]) for r in rs]),
            "alloc": sum(int(r["s2_heap_allocs"]) for r in rs),
            "cache": int(rs[0]["cache_mult"]),
        }
        out[arch] = d
        print(
            f"{arch:<22} {d['lin_adv']:6.3f} {d['hnt_adv']:6.3f} {d['clip']:5.2f} {d['cv']:5.2f} "
            f"{d['ink_gt']:6.3f} {d['wob_bow']:7.3f} {d['sh_h']:5.3f} {d['sh_v']:5.3f} "
            f"{d['hloss']:6.2f} {d['carea']:5.3f} {d['aper']:5.3f} {d['dx']:5.3f} "
            f"{d['s1']:5.1f} {d['s2']:6.2f} {d['rs']:5.1f} {d['cp']:5.1f} {d['alloc']:4d} {d['cache']:2d}x"
        )
    return out


def summarize_bands(rows, title):
    print(f"\n--- {title}: Small (10-16) vs Retina (20-28) vs Display (32) ---")
    bands = [("10-16", (10, 12, 14, 16)), ("20-28", (20, 24, 28)), ("32", (32,))]
    archs = list(dict.fromkeys(r["arch"] for r in rows))
    for bname, bs in bands:
        print(f"  Band {bname} ppem:")
        for a in archs:
            rs = [r for r in rows if r["arch"] == a and int(float(r["ppem"])) in bs]
            if not rs:
                continue
            print(
                f"    {a:<22} dx={mean([float(r['mean_dx_px']) for r in rs]):.3f}  "
                f"PhCV={mean([float(r['phase_cv_pct']) for r in rs]):5.2f}%  "
                f"Ink/GT={mean([float(r['bow_ink_vs_gt']) for r in rs]):.3f}  "
                f"WoB/BoW={mean([float(r['wob_bow_ratio']) for r in rs]):.3f}  "
                f"ShH={mean([float(r['edge_sh_h']) for r in rs]):.3f}  "
                f"HLoss={mean([float(r['hole_loss_pct']) for r in rs]):5.2f}%  "
                f"CArea={mean([float(r['counter_area_ratio']) for r in rs]):.3f}"
            )


def summarize_weight_progression(dev_rows):
    print("\n--- Dev Inter Variable Weight Progression Distortion (14 ppem) ---")
    by_aw = defaultdict(dict)
    gt_w = {}
    for r in dev_rows:
        if r["face_id"].startswith("inter_var_") and float(r["ppem"]) == 14.0:
            w = int(r["wght_override"])
            by_aw[r["arch"]][w] = float(r["bow_ink_L"])
            gt_w[w] = float(r["gt_area_px"])
    if 200 in gt_w and 400 in gt_w and 700 in gt_w:
        gt2 = gt_w[200] / gt_w[400]
        gt7 = gt_w[700] / gt_w[400]
        print(f"  GT vector ratio: w200/w400={gt2:.3f}, w700/w400={gt7:.3f}")
        for a, wm in by_aw.items():
            if 200 in wm and 400 in wm and 700 in wm:
                r2, r7 = wm[200] / wm[400], wm[700] / wm[400]
                print(
                    f"  {a:<22} w200/w400={r2:.3f} ({100*(r2-gt2)/gt2:+5.1f}%)  "
                    f"w700/w400={r7:.3f} ({100*(r7-gt7)/gt7:+5.1f}%)"
                )


def summarize_chromatic(rows):
    print("\n================ CHROMATIC & LAYERED COMPOSITING AUDIT (Item 4) ================")
    hdr = f"{'Scenario':<22} {'Mode':<24} {'MeanΔE':>7} {'MaxΔE':>7} {'MidLum%':>8} {'2PassΔE':>8}"
    print(hdr)
    print("-" * len(hdr))
    for r in rows:
        print(
            f"{r['scenario']:<22} {r['comp_mode']:<24} {float(r['mean_deltaE_vs_linear']):7.2f} "
            f"{float(r['max_deltaE_vs_linear']):7.2f} {float(r['mid_alpha_lum_err_pct']):+7.1f}% "
            f"{float(r['layered_2pass_deltaE']):8.2f}"
        )


def summarize_pixel_exact(rows):
    print("\n================ EXACT BYTE-LEVEL PIXEL-FONT AUDIT (Item 7) ================")
    by_pa = defaultdict(list)
    for r in rows:
        by_pa[(r["ppem"], r["arch"])].append(r)
    for ppem in ("10", "20", "30", "14"):
        print(f"  Unbroken-Regular @ {ppem} ppem (4 origins x 2 polarities = 8 cases):")
        for arch in ("B1_stock_srgb", "B2_stock_slight_srgb", "B3_cont_y_only_srgb",
                     "B4_stock_linear", "A4_shipping_coretext", "A5a_pr13_encoded",
                     "A6_pgoc_c2", "A7_pgoc_cont_y_c2"):
            rs = by_pa[(ppem, arch)]
            if not rs:
                continue
            exact_cnt = sum(int(r["exact_byte_match"]) for r in rs)
            o0_bow = [r for r in rs if r["origin_subpx"] == "0.00" and r["polarity"] == "BoW"]
            o0_wob = [r for r in rs if r["origin_subpx"] == "0.00" and r["polarity"] == "WoB"]
            d_bow = int(o0_bow[0]["exact_diff_px"]) if o0_bow else -1
            d_wob = int(o0_wob[0]["exact_diff_px"]) if o0_wob else -1
            max_u8 = max(int(r["max_u8_diff"]) for r in rs)
            print(
                f"    {arch:<22} exact_cases={exact_cnt}/8  "
                f"origin0(BoW diff={d_bow:4d}px, WoB diff={d_wob:4d}px)  max_u8_diff={max_u8:3d}"
            )


def summarize_pixel_fp(rows):
    print("\n================ PIXEL-GRID DETECTOR FALSE-POSITIVE AUDIT (Item 8) ================")
    print(f"  Total (face, size) pairs with >=1 false positive glyph (f_grid>=0.82): {len(rows)}")
    for r in rows[:20]:
        print(
            f"    [{r['corpus']}] {r['face_id']} ({r['category']}) @ {r['ppem']}ppem: "
            f"fp90={r['n_fp_glyphs_ge90']}/{r['n_glyphs']}, fp82={r['n_fp_glyphs_ge82']}/{r['n_glyphs']}, "
            f"face_mean={r['face_mean_fgrid']}  glyphs={r['fp_glyph_list']}"
        )


def summarize_h2(rows):
    print("\n================ H2 CONTINUOUS-Y SAFETY & SMOOTHNESS AUDIT (Item 9) ================")
    tot_fails = sum(int(r["correspondence_fail_count"]) for r in rows)
    max_lin = max(float(r["max_linear_adv_diff_px"]) for r in rows)
    max_hnt = max(float(r["max_hinted_adv_diff_px"]) for r in rows)
    h2_j = [float(r["h2_max_step_y_jump_px"]) for r in rows]
    h1_j = [float(r["h1_max_step_y_jump_px"]) for r in rows]
    h0_j = [float(r["h0_max_step_y_jump_px"]) for r in rows]
    print(f"  Faces audited: {len(rows)} (57 fractional ppem steps 10.00..24.00 @ 0.25 ppem)")
    print(f"  Total contour/point/tag correspondence mismatches: {tot_fails}")
    print(f"  Max |FT_TARGET_LIGHT linearHoriAdvance - design_adv|: {max_lin:.6f} px")
    print(f"  Max |FT_TARGET_LIGHT rounded horiAdvance - design_adv|: {max_hnt:.6f} px")
    print(f"  Max 0.25-ppem Y vertex jump (mean / p90 / worst):")
    print(f"    H0 (Unhinted)    : {mean(h0_j):.3f} / {pct(h0_j, 90):.3f} / {max(h0_j):.3f} px")
    print(f"    H1 (Hintslight)  : {mean(h1_j):.3f} / {pct(h1_j, 90):.3f} / {max(h1_j):.3f} px")
    print(f"    H2 (Continuous-Y): {mean(h2_j):.3f} / {pct(h2_j, 90):.3f} / {max(h2_j):.3f} px")
    worst = sorted(rows, key=lambda r: float(r["h2_max_step_y_jump_px"]), reverse=True)[:5]
    print("  Top-5 worst H2 fractional-ppem Y jumps:")
    for r in worst:
        print(f"    {r['face_id']:<32} H2={float(r['h2_max_step_y_jump_px']):.3f}px  H1={float(r['h1_max_step_y_jump_px']):.3f}px  H0={float(r['h0_max_step_y_jump_px']):.3f}px  corr_fail={r['correspondence_fail_count']}")


def summarize_glyph_distributions(rows, label):
    print(f"\n================ GLYPH-LEVEL DISTRIBUTIONS & WORST CASES: {label} (Item 12) ================")
    by_arch = defaultdict(list)
    by_key = defaultdict(dict)
    for r in rows:
        by_arch[r["arch"]].append(r)
        key = (r["face_id"], r["ppem"], r["gid"])
        by_key[key][r["arch"]] = r

    for arch in ("B1_stock_srgb", "B2_stock_slight_srgb", "A4_shipping_coretext",
                 "A5a_pr13_encoded", "A6_pgoc_c2", "A7_pgoc_cont_y_c2",
                 "A9_simple_hyd_c2", "A8_g3_ref_opt_c2"):
        rs = by_arch[arch]
        if not rs:
            continue
        inks = [float(r["bow_ink_vs_gt"]) for r in rs]
        wobs = [float(r["wob_bow_ratio"]) for r in rs]
        cvs  = [float(r["phase_cv_pct"]) for r in rs]
        cars = [float(r["counter_area_ratio"]) for r in rs if int(r["ref_holes"]) > 0]
        lost = [r for r in rs if int(r["ref_holes"]) > int(r["cand_holes"])]
        worst_car = min(rs, key=lambda r: float(r["counter_area_ratio"]) if int(r["ref_holes"]) > 0 else 9.0)
        print(
            f"  {arch:<22} Ink/GT[p10/p50/p90]={pct(inks,10):.2f}/{pct(inks,50):.2f}/{pct(inks,90):.2f}  "
            f"WoB/BoW[p50/p90/p99]={pct(wobs,50):.2f}/{pct(wobs,90):.2f}/{pct(wobs,99):.2f}  "
            f"PhCV[p90/p99]={pct(cvs,90):4.1f}/{pct(cvs,99):4.1f}%  "
            f"CArea[p10/p50]={pct(cars,10):.2f}/{pct(cars,50):.2f}  "
            f"HoleLostGlyphs={len(lost)}"
        )
        if int(worst_car["ref_holes"]) > 0:
            print(
                f"      worst counter glyph: {worst_car['face_id']} gid={worst_car['gid']}@{worst_car['ppem']}ppem "
                f"(holes {worst_car['ref_holes']}->{worst_car['cand_holes']}, area_ratio={worst_car['counter_area_ratio']})"
            )

    # Paired glyph-by-glyph discrepancy: A6_pgoc_c2 vs A8_g3_ref_opt_c2 (Item 12!)
    diffs_ink, diffs_dx, diffs_car = [], [], []
    worst_pair = None
    worst_diff = -1.0
    for key, amap in by_key.items():
        if "A6_pgoc_c2" in amap and "A8_g3_ref_opt_c2" in amap:
            g4, g3 = amap["A6_pgoc_c2"], amap["A8_g3_ref_opt_c2"]
            di = abs(float(g4["bow_ink_vs_gt"]) - float(g3["bow_ink_vs_gt"]))
            dd = abs(float(g4["dx_px"]) - float(g3["dx_px"]))
            diffs_ink.append(di)
            diffs_dx.append(dd)
            if int(g3["ref_holes"]) > 0:
                diffs_car.append(abs(float(g4["counter_area_ratio"]) - float(g3["counter_area_ratio"])))
            if di > worst_diff:
                worst_diff = di
                worst_pair = (key, g4, g3)
    print(f"\n  Paired Glyph Discrepancy |G4_PGOC - G3_Oracle| (n={len(diffs_ink)} glyphs):")
    print(f"    |Δ(Ink/GT)| : p50={pct(diffs_ink,50):.4f}, p90={pct(diffs_ink,90):.4f}, p99={pct(diffs_ink,99):.4f}, max={max(diffs_ink):.4f}")
    print(f"    |Δ(dx_px)|  : p50={pct(diffs_dx,50):.4f}, p90={pct(diffs_dx,90):.4f}, p99={pct(diffs_dx,99):.4f}, max={max(diffs_dx):.4f}")
    print(f"    |Δ(CArea)|  : p50={pct(diffs_car,50):.4f}, p90={pct(diffs_car,90):.4f}, p99={pct(diffs_car,99):.4f}, max={max(diffs_car):.4f}")
    if worst_pair:
        k, g4, g3 = worst_pair
        print(f"    Worst glyph: {k[0]} gid={k[2]}@{k[1]}ppem: G4 Ink/GT={g4['bow_ink_vs_gt']} (dx={g4['dx_px']}) vs G3 Ink/GT={g3['bow_ink_vs_gt']} (dx={g3['dx_px']})")


def render_svg_to_png(svg_path, png_path, width=1400):
    subprocess.run(["rsvg-convert", "-w", str(width), "-o", png_path, svg_path], check=True)


def make_audited_charts(unseen_summary, chrom_rows):
    """Render two crisp audited charts: (1) Factorial & Exact Baseline Frontier on Unseen 24 Faces,
    (2) Chromatic & Layered Compositing deltaE Comparison."""
    # Chart 1: Unseen 24-Face Audited Factorial Comparison
    W, H = 1320, 620
    show = [
        ("B1_stock_srgb",        "B1 Stock sRGB",          "#738694"),
        ("B2_stock_slight_srgb", "B2 Stock Slight+sRGB",   "#5c7080"),
        ("B3_cont_y_only_srgb",  "B3 Cont-Y Only+sRGB",    "#394b59"),
        ("B4_stock_linear",      "B4 Stock Linear",        "#2b95d6"),
        ("B5_g0_c2_only",        "B5 G0 + C2 Only",        "#48aff0"),
        ("B6_pgoc_srgb",         "B6 PGOC + sRGB",         "#29a634"),
        ("B7_pgoc_linear",       "B7 PGOC + Linear",       "#137cbd"),
        ("B8_pgoc_ship_lut",     "B8 PGOC + ShipLUT",      "#7157d9"),
        ("A4_shipping_coretext", "A4 Shipping coretext",   "#8f398f"),
        ("A5a_pr13_encoded",     "A5a PR#13 Encoded (5x)", "#db3737"),
        ("A5b_pr13_linear",      "A5b PR#13 Linear (5x)",  "#ff7373"),
        ("A6_pgoc_c2",           "A6 PGOC + C2 (1x)",      "#0f9960"),
        ("A7_pgoc_cont_y_c2",    "A7 PGOC+ContY+C2 (1x)",  "#008075"),
        ("A9_simple_hyd_c2",     "A9 SimpleHyd + C2 (1x)", "#d9822b"),
        ("A8_g3_ref_opt_c2",     "A8 G3 LFS-Opt (Oracle)", "#106ba3"),
    ]

    parts = [f"""<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">
  <style>
    text {{ font-family: 'Inter', 'Adwaita Sans', 'Liberation Sans', sans-serif; fill: #182026; }}
    .title {{ font-size: 19px; font-weight: 700; }}
    .sub {{ font-size: 12.5px; fill: #5c7080; }}
    .pt {{ font-size: 13.5px; font-weight: 600; }}
    .ax {{ font-size: 11.5px; fill: #394b59; }}
    .tk {{ font-size: 10.5px; fill: #5c7080; }}
    .lb {{ font-size: 11px; }}
    .grid {{ stroke: #e1e8ed; stroke-width: 1; }}
  </style>
  <rect width="{W}" height="{H}" fill="#ffffff" rx="8"/>
  <text x="28" y="34" class="title">Audited Factorial &amp; Exact Baseline Comparison (24 Strictly Unseen Faces, 10–32 ppem)</text>
  <text x="28" y="54" class="sub">Corrected A4 (exact shipping SkMaskGamma LUT) &amp; A5a (actual PR #13 encoded-space), plus hinting/geometry/compositor controls</text>
"""]

    # Left panel: Connected-Component Counter Area Retention vs WoB/BoW Asymmetry
    px, py, pw, ph = 70, 95, 560, 440
    parts.append(f'<text x="{px}" y="{py-10}" class="pt">Phase Shimmer CV vs Polarity Asymmetry |WoB/BoW − 1|</text>')
    parts.append(f'<rect x="{px}" y="{py}" width="{pw}" height="{ph}" fill="#fafcfd" stroke="#d8e1e8"/>')
    xmin, xmax = 0.0, 4.5
    ymin, ymax = 0.0, 115.0
    for k in range(6):
        xv = xmin + (xmax - xmin) * k / 5.0
        xx = px + (xv - xmin) / (xmax - xmin) * pw
        parts.append(f'<line x1="{xx:.1f}" y1="{py}" x2="{xx:.1f}" y2="{py+ph}" class="grid"/>')
        parts.append(f'<text x="{xx:.1f}" y="{py+ph+16}" text-anchor="middle" class="tk">{xv:.1f}%</text>')
    for k in range(6):
        yv = ymin + (ymax - ymin) * k / 5.0
        yy = py + ph - (yv - ymin) / (ymax - ymin) * ph
        parts.append(f'<line x1="{px}" y1="{yy:.1f}" x2="{px+pw}" y2="{yy:.1f}" class="grid"/>')
        parts.append(f'<text x="{px-8}" y="{yy+4:.1f}" text-anchor="end" class="tk">{yv:.0f}%</text>')
    parts.append(f'<text x="{px+pw/2:.1f}" y="{py+ph+38}" text-anchor="middle" class="ax">Mean Fractional-Phase Peak Contrast CV (%)</text>')
    parts.append(f'<text x="20" y="{py+ph/2:.1f}" text-anchor="middle" transform="rotate(-90 20 {py+ph/2:.1f})" class="ax">|WoB / BoW − 1.0| Asymmetry (%)</text>')

    # Plot selected non-cluttered key points with clean leader lines where clustered
    key_scatter = [
        ("B1_stock_srgb",        "B1 Stock sRGB",        "#738694", (12, -3)),
        ("B2_stock_slight_srgb", "B2 Slight+sRGB",       "#5c7080", (12, 14)),
        ("B4_stock_linear",      "B4 Stock Linear",      "#2b95d6", (-112, -8)),
        ("B5_g0_c2_only",        "B5 G0+C2 Only",        "#48aff0", (14, -18)),
        ("B7_pgoc_linear",       "B7 PGOC+Linear",       "#137cbd", (12, 4)),
        ("A4_shipping_coretext", "A4 Shipping coretext", "#8f398f", (12, -4)),
        ("A5a_pr13_encoded",     "A5a PR#13 Encoded",    "#db3737", (-95, -20)),
        ("A5b_pr13_linear",      "A5b PR#13 Linear",     "#ff7373", (-122, 16)),
        ("A6_pgoc_c2",           "A6 PGOC+C2",           "#0f9960", (2, -32)),
        ("A7_pgoc_cont_y_c2",    "A7 PGOC+ContY",        "#008075", (-102, 26)),
        ("A9_simple_hyd_c2",     "A9 SimpleHyd+C2",      "#d9822b", (24, 24)),
    ]
    for code, lbl, col, (ox, oy) in key_scatter:
        if code not in unseen_summary:
            continue
        d = unseen_summary[code]
        cx = px + (min(xmax, d["cv"]) - xmin) / (xmax - xmin) * pw
        cy = py + ph - (min(ymax, abs(d["wob_bow"] - 1.0) * 100.0) - ymin) / (ymax - ymin) * ph
        if abs(ox) > 18 or abs(oy) > 15:
            lx = cx + ox + (42 if ox < -20 else 0)
            ly = cy + oy - (4 if oy > 0 else -4)
            parts.append(f'<line x1="{cx:.1f}" y1="{cy:.1f}" x2="{lx:.1f}" y2="{ly:.1f}" stroke="{col}" stroke-width="0.9" opacity="0.6"/>')
        parts.append(f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="5.5" fill="{col}" stroke="#fff" stroke-width="1.5"/>')
        parts.append(f'<text x="{cx+ox:.1f}" y="{cy+oy:.1f}" class="lb" fill="{col}">{lbl}</text>')

    # Right panel: 4-Connected Counter Area Retention & Hole Loss %
    rx, ry, rw, rh = 685, 95, 600, 440
    parts.append(f'<text x="{rx}" y="{ry-10}" class="pt">4-Connected Counter Area Ratio (vs Stock sRGB) &amp; Hole Loss %</text>')
    parts.append(f'<rect x="{rx}" y="{ry}" width="{rw}" height="{rh}" fill="#fafcfd" stroke="#d8e1e8"/>')
    step_y = (rh - 18) / len(show)
    cmin, cmax = 0.50, 1.60
    bar_max_w = rw - 300
    for idx, (code, lbl, col) in enumerate(show):
        if code not in unseen_summary:
            continue
        d = unseen_summary[code]
        by = ry + 10 + idx * step_y
        frac = max(0.0, min(1.0, (d["carea"] - cmin) / (cmax - cmin)))
        bw = frac * bar_max_w
        parts.append(f'<text x="{rx+8}" y="{by+14}" class="lb">{lbl}</text>')
        parts.append(f'<rect x="{rx+180}" y="{by+2}" width="{bw:.1f}" height="15" rx="3" fill="{col}" opacity="0.88"/>')
        parts.append(f'<text x="{rx+186+bw:.1f}" y="{by+14}" class="tk">{d["carea"]:.3f} (loss {d["hloss"]:.1f}%)</text>')
    # Reference 1.0 line
    x10 = rx + 180 + ((1.0 - cmin) / (cmax - cmin)) * bar_max_w
    parts.append(f'<line x1="{x10:.1f}" y1="{ry}" x2="{x10:.1f}" y2="{ry+rh}" stroke="#182026" stroke-dasharray="4,3"/>')
    parts.append(f'<text x="{rx+180}" y="{ry+rh+16}" class="tk">0.50</text>')
    parts.append(f'<text x="{x10:.1f}" y="{ry+rh+16}" text-anchor="middle" class="tk">1.00 (Stock)</text>')
    parts.append(f'<text x="{rx+180+bar_max_w:.1f}" y="{ry+rh+16}" text-anchor="end" class="tk">1.60</text>')

    parts.append("</svg>")
    svg1 = os.path.join(CH, "audited_factorial_unseen.svg")
    png1 = os.path.join(CH, "audited_factorial_unseen.png")
    open(svg1, "w").write("\n".join(parts))
    render_svg_to_png(svg1, png1, 1400)
    print(f"[OK] Rendered {png1}")

    # Chart 2: Chromatic & Layered Compositing deltaE Audit (Item 4)
    W2, H2 = 1240, 480
    scenarios = [
        ("BoW_achromatic", "BoW (0 on 1)"),
        ("WoB_achromatic", "WoB (1 on 0)"),
        ("Red_on_Green_fringe", "Red on Green"),
        ("Cyan_on_Red_fringe", "Cyan on Red"),
        ("Blue_on_White_UI", "Blue on White"),
        ("Amber_on_Dark_UI", "Amber on Dark"),
        ("SemiTransp_50pct_BoW", "50% Alpha BoW"),
        ("SemiTransp_50pct_RGB", "50% Alpha RGB"),
    ]
    modes = [
        ("C0_sRGB", "C0 Stock sRGB", "#738694"),
        ("C_Ship_SkMaskGamma_LUT", "Shipping SkMaskGamma LUT", "#8f398f"),
        ("C2_PGOC_FgGamma", "C2 PGOC Fg-Gamma", "#0f9960"),
        ("C3_CovOnly", "C3 Coverage-Only", "#d9822b"),
    ]
    lookup = {(r["scenario"], r["comp_mode"]): float(r["mean_deltaE_vs_linear"]) for r in chrom_rows}

    p2 = [f"""<svg xmlns="http://www.w3.org/2000/svg" width="{W2}" height="{H2}" viewBox="0 0 {W2} {H2}">
  <style>
    text {{ font-family: 'Inter', 'Adwaita Sans', 'Liberation Sans', sans-serif; fill: #182026; }}
    .title {{ font-size: 19px; font-weight: 700; }}
    .sub {{ font-size: 12.5px; fill: #5c7080; }}
    .ax {{ font-size: 11.5px; fill: #394b59; }}
    .tk {{ font-size: 10.5px; fill: #5c7080; }}
    .lb {{ font-size: 11px; }}
    .grid {{ stroke: #e1e8ed; stroke-width: 1; }}
  </style>
  <rect width="{W2}" height="{H2}" fill="#ffffff" rx="8"/>
  <text x="28" y="34" class="title">Chromatic &amp; Semi-Transparent Compositing Error (Mean CIE ΔE76 vs Exact Linear Light)</text>
  <text x="28" y="54" class="sub">Quantifying chromatic fringing &amp; alpha-compositing error across all 254 partial coverage levels (lower ΔE = closer to physical linear light)</text>
"""]
    gx, gy, gw, gh = 70, 88, 1130, 300
    p2.append(f'<rect x="{gx}" y="{gy}" width="{gw}" height="{gh}" fill="#fafcfd" stroke="#d8e1e8"/>')
    ymax2 = 30.0
    for k in range(7):
        yv = k * 5.0
        yy = gy + gh - (yv / ymax2) * gh
        p2.append(f'<line x1="{gx}" y1="{yy:.1f}" x2="{gx+gw}" y2="{yy:.1f}" class="grid"/>')
        p2.append(f'<text x="{gx-8}" y="{yy+4:.1f}" text-anchor="end" class="tk">{yv:.0f}</text>')
    p2.append(f'<text x="22" y="{gy+gh/2:.1f}" text-anchor="middle" transform="rotate(-90 22 {gy+gh/2:.1f})" class="ax">Mean CIE ΔE76 vs Linear Light</text>')

    grp_w = gw / len(scenarios)
    bw = 22
    for si, (scode, slbl) in enumerate(scenarios):
        x0 = gx + si * grp_w + 18
        for mi, (mcode, mlbl, mcol) in enumerate(modes):
            val = min(ymax2, lookup.get((scode, mcode), 0.0))
            bh = (val / ymax2) * gh
            bx = x0 + mi * (bw + 4)
            by = gy + gh - bh
            p2.append(f'<rect x="{bx:.1f}" y="{by:.1f}" width="{bw}" height="{bh:.1f}" rx="2" fill="{mcol}" opacity="0.9"/>')
            p2.append(f'<text x="{bx+bw/2:.1f}" y="{by-4:.1f}" text-anchor="middle" class="tk">{val:.1f}</text>')
        p2.append(f'<text x="{gx + (si+0.5)*grp_w:.1f}" y="{gy+gh+18}" text-anchor="middle" class="lb">{slbl}</text>')

    for mi, (mcode, mlbl, mcol) in enumerate(modes):
        lx = 70 + mi * 270
        p2.append(f'<rect x="{lx}" y="440" width="16" height="12" rx="2" fill="{mcol}"/>')
        p2.append(f'<text x="{lx+22}" y="450" class="lb">{mlbl}</text>')

    p2.append("</svg>")
    svg2 = os.path.join(CH, "audit_chromatic_deltaE.svg")
    png2 = os.path.join(CH, "audit_chromatic_deltaE.png")
    open(svg2, "w").write("\n".join(p2))
    render_svg_to_png(svg2, png2, 1400)
    print(f"[OK] Rendered {png2}")


def main():
    chrom = load_csv("audit_chromatic.csv")
    pix_ex = load_csv("audit_pixel_exact.csv")
    pix_fp = load_csv("audit_pixel_fp.csv")
    h2 = load_csv("audit_h2_smoothness.csv")
    dev = load_csv("audit_factorial_dev.csv")
    ho = load_csv("audit_factorial_heldout.csv")
    unseen = load_csv("audit_factorial_unseen.csv")
    sens = load_csv("audit_sensitivity_dev.csv")
    g_ho = load_csv("audit_glyph_dist_heldout.csv")
    g_un = load_csv("audit_glyph_dist_unseen.csv")

    summarize_chromatic(chrom)
    summarize_pixel_exact(pix_ex)
    summarize_pixel_fp(pix_fp)
    summarize_h2(h2)
    summarize_factorial(dev, "DEV CORPUS (69 FACES x 8 SIZES) — FULL FACTORIAL")
    summarize_weight_progression(dev)
    summarize_factorial(ho, "HELD-OUT CORPUS (25 FACES x 8 SIZES) — FULL FACTORIAL")
    unseen_sum = summarize_factorial(unseen, "BRAND-NEW UNSEEN AUDIT CORPUS (24 FACES x 8 SIZES) — FULL FACTORIAL")
    summarize_bands(unseen, "UNSEEN AUDIT CORPUS (24 FACES)")
    summarize_factorial(sens, "DEV SENSITIVITY & SIMPLER-ALTERNATIVE SWEEP (Item 11)")
    summarize_glyph_distributions(g_ho, "HELD-OUT 25 FACES")
    summarize_glyph_distributions(g_un, "BRAND-NEW UNSEEN 24 FACES")

    make_audited_charts(unseen_sum, chrom)


if __name__ == "__main__":
    main()
