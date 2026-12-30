#!/usr/bin/env python3
"""
Analyze Clearstem Principled Font Smoothing benchmark CSVs and render clean SVG/PNG charts.
Zero external Python dependencies (uses stdlib csv/math + rsvg-convert for crisp 2x PNGs).
"""

import csv
import math
import os
import subprocess
from collections import defaultdict

RES_DIR = "results"
CHART_DIR = "charts"
os.makedirs(CHART_DIR, exist_ok=True)


def load_csv(name):
    with open(os.path.join(RES_DIR, name), newline="") as f:
        return list(csv.DictReader(f))


def mean(xs):
    return sum(xs) / len(xs) if xs else 0.0


def std(xs):
    if len(xs) < 2:
        return 0.0
    m = mean(xs)
    return math.sqrt(sum((x - m) ** 2 for x in xs) / len(xs))


def summarize_corpus(rows, label):
    print(f"\n================ {label} ================")
    by_arch = defaultdict(list)
    for r in rows:
        by_arch[r["arch"]].append(r)

    header = (
        f"{'Arch':<20} {'MaxAdv':>7} {'Clip%':>6} {'PhCV%':>6} {'PeakC':>6} "
        f"{'Ink/GT':>7} {'WoB/BoW':>8} {'ShH':>6} {'ShV':>6} {'CntOp':>6} {'Plug%':>6} "
        f"{'dx_px':>6} {'us/g':>7} {'Cache':>5}"
    )
    print(header)
    print("-" * len(header))

    summary = {}
    for arch, rs in by_arch.items():
        s = {
            "max_adv": max(float(r["max_adv_err_px"]) for r in rs),
            "clip": mean([float(r["clip_rate_pct"]) for r in rs]),
            "cv": mean([float(r["phase_cv_pct"]) for r in rs]),
            "peak": mean([float(r["mean_peak_contrast"]) for r in rs]),
            "ink_gt": mean([float(r["bow_ink_ratio_vs_gt"]) for r in rs]),
            "wob_bow": mean([float(r["wob_bow_ratio"]) for r in rs]),
            "sh_h": mean([float(r["edge_sharp_h"]) for r in rs]),
            "sh_v": mean([float(r["edge_sharp_v"]) for r in rs]),
            "cnt_op": mean([float(r["counter_open_mean"]) for r in rs]),
            "plug": mean([float(r["counter_plug_pct"]) for r in rs]),
            "dx": mean([float(r["mean_delta_x_px"]) for r in rs]),
            "us": mean([float(r["geom_us_per_glyph"]) for r in rs]),
            "cache": int(rs[0]["cache_mult"]),
        }
        summary[arch] = s
        print(
            f"{arch:<20} {s['max_adv']:7.4f} {s['clip']:6.2f} {s['cv']:6.2f} {s['peak']:6.3f} "
            f"{s['ink_gt']:7.3f} {s['wob_bow']:8.3f} {s['sh_h']:6.3f} {s['sh_v']:6.3f} "
            f"{s['cnt_op']:6.3f} {s['plug']:6.2f} {s['dx']:6.3f} {s['us']:7.2f} {s['cache']:4d}x"
        )
    return summary


def summarize_weight_progression(dev_rows):
    print("\n--- Dev Inter Variable Weight Progression Distortion (14 ppem) ---")
    # Compare ink_L(wght=700)/ink_L(wght=400) and ink_L(wght=200)/ink_L(wght=400) vs GT ratio
    by_arch_w = defaultdict(dict)
    gt_by_w = {}
    for r in dev_rows:
        if r["face_id"].startswith("inter_var_") and float(r["ppem"]) == 14.0:
            w = int(r["wght_override"])
            by_arch_w[r["arch"]][w] = float(r["bow_ink_L"])
            gt_by_w[w] = float(r["gt_area_px"])
    if 400 in gt_by_w and 700 in gt_by_w and 200 in gt_by_w:
        gt_700_400 = gt_by_w[700] / gt_by_w[400]
        gt_200_400 = gt_by_w[200] / gt_by_w[400]
        print(f"Ground truth vector ratio: w200/w400={gt_200_400:.3f}, w700/w400={gt_700_400:.3f}")
        for arch, wm in by_arch_w.items():
            if 400 in wm and 700 in wm and 200 in wm:
                r200 = wm[200] / wm[400]
                r700 = wm[700] / wm[400]
                e200 = 100.0 * (r200 - gt_200_400) / gt_200_400
                e700 = 100.0 * (r700 - gt_700_400) / gt_700_400
                print(
                    f"  {arch:<20} w200/w400={r200:.3f} ({e200:+5.1f}%)  "
                    f"w700/w400={r700:.3f} ({e700:+5.1f}%)"
                )


def summarize_size_bands(rows, label):
    print(f"\n--- {label}: Small (10-16 ppem) vs Retina UI (20-28 ppem) vs Display (32 ppem) ---")
    bands = [("10-16", (10, 12, 14, 16)), ("20-28", (20, 24, 28)), ("32", (32,))]
    archs = list(dict.fromkeys(r["arch"] for r in rows))
    for bname, bsizes in bands:
        print(f"  Band {bname} ppem:")
        for arch in archs:
            rs = [r for r in rows if r["arch"] == arch and int(float(r["ppem"])) in bsizes]
            if not rs:
                continue
            print(
                f"    {arch:<20} dx={mean([float(r['mean_delta_x_px']) for r in rs]):.3f}px  "
                f"PhCV={mean([float(r['phase_cv_pct']) for r in rs]):5.2f}%  "
                f"Ink/GT={mean([float(r['bow_ink_ratio_vs_gt']) for r in rs]):.3f}  "
                f"WoB/BoW={mean([float(r['wob_bow_ratio']) for r in rs]):.3f}  "
                f"ShH={mean([float(r['edge_sharp_h']) for r in rs]):.3f}  "
                f"CntOp={mean([float(r['counter_open_mean']) for r in rs]):.3f}"
            )


def summarize_heldout_subgroups(ho_rows):
    print("\n--- Held-Out Critical Subgroups ---")
    groups = [
        ("Pixel-Aligned (Unbroken)", lambda r: r["category"] == "pixel-aligned"),
        ("Dense CJK (Noto Serif CJK Bold)", lambda r: r["script"] == "cjk"),
        ("Arabic Nastaliq", lambda r: r["script"] == "arabic"),
        ("High-Contrast Display/Heavy", lambda r: r["category"] == "display-heavy"),
        ("Condensed (Nimbus Narrow)", lambda r: r["category"].startswith("condensed")),
    ]
    archs = [
        "A1_stock_srgb",
        "A2_stock_linear",
        "A3_coverage_only",
        "A4_legacy_coretext",
        "A5_pr13_macos_fit",
        "A6_pgoc_principled",
        "A7_pgoc_cont_y",
        "A8_g3_ref_opt",
    ]
    for gname, pred in groups:
        print(f"  {gname}:")
        for arch in archs:
            rs = [r for r in ho_rows if r["arch"] == arch and pred(r)]
            if not rs:
                continue
            print(
                f"    {arch:<20} dx={mean([float(r['mean_delta_x_px']) for r in rs]):.3f}  "
                f"Ink/GT={mean([float(r['bow_ink_ratio_vs_gt']) for r in rs]):.3f}  "
                f"WoB/BoW={mean([float(r['wob_bow_ratio']) for r in rs]):.3f}  "
                f"CntOp={mean([float(r['counter_open_mean']) for r in rs]):.3f}  "
                f"Plug%={mean([float(r['counter_plug_pct']) for r in rs]):5.1f}  "
                f"PixMod%={mean([float(r['pixel_mod_pct']) for r in rs]):5.2f}"
            )


def summarize_synthetic(syn_rows):
    print("\n================ SYNTHETIC FIXTURES ================")
    print("1) Uniform stem (w=1.00 px across 16 phases):")
    for r in syn_rows:
        if r["fixture"] == "uniform_stem" and float(r["param"]) == 1.00:
            print(
                f"  {r['arch']:<20} PhCV={float(r['phase_contrast_cv_pct']):5.2f}%  "
                f"Peak={float(r['mean_peak_contrast']):.3f}  "
                f"w_BoW={float(r['eff_width_bow']):.3f}  w_WoB={float(r['eff_width_wob']):.3f}  "
                f"WoB/BoW={float(r['wob_bow_ratio']):.3f}  dx={float(r['delta_x_px']):.3f}"
            )
    print("2) Counter ring (gap=0.75 px & 1.00 px, stem=1.05 px):")
    for gap in (0.75, 1.00):
        print(f"  gap={gap:.2f} px:")
        for r in syn_rows:
            if r["fixture"] == "counter_ring" and abs(float(r["param"]) - gap) < 0.01:
                print(
                    f"    {r['arch']:<20} open_max={float(r['counter_open_min']):.3f}  "
                    f"dx={float(r['delta_x_px']):.3f}"
                )
    print("3) High-contrast serif H (true ratio 2.0/0.6 = 3.333):")
    for r in syn_rows:
        if r["fixture"] == "high_contrast_H":
            print(
                f"  {r['arch']:<20} stem={float(r['eff_width_bow']):.3f}  "
                f"hair={float(r['eff_width_wob']):.3f}  ratio={float(r['wob_bow_ratio']):.3f}  "
                f"dx={float(r['delta_x_px']):.3f}  dy={float(r['delta_y_px']):.3f}"
            )
    print("4) Pixel-grid 1.00 px fixture (target: 0.00% modified pixels):")
    for r in syn_rows:
        if r["fixture"] == "pixel_grid_1px":
            print(
                f"  {r['arch']:<20} dx={float(r['delta_x_px']):.4f}  "
                f"modified_px={float(r['modified_px_pct']):.2f}%"
            )


def render_svg_to_png(svg_path, png_path, width=1400):
    subprocess.run(
        ["rsvg-convert", "-w", str(width), "-o", png_path, svg_path],
        check=True,
    )


def svg_header(w, h, title, subtitle):
    title = title.replace("&", "&amp;")
    subtitle = subtitle.replace("&", "&amp;")
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
  <style>
    text {{ font-family: 'Inter', 'Adwaita Sans', 'Liberation Sans', sans-serif; fill: #182026; }}
    .title {{ font-size: 20px; font-weight: 700; }}
    .sub {{ font-size: 13px; fill: #5c7080; }}
    .ax {{ font-size: 12px; fill: #394b59; }}
    .tick {{ font-size: 11px; fill: #5c7080; }}
    .leg {{ font-size: 11.5px; fill: #182026; }}
    .panel-title {{ font-size: 14px; font-weight: 600; fill: #10161a; }}
    .grid {{ stroke: #e1e8ed; stroke-width: 1; }}
    .axis {{ stroke: #8a9ba8; stroke-width: 1.2; }}
  </style>
  <rect width="{w}" height="{h}" fill="#ffffff" rx="8"/>
  <text x="32" y="36" class="title">{title}</text>
  <text x="32" y="56" class="sub">{subtitle}</text>
"""


PALETTE = {
    "A1_stock_srgb": "#738694",
    "A2_stock_linear": "#2b95d6",
    "A3_coverage_only": "#d9822b",
    "A4_legacy_coretext": "#8f398f",
    "A5_pr13_macos_fit": "#db3737",
    "A6_pgoc_principled": "#0f9960",
    "A7_pgoc_cont_y": "#008075",
    "A8_g3_ref_opt": "#106ba3",
}

LABELS = {
    "A1_stock_srgb": "A1 Stock sRGB",
    "A2_stock_linear": "A2 Stock Linear",
    "A3_coverage_only": "A3 Coverage-Only",
    "A4_legacy_coretext": "A4 Legacy coretext",
    "A5_pr13_macos_fit": "A5 PR#13 macOS-fit (5x)",
    "A6_pgoc_principled": "A6 PGOC Fast (1x)",
    "A7_pgoc_cont_y": "A7 PGOC + Cont-Y (1x)",
    "A8_g3_ref_opt": "A8 G3 Ref LFS-Opt",
}


def make_chart_size_continuity(sweep_rows):
    """Chart 1: 1-ppem size continuity (8..36 ppem) — dx(ppem), Ink/GT, WoB/BoW, Edge Sharpness H"""
    W, H = 1280, 760
    parts = [
        svg_header(
            W, H,
            "Size Continuity & Mechanism Separation (8–36 ppem, Liberation Sans Regular)",
            "1-ppem sweep testing smoothness, Retina 20–28 ppem coverage, polarity symmetry, and horizontal edge sharpness"
        )
    ]

    archs = [
        "A1_stock_srgb", "A2_stock_linear", "A3_coverage_only",
        "A4_legacy_coretext", "A5_pr13_macos_fit", "A6_pgoc_principled", "A7_pgoc_cont_y"
    ]
    by_arch = defaultdict(list)
    for r in sweep_rows:
        by_arch[r["arch"]].append(r)

    panels = [
        ("mean_delta_x_px", "Geometry Expansion Δx (px)", 0.0, 0.55, 55, 95, 570, 250, None),
        ("bow_ink_vs_gt", "BoW Perceptual Ink / Ground-Truth Area", 0.65, 1.55, 675, 95, 570, 250, 1.0),
        ("wob_bow_ratio", "WoB / BoW Perceptual Symmetry (1.0 = ideal)", 0.90, 2.50, 55, 420, 570, 250, 1.0),
        ("edge_sharp_h", "Horizontal Stroke Edge Sharpness (proxy)", 0.48, 0.88, 675, 420, 570, 250, None),
    ]

    for col, ptitle, ymin, ymax, px, py, pw, ph, ref_y in panels:
        parts.append(f'<text x="{px}" y="{py - 10}" class="panel-title">{ptitle.replace("&", "&amp;")}</text>')
        parts.append(f'<rect x="{px}" y="{py}" width="{pw}" height="{ph}" fill="#fafcfd" stroke="#d8e1e8"/>')
        # Retina 20-28 ppem highlight band
        rx0 = px + (20.0 - 8.0) / 28.0 * pw
        rx1 = px + (28.0 - 8.0) / 28.0 * pw
        parts.append(f'<rect x="{rx0:.1f}" y="{py}" width="{rx1 - rx0:.1f}" height="{ph}" fill="#e6f7f1" opacity="0.55"/>')
        parts.append(f'<text x="{(rx0+rx1)/2:.1f}" y="{py+14}" text-anchor="middle" class="tick">20–28 ppem (2x UI)</text>')

        # Grid & Y ticks
        for k in range(5):
            yv = ymin + (ymax - ymin) * k / 4.0
            yy = py + ph - (yv - ymin) / (ymax - ymin) * ph
            parts.append(f'<line x1="{px}" y1="{yy:.1f}" x2="{px+pw}" y2="{yy:.1f}" class="grid"/>')
            parts.append(f'<text x="{px-6}" y="{yy+4:.1f}" text-anchor="end" class="tick">{yv:.2f}</text>')

        # X ticks
        for p in (8, 12, 16, 20, 24, 28, 32, 36):
            xx = px + (p - 8.0) / 28.0 * pw
            parts.append(f'<line x1="{xx:.1f}" y1="{py}" x2="{xx:.1f}" y2="{py+ph}" class="grid"/>')
            parts.append(f'<text x="{xx:.1f}" y="{py+ph+16}" text-anchor="middle" class="tick">{p}</text>')
        parts.append(f'<text x="{px+pw/2:.1f}" y="{py+ph+34}" text-anchor="middle" class="ax">Rasterization size (ppem)</text>')

        if ref_y is not None:
            yy = py + ph - (ref_y - ymin) / (ymax - ymin) * ph
            parts.append(f'<line x1="{px}" y1="{yy:.1f}" x2="{px+pw}" y2="{yy:.1f}" stroke="#182026" stroke-dasharray="5,4" stroke-width="1.1"/>')

        for arch in archs:
            pts = []
            for r in by_arch[arch]:
                p = float(r["ppem"])
                v = max(ymin, min(ymax, float(r[col])))
                xx = px + (p - 8.0) / 28.0 * pw
                yy = py + ph - (v - ymin) / (ymax - ymin) * ph
                pts.append(f"{xx:.1f},{yy:.1f}")
            sw = "2.6" if arch in ("A6_pgoc_principled", "A7_pgoc_cont_y") else "1.8"
            dash = ' stroke-dasharray="6,3"' if arch == "A7_pgoc_cont_y" else ""
            parts.append(f'<polyline fill="none" stroke="{PALETTE[arch]}" stroke-width="{sw}"{dash} points="{" ".join(pts)}"/>')

    # Legend at bottom
    lx, ly = 45, 725
    for idx, arch in enumerate(archs):
        ox = lx + idx * 176
        dash = ' stroke-dasharray="5,2"' if arch == "A7_pgoc_cont_y" else ""
        parts.append(f'<line x1="{ox}" y1="{ly-4}" x2="{ox+22}" y2="{ly-4}" stroke="{PALETTE[arch]}" stroke-width="2.6"{dash}/>')
        parts.append(f'<text x="{ox+28}" y="{ly}" class="leg">{LABELS[arch]}</text>')

    parts.append("</svg>")
    svg_path = os.path.join(CHART_DIR, "size_continuity_curves.svg")
    png_path = os.path.join(CHART_DIR, "size_continuity_curves.png")
    with open(svg_path, "w") as f:
        f.write("\n".join(parts))
    render_svg_to_png(svg_path, png_path, width=1400)
    print(f"[OK] Rendered {png_path}")


def make_chart_pareto(ho_rows):
    """Chart 2: Held-out 25-face Pareto & Subgroup Comparison (Phase CV vs WoB/BoW, Counter Openness, Runtime)"""
    W, H = 1280, 560
    parts = [
        svg_header(
            W, H,
            "Held-Out 25-Face Validation: Trade-Off Frontier & Counter Preservation",
            "Strictly disjoint held-out corpus (25 faces × 8 sizes, 10–32 ppem) comparing all 7 architectures + G3 reference optimization"
        )
    ]

    archs = [
        "A1_stock_srgb", "A2_stock_linear", "A3_coverage_only",
        "A4_legacy_coretext", "A5_pr13_macos_fit", "A6_pgoc_principled",
        "A7_pgoc_cont_y", "A8_g3_ref_opt"
    ]
    agg = {}
    for a in archs:
        rs = [r for r in ho_rows if r["arch"] == a]
        agg[a] = {
            "cv": mean([float(r["phase_cv_pct"]) for r in rs]),
            "sym_err": abs(mean([float(r["wob_bow_ratio"]) for r in rs]) - 1.0) * 100.0,
            "wob_bow": mean([float(r["wob_bow_ratio"]) for r in rs]),
            "cnt_op": mean([float(r["counter_open_mean"]) for r in rs]),
            "ink_gt": mean([float(r["bow_ink_ratio_vs_gt"]) for r in rs]),
            "us": mean([float(r["geom_us_per_glyph"]) for r in rs]),
        }

    # Left Panel: Scatter Phase CV (%) vs Polarity Asymmetry |WoB/BoW - 1| (%) (lower-left is better!)
    px, py, pw, ph = 70, 105, 530, 350
    parts.append(f'<text x="{px}" y="{py-12}" class="panel-title">Phase Stability vs Polarity Symmetry (lower-left = better)</text>')
    parts.append(f'<rect x="{px}" y="{py}" width="{pw}" height="{ph}" fill="#fafcfd" stroke="#d8e1e8"/>')
    xmin, xmax = 0.0, 4.0
    ymin, ymax = 0.0, 115.0
    for k in range(5):
        xv = xmin + (xmax - xmin) * k / 4.0
        xx = px + (xv - xmin) / (xmax - xmin) * pw
        parts.append(f'<line x1="{xx:.1f}" y1="{py}" x2="{xx:.1f}" y2="{py+ph}" class="grid"/>')
        parts.append(f'<text x="{xx:.1f}" y="{py+ph+16}" text-anchor="middle" class="tick">{xv:.1f}%</text>')
    for k in range(6):
        yv = ymin + (ymax - ymin) * k / 5.0
        yy = py + ph - (yv - ymin) / (ymax - ymin) * ph
        parts.append(f'<line x1="{px}" y1="{yy:.1f}" x2="{px+pw}" y2="{yy:.1f}" class="grid"/>')
        parts.append(f'<text x="{px-8}" y="{yy+4:.1f}" text-anchor="end" class="tick">{yv:.0f}%</text>')
    parts.append(f'<text x="{px+pw/2:.1f}" y="{py+ph+38}" text-anchor="middle" class="ax">Mean Fractional-Phase Peak Contrast CV (%)</text>')
    parts.append(f'<text x="20" y="{py+ph/2:.1f}" text-anchor="middle" transform="rotate(-90 20 {py+ph/2:.1f})" class="ax">|WoB / BoW − 1.0| Asymmetry (%)</text>')

    # Target ideal zone
    ix1 = px + (1.6 - xmin) / (xmax - xmin) * pw
    iy1 = py + ph - (25.0 - ymin) / (ymax - ymin) * ph
    parts.append(f'<rect x="{px}" y="{iy1:.1f}" width="{ix1-px:.1f}" height="{py+ph-iy1:.1f}" fill="#0f9960" opacity="0.09"/>')
    parts.append(f'<text x="{px+8}" y="{iy1+14:.1f}" class="tick" fill="#0f9960">Target low-shimmer / symmetric zone</text>')

    offsets = {
        "A1_stock_srgb": (11, 4),
        "A2_stock_linear": (-108, -10),
        "A3_coverage_only": (11, 4),
        "A4_legacy_coretext": (11, 4),
        "A5_pr13_macos_fit": (-130, 14),
        "A6_pgoc_principled": (12, -4),
        "A7_pgoc_cont_y": (12, 16),
        "A8_g3_ref_opt": (-124, -14),
    }
    for a in archs:
        d = agg[a]
        cx = px + (min(xmax, d["cv"]) - xmin) / (xmax - xmin) * pw
        cy = py + ph - (min(ymax, d["sym_err"]) - ymin) / (ymax - ymin) * ph
        r = 7.5 if a in ("A6_pgoc_principled", "A7_pgoc_cont_y", "A8_g3_ref_opt") else 6.0
        parts.append(f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="{r}" fill="{PALETTE[a]}" stroke="#ffffff" stroke-width="1.5"/>')
        ox, oy = offsets.get(a, (8, 4))
        parts.append(f'<text x="{cx+ox:.1f}" y="{cy+oy:.1f}" class="leg" fill="{PALETTE[a]}">{LABELS[a]}</text>')

    # Right Panel: Horizontal Bar Chart of Counter Openness & Ink Fidelity on Held-Out Corpus
    rx, ry, rw, rh = 685, 105, 555, 350
    parts.append(f'<text x="{rx}" y="{ry-12}" class="panel-title">Counter Openness (1.0 = fully open) &amp; Geometry Cost (µs/glyph)</text>')
    parts.append(f'<rect x="{rx}" y="{ry}" width="{rw}" height="{rh}" fill="#fafcfd" stroke="#d8e1e8"/>')
    bar_h = 26
    gap_y = (rh - 24) / len(archs)
    for idx, a in enumerate(archs):
        d = agg[a]
        by = ry + 14 + idx * gap_y
        # Openness scale [0.5, 1.0]
        frac = max(0.0, min(1.0, (d["cnt_op"] - 0.50) / 0.50))
        bw = frac * (rw - 240)
        parts.append(f'<text x="{rx+10}" y="{by+17}" class="leg">{LABELS[a]}</text>')
        parts.append(f'<rect x="{rx+185}" y="{by+3}" width="{bw:.1f}" height="{bar_h-6}" rx="3" fill="{PALETTE[a]}" opacity="0.88"/>')
        parts.append(f'<text x="{rx+192+bw:.1f}" y="{by+17}" class="tick">{d["cnt_op"]:.3f}  ({d["us"]:.1f} µs)</text>')

    parts.append(f'<text x="{rx+185}" y="{ry+rh+20}" class="tick">0.50</text>')
    parts.append(f'<text x="{rx+185+(rw-240)/2:.1f}" y="{ry+rh+20}" text-anchor="middle" class="tick">0.75</text>')
    parts.append(f'<text x="{rx+rw-55}" y="{ry+rh+20}" text-anchor="end" class="tick">1.00 (open)</text>')
    parts.append(f'<text x="{rx+185+(rw-240)/2:.1f}" y="{ry+rh+38}" text-anchor="middle" class="ax">Mean Interior Counter Luminance (BoW, higher = less plugging)</text>')

    parts.append("</svg>")
    svg_path = os.path.join(CHART_DIR, "heldout_pareto_and_counters.svg")
    png_path = os.path.join(CHART_DIR, "heldout_pareto_and_counters.png")
    with open(svg_path, "w") as f:
        f.write("\n".join(parts))
    render_svg_to_png(svg_path, png_path, width=1400)
    print(f"[OK] Rendered {png_path}")


def make_chart_synthetic(syn_rows):
    """Chart 3: Synthetic Geometric Fixtures — G3 vs G4 Curve Match, 16-Phase CV, Counter Clearance"""
    W, H = 1280, 520
    parts = [
        svg_header(
            W, H,
            "Synthetic Geometric Fixtures: First-Principles Compensation & G3 vs G4 Fidelity",
            "Controlled uniform stems (0.6–4.0 px × 16 phases) and concentric counter rings (0.75–3.0 px interior gap)"
        )
    ]

    archs = [
        "A1_stock_srgb", "A2_stock_linear", "A4_legacy_coretext",
        "A5_pr13_macos_fit", "A6_pgoc_principled", "A8_g3_ref_opt"
    ]

    # Left panel: Stem Width (0.6..4.0 px) -> Phase Contrast CV (%)
    px, py, pw, ph = 65, 100, 550, 330
    parts.append(f'<text x="{px}" y="{py-10}" class="panel-title">16-Phase Peak Contrast Shimmer CV vs Stem Width</text>')
    parts.append(f'<rect x="{px}" y="{py}" width="{pw}" height="{ph}" fill="#fafcfd" stroke="#d8e1e8"/>')
    xmin, xmax = 0.5, 4.1
    ymin, ymax = 0.0, 50.0
    for wv in (0.6, 1.0, 1.5, 2.0, 3.0, 4.0):
        xx = px + (wv - xmin) / (xmax - xmin) * pw
        parts.append(f'<line x1="{xx:.1f}" y1="{py}" x2="{xx:.1f}" y2="{py+ph}" class="grid"/>')
        parts.append(f'<text x="{xx:.1f}" y="{py+ph+16}" text-anchor="middle" class="tick">{wv:.1f} px</text>')
    for k in range(6):
        yv = ymin + (ymax - ymin) * k / 5.0
        yy = py + ph - (yv - ymin) / (ymax - ymin) * ph
        parts.append(f'<line x1="{px}" y1="{yy:.1f}" x2="{px+pw}" y2="{yy:.1f}" class="grid"/>')
        parts.append(f'<text x="{px-8}" y="{yy+4:.1f}" text-anchor="end" class="tick">{yv:.0f}%</text>')
    parts.append(f'<text x="{px+pw/2:.1f}" y="{py+ph+36}" text-anchor="middle" class="ax">True Vector Stem Width (px)</text>')

    for a in archs:
        rs = [r for r in syn_rows if r["fixture"] == "uniform_stem" and r["arch"] == a]
        rs.sort(key=lambda r: float(r["param"]))
        pts = []
        for r in rs:
            xx = px + (float(r["param"]) - xmin) / (xmax - xmin) * pw
            yy = py + ph - (min(ymax, float(r["phase_contrast_cv_pct"])) - ymin) / (ymax - ymin) * ph
            pts.append(f"{xx:.1f},{yy:.1f}")
        sw = "2.6" if a in ("A6_pgoc_principled", "A8_g3_ref_opt") else "1.8"
        dash = ' stroke-dasharray="5,3"' if a == "A8_g3_ref_opt" else ""
        parts.append(f'<polyline fill="none" stroke="{PALETTE[a]}" stroke-width="{sw}"{dash} points="{" ".join(pts)}"/>')

    # Right panel: Counter ring interior gap (0.75..3.0 px) -> Open interior luminance
    rx, ry, rw, rh = 685, 100, 550, 330
    parts.append(f'<text x="{rx}" y="{ry-10}" class="panel-title">Concentric Counter Ring: Interior Openness vs Gap Width</text>')
    parts.append(f'<rect x="{rx}" y="{ry}" width="{rw}" height="{rh}" fill="#fafcfd" stroke="#d8e1e8"/>')
    gmin, gmax = 0.65, 3.1
    omin, omax = 0.0, 1.05
    for gv in (0.75, 1.0, 1.5, 2.0, 3.0):
        xx = rx + (gv - gmin) / (gmax - gmin) * rw
        parts.append(f'<line x1="{xx:.1f}" y1="{ry}" x2="{xx:.1f}" y2="{ry+rh}" class="grid"/>')
        parts.append(f'<text x="{xx:.1f}" y="{ry+rh+16}" text-anchor="middle" class="tick">{gv:.2f} px</text>')
    for k in range(6):
        yv = k * 0.2
        yy = ry + rh - (yv - omin) / (omax - omin) * rh
        parts.append(f'<line x1="{rx}" y1="{yy:.1f}" x2="{rx+rw}" y2="{yy:.1f}" class="grid"/>')
        parts.append(f'<text x="{rx-8}" y="{yy+4:.1f}" text-anchor="end" class="tick">{yv:.1f}</text>')
    parts.append(f'<text x="{rx+rw/2:.1f}" y="{ry+rh+36}" text-anchor="middle" class="ax">True Interior Counter Gap Width (px)</text>')

    for a in archs:
        rs = [r for r in syn_rows if r["fixture"] == "counter_ring" and r["arch"] == a]
        rs.sort(key=lambda r: float(r["param"]))
        pts = []
        for r in rs:
            xx = rx + (float(r["param"]) - gmin) / (gmax - gmin) * rw
            yy = ry + rh - (min(omax, float(r["counter_open_min"])) - omin) / (omax - omin) * rh
            pts.append(f"{xx:.1f},{yy:.1f}")
        sw = "2.6" if a in ("A6_pgoc_principled", "A8_g3_ref_opt") else "1.8"
        dash = ' stroke-dasharray="5,3"' if a == "A8_g3_ref_opt" else ""
        parts.append(f'<polyline fill="none" stroke="{PALETTE[a]}" stroke-width="{sw}"{dash} points="{" ".join(pts)}"/>')

    # Legend
    lx, ly = 65, 495
    for idx, a in enumerate(archs):
        ox = lx + idx * 195
        dash = ' stroke-dasharray="5,2"' if a == "A8_g3_ref_opt" else ""
        parts.append(f'<line x1="{ox}" y1="{ly-4}" x2="{ox+22}" y2="{ly-4}" stroke="{PALETTE[a]}" stroke-width="2.6"{dash}/>')
        parts.append(f'<text x="{ox+28}" y="{ly}" class="leg">{LABELS[a]}</text>')

    parts.append("</svg>")
    svg_path = os.path.join(CHART_DIR, "synthetic_fixtures_summary.svg")
    png_path = os.path.join(CHART_DIR, "synthetic_fixtures_summary.png")
    with open(svg_path, "w") as f:
        f.write("\n".join(parts))
    render_svg_to_png(svg_path, png_path, width=1400)
    print(f"[OK] Rendered {png_path}")


def main():
    syn_rows = load_csv("synthetic_fixtures.csv")
    dev_rows = load_csv("ablation_dev.csv")
    ho_rows = load_csv("heldout_validation.csv")
    sweep_rows = load_csv("size_continuity.csv")

    summarize_synthetic(syn_rows)
    summarize_corpus(dev_rows, "DEV CORPUS (69 FACES × 8 SIZES)")
    summarize_weight_progression(dev_rows)
    summarize_size_bands(dev_rows, "DEV CORPUS")
    summarize_corpus(ho_rows, "HELD-OUT CORPUS (25 FACES × 8 SIZES)")
    summarize_size_bands(ho_rows, "HELD-OUT CORPUS")
    summarize_heldout_subgroups(ho_rows)

    make_chart_size_continuity(sweep_rows)
    make_chart_pareto(ho_rows)
    make_chart_synthetic(syn_rows)


if __name__ == "__main__":
    main()
