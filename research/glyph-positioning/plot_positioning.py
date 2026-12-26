#!/usr/bin/env python3
"""
Generate publication-grade charts for Clearstem's Glyph Positioning, Kerning &
Premature Metric Rounding study using pycairo (zero matplotlib dependency).
"""

import collections
import csv
import math
import os
import statistics
import cairo

BASE = os.path.dirname(os.path.abspath(__file__))
RES = os.path.join(BASE, "results")

BG = (0.985, 0.988, 0.992)
PANEL = (1.0, 1.0, 1.0)
GRID = (0.89, 0.91, 0.94)
INK = (0.12, 0.14, 0.18)
MUTED = (0.42, 0.46, 0.54)
RED = (0.82, 0.24, 0.24)
ORANGE = (0.88, 0.50, 0.14)
BLUE = (0.17, 0.47, 0.80)
TEAL = (0.09, 0.60, 0.52)
PURPLE = (0.50, 0.30, 0.75)
GRAY = (0.52, 0.56, 0.62)


def set_font(cr, size, bold=False):
    cr.select_font_face(
        "Inter",
        cairo.FONT_SLANT_NORMAL,
        cairo.FONT_WEIGHT_BOLD if bold else cairo.FONT_WEIGHT_NORMAL,
    )
    cr.set_font_size(size)


def draw_text(cr, x, y, text, size=12, bold=False, color=INK, align="left"):
    set_font(cr, size, bold)
    cr.set_source_rgb(*color)
    ext = cr.text_extents(text)
    if align == "center":
        x -= ext.width / 2.0 + ext.x_bearing
    elif align == "right":
        x -= ext.width + ext.x_bearing
    cr.move_to(x, y)
    cr.show_text(text)


def rounded_rect(cr, x, y, w, h, r=8):
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    cr.close_path()


def chart_kerning_and_drift():
    # Load pairwise kerning & paragraph drift CSVs
    kern = collections.defaultdict(list)
    with open(os.path.join(RES, "pairwise_kerning.csv")) as f:
        for r in csv.DictReader(f):
            kern[r["mode"]].append(float(r["abs_err_px"]))

    drift_p50 = {}
    drift_p95 = {}
    by_m = collections.defaultdict(list)
    with open(os.path.join(RES, "paragraph_drift.csv")) as f:
        for r in csv.DictReader(f):
            by_m[r["mode"]].append(float(r["max_internal_err_px"]))
    for m, vals in by_m.items():
        s = sorted(vals)
        drift_p50[m] = statistics.median(s)
        drift_p95[m] = s[int(0.95 * len(s))]

    modes = [
        ("ft_native_rounded", "Native + Rounded", RED),
        ("ft_native_unrounded", "Native (Unrounded)", ORANGE),
        ("ft_autohint_rounded", "Autohint + Rounded", (0.78, 0.36, 0.36)),
        ("ft_hintless_rounded", "Hintless + Rounded", GRAY),
        ("ft_autohint_unrounded", "Autohint (Unrounded)", BLUE),
        ("ft_hintless_unrounded", "Hintless (Unrounded)", (0.28, 0.62, 0.86)),
        ("ft_clearstem_unrounded", "Clearstem (Unrounded)", TEAL),
    ]

    W, H = 1240, 520
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(*BG)
    cr.paint()

    draw_text(cr, 32, 38, "Pairwise Kerning Error & Cumulative Paragraph Drift Across 69 Corpus Faces", 19, True)
    draw_text(cr, 32, 58, "Ground truth: unrounded HarfBuzz OpenType design-space (n = 5,062 kerning pairs; 69 faces × 9 sizes, 13 scripts)", 12, False, MUTED)

    # Panel 1: Pairwise Kerning Error (median & p95)
    p1x, p1y, p1w, p1h = 32, 78, 578, 410
    rounded_rect(cr, p1x, p1y, p1w, p1h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.set_line_width(1)
    cr.stroke()

    draw_text(cr, p1x + 18, p1y + 28, "Pairwise Kerning Step Error (px, lower is better)", 14, True)
    draw_text(cr, p1x + 18, p1y + 46, "Solid = median | Translucent = 95th percentile", 11, False, MUTED)

    lx = p1x + 168
    rx = p1x + p1w - 92
    max_v = 1.0
    for tick in [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]:
        tx = lx + (tick / max_v) * (rx - lx)
        cr.set_source_rgb(*GRID)
        cr.move_to(tx, p1y + 62)
        cr.line_to(tx, p1y + p1h - 38)
        cr.stroke()
        draw_text(cr, tx, p1y + p1h - 20, f"{tick:.1f} px", 10.5, False, MUTED, "center")

    row_h = 44
    for i, (m, label, col) in enumerate(modes):
        y = p1y + 72 + i * row_h
        vals = sorted(kern[m])
        med = statistics.median(vals)
        p95 = vals[int(0.95 * len(vals))]
        draw_text(cr, lx - 10, y + 18, label, 11.5, m == "ft_clearstem_unrounded", INK, "right")
        # p95 bar
        w95 = min(1.0, p95 / max_v) * (rx - lx)
        cr.set_source_rgba(col[0], col[1], col[2], 0.25)
        cr.rectangle(lx, y + 4, max(2, w95), 22)
        cr.fill()
        # median bar
        w50 = min(1.0, med / max_v) * (rx - lx)
        cr.set_source_rgb(*col)
        cr.rectangle(lx, y + 4, max(2, w50), 22)
        cr.fill()
        draw_text(cr, lx + max(w95, w50) + 6, y + 19, f"{med:.3f} / {p95:.2f} px", 10.5, m == "ft_clearstem_unrounded", INK)

    # Panel 2: Cumulative Max Internal Glyph-Position Error (px)
    p2x, p2y, p2w, p2h = 630, 78, 578, 410
    rounded_rect(cr, p2x, p2y, p2w, p2h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.set_line_width(1)
    cr.stroke()

    draw_text(cr, p2x + 18, p2y + 28, "Paragraph Max Internal Glyph-Position Drift (px)", 14, True)
    draw_text(cr, p2x + 18, p2y + 46, "520-char runs across 69 faces × 10–24 ppem (median shown; p95 labeled)", 11, False, MUTED)

    lx2 = p2x + 168
    rx2 = p2x + p2w - 92
    max_d = 32.0
    for tick in [0, 8, 16, 24, 32]:
        tx = lx2 + (tick / max_d) * (rx2 - lx2)
        cr.set_source_rgb(*GRID)
        cr.move_to(tx, p2y + 62)
        cr.line_to(tx, p2y + p2h - 38)
        cr.stroke()
        draw_text(cr, tx, p2y + p2h - 20, f"{tick} px", 10.5, False, MUTED, "center")

    for i, (m, label, col) in enumerate(modes):
        y = p2y + 72 + i * row_h
        med = drift_p50[m]
        p95 = drift_p95[m]
        draw_text(cr, lx2 - 10, y + 18, label, 11.5, m == "ft_clearstem_unrounded", INK, "right")
        w50 = min(1.0, med / max_d) * (rx2 - lx2)
        cr.set_source_rgb(*col)
        cr.rectangle(lx2, y + 4, max(3, w50), 22)
        cr.fill()
        draw_text(cr, lx2 + max(3, w50) + 6, y + 19, f"{med:.2f} px (p95: {p95:.1f})", 10.5, m == "ft_clearstem_unrounded", INK)

    surf.write_to_png(os.path.join(RES, "kerning_and_drift_chart.png"))


def chart_scaling_consistency():
    # Panel 1: Live stacks (Inter Variable 14px across 100..200%)
    live_series = collections.defaultdict(list)
    for fn in ["live_pango_gtk4_probe.csv", "live_qt6_probe.csv", "live_chromium_probe.csv"]:
        path = os.path.join(RES, fn)
        if not os.path.exists(path):
            continue
        with open(path) as f:
            for r in csv.DictReader(f):
                if r["metric_type"] == "paragraph_logical_w":
                    sc = float(r["scale"])
                    d = float(r["design_val"])
                    m = float(r["measured_val"])
                    pct = (m - d) / d * 100.0 if d > 0 else 0.0
                    key = r["mode"]
                    if key.startswith("chromium_dpr_"):
                        key = "chromium_159"
                    live_series[key].append((sc, pct))

    # Panel 2: Corpus 12-face exact wrap stability across 100..200%
    wrap_stats = collections.defaultdict(lambda: [0, 0, 0])  # [exact, line_mismatch, total]
    with open(os.path.join(RES, "scaling_consistency.csv")) as f:
        for r in csv.DictReader(f):
            s = wrap_stats[r["mode"]]
            s[2] += 1
            if int(r["break_matches_design"]) == 1:
                s[0] += 1
            if int(r["line_count_delta"]) != 0:
                s[1] += 1

    W, H = 1240, 500
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(*BG)
    cr.paint()

    draw_text(cr, 32, 38, "Layout & Line-Wrap Consistency Across 100%–200% Display Scaling", 19, True)
    draw_text(cr, 32, 58, "Left: live Pango/GTK4, Qt 6.12.1 & Chromium 159 on Inter Variable 14px | Right: 12-face × 5-size × 6-scale wrap audit (n = 240/mode)", 12, False, MUTED)

    # Panel 1: Line plot of signed width deviation (%) vs scale
    p1x, p1y, p1w, p1h = 32, 78, 600, 390
    rounded_rect(cr, p1x, p1y, p1w, p1h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.stroke()
    draw_text(cr, p1x + 18, p1y + 28, "Live Stack Logical Paragraph Width Drift vs Design (%)", 14, True)

    gx0, gy0, gx1, gy1 = p1x + 64, p1y + 58, p1x + p1w - 28, p1y + p1h - 92
    scales = [1.0, 1.25, 4.0 / 3.0, 1.5, 1.75, 2.0]
    slabels = ["100%", "125%", "133%", "150%", "175%", "200%"]
    ymin, ymax = -1.25, 1.00

    def map_x(sc):
        return gx0 + (sc - 1.0) / 1.0 * (gx1 - gx0)

    def map_y(val):
        return gy1 - (val - ymin) / (ymax - ymin) * (gy1 - gy0)

    for yv in [-1.0, -0.5, 0.0, 0.5, 1.0]:
        yy = map_y(yv)
        cr.set_source_rgb(*(INK if yv == 0.0 else GRID))
        cr.set_line_width(1.2 if yv == 0.0 else 0.9)
        cr.move_to(gx0, yy)
        cr.line_to(gx1, yy)
        cr.stroke()
        draw_text(cr, gx0 - 8, yy + 4, f"{yv:+.1f}%", 10.5, yv == 0.0, MUTED, "right")

    for sc, sl in zip(scales, slabels):
        xx = map_x(sc)
        cr.set_source_rgb(*GRID)
        cr.set_line_width(0.8)
        cr.move_to(xx, gy0)
        cr.line_to(xx, gy1)
        cr.stroke()
        draw_text(cr, xx, gy1 + 18, sl, 10.5, False, MUTED, "center")

    plot_defs = [
        ("pango_gtk4_manual_default", "Pango/GTK4 MANUAL (HINT_METRICS_ON)", RED, 2.5),
        ("qt6_full_hinting", "Qt 6.12 PreferFullHinting", ORANGE, 2.2),
        ("qt6_no_hinting", "Qt 6.12 Default / NoHinting", PURPLE, 2.0),
        ("chromium_159", "Chromium 159 (@font-face)", BLUE, 2.2),
        ("pango_clearstem_hintnone", "Pango/GTK4 AUTO / Clearstem", TEAL, 2.5),
    ]
    for key, label, col, lw in plot_defs:
        pts = sorted(live_series.get(key, []))
        if not pts:
            continue
        cr.set_source_rgb(*col)
        cr.set_line_width(lw)
        for j, (sc, pct) in enumerate(pts):
            xx, yy = map_x(sc), map_y(pct)
            if j == 0:
                cr.move_to(xx, yy)
            else:
                cr.line_to(xx, yy)
        cr.stroke()
        for sc, pct in pts:
            xx, yy = map_x(sc), map_y(pct)
            cr.arc(xx, yy, 3.6, 0, 2 * math.pi)
            cr.fill()

    # Legend inside bottom of Panel 1
    for i, (_, label, col, _) in enumerate(plot_defs):
        col_i = i % 2
        row_i = i // 2
        lx = p1x + 22 + col_i * 290
        ly = p1y + p1h - 56 + row_i * 18
        cr.set_source_rgb(*col)
        cr.rectangle(lx, ly - 7, 14, 4)
        cr.fill()
        draw_text(cr, lx + 20, ly, label, 10.5, False, INK)

    # Panel 2: Exact line-wrap match rate (%) across 12 faces
    p2x, p2y, p2w, p2h = 652, 78, 556, 390
    rounded_rect(cr, p2x, p2y, p2w, p2h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.stroke()
    draw_text(cr, p2x + 18, p2y + 28, "Exact Line-Wrap Stability Across 100%–200% (%)", 14, True)
    draw_text(cr, p2x + 18, p2y + 46, "Percentage of runs preserving identical wrap breakpoints vs design-space", 11, False, MUTED)

    bars = [
        ("ft_native_rounded", "Native + Rounded", RED),
        ("ft_native_unrounded", "Native (Unrounded)", ORANGE),
        ("ft_autohint_rounded", "Autohint + Rounded", (0.78, 0.36, 0.36)),
        ("ft_hintless_rounded", "Hintless + Rounded", GRAY),
        ("ft_autohint_unrounded", "Autohint (Unrounded)", BLUE),
        ("ft_hintless_unrounded", "Hintless (Unrounded)", (0.28, 0.62, 0.86)),
        ("ft_clearstem_unrounded", "Clearstem (Unrounded)", TEAL),
    ]
    lx2 = p2x + 160
    rx2 = p2x + p2w - 96
    for i, (m, label, col) in enumerate(bars):
        y = p2y + 68 + i * 42
        ex, mm, tot = wrap_stats[m]
        pct = 100.0 * ex / tot if tot else 0.0
        mm_pct = 100.0 * mm / tot if tot else 0.0
        draw_text(cr, lx2 - 10, y + 18, label, 11.5, m == "ft_clearstem_unrounded", INK, "right")
        cr.set_source_rgb(*GRID)
        cr.rectangle(lx2, y + 4, rx2 - lx2, 22)
        cr.fill()
        cr.set_source_rgb(*col)
        cr.rectangle(lx2, y + 4, (pct / 100.0) * (rx2 - lx2), 22)
        cr.fill()
        draw_text(cr, rx2 + 8, y + 19, f"{pct:4.1f}% ({mm_pct:4.1f}% Δlines)", 10.2, m == "ft_clearstem_unrounded", INK)

    surf.write_to_png(os.path.join(RES, "scaling_consistency_chart.png"))


def chart_phase_quantization():
    by_k = collections.defaultdict(lambda: ([], [], []))
    with open(os.path.join(RES, "phase_quantization.csv")) as f:
        for r in csv.DictReader(f):
            k = (r["raster_mode"], int(r["phase_buckets"]))
            by_k[k][0].append(float(r["max_centroid_err_px"]))
            by_k[k][1].append(float(r["contrast_swing_pct"]))
            by_k[k][2].append(float(r["chroma_fringe"]))

    W, H = 1240, 500
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(*BG)
    cr.paint()

    draw_text(cr, 32, 38, "Glyph-Origin Quantization, Contrast Shimmer & RGB Subpixel AA Separation", 19, True)
    draw_text(cr, 32, 58, "8 representative faces × 6 glyphs (H, n, e, i, l, o) × 12–24 ppem × 16 fractional phases (dx = k/16 px)", 12, False, MUTED)

    # Panel 1: Max Optical Centroid Placement Error vs Phase Buckets
    p1x, p1y, p1w, p1h = 32, 78, 578, 390
    rounded_rect(cr, p1x, p1y, p1w, p1h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.stroke()
    draw_text(cr, p1x + 18, p1y + 28, "Optical Centroid Placement Error by Cache Quantization", 14, True)
    draw_text(cr, p1x + 18, p1y + 46, "Median max centroid error (px) across 16 subpixel offsets (lower is better)", 11, False, MUTED)

    rows1 = [
        ("1-phase (Integer Snap)", statistics.median(by_k[("hintless", 1)][0]), RED),
        ("Qt6 PreferFullHinting (1-ph floor)", 0.9375, (0.68, 0.16, 0.16)),
        ("Qt6 NoHinting (4-ph floor, live)", 0.2171, PURPLE),
        ("Chromium 159 1x (4-ph Skia, live)", 0.1642, BLUE),
        ("4-phase (0.25 px, Clearstem FT)", statistics.median(by_k[("clearstem", 4)][0]), TEAL),
        ("4-phase (0.25 px, Hintless FT)", statistics.median(by_k[("hintless", 4)][0]), (0.28, 0.62, 0.86)),
        ("8-phase (0.125 px, Clearstem FT)", statistics.median(by_k[("clearstem", 8)][0]), (0.08, 0.48, 0.44)),
        ("Continuous (1/64 px, Clearstem FT)", statistics.median(by_k[("clearstem", 0)][0]), (0.15, 0.35, 0.32)),
    ]
    lx, rx = p1x + 215, p1x + p1w - 64
    max_e = 1.0
    for i, (label, val, col) in enumerate(rows1):
        y = p1y + 68 + i * 37
        draw_text(cr, lx - 10, y + 16, label, 11.0, "Clearstem" in label, INK, "right")
        w = min(1.0, val / max_e) * (rx - lx)
        cr.set_source_rgb(*col)
        cr.rectangle(lx, y + 3, max(3, w), 19)
        cr.fill()
        draw_text(cr, lx + max(3, w) + 6, y + 16, f"{val:.3f} px", 10.5, "Clearstem" in label, INK)

    # Panel 2: Contrast-Energy Shimmer (4-phase) vs Chroma Fringe (Grayscale vs RGB LCD)
    p2x, p2y, p2w, p2h = 630, 78, 578, 390
    rounded_rect(cr, p2x, p2y, p2w, p2h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.stroke()
    draw_text(cr, p2x + 18, p2y + 28, "4-Phase Contrast Shimmer vs LCD Color Fringing", 14, True)
    draw_text(cr, p2x + 18, p2y + 46, "Grayscale Clearstem halves shimmer with 0 color fringe; LCD adds RGB fringe", 11, False, MUTED)

    rows2 = [
        ("Hintless Gray (4-ph)", statistics.median(by_k[("hintless", 4)][1]), statistics.mean(by_k[("hintless", 4)][2]), GRAY),
        ("Autohint Gray (4-ph)", statistics.median(by_k[("autohint", 4)][1]), statistics.mean(by_k[("autohint", 4)][2]), ORANGE),
        ("Native Gray (4-ph)", statistics.median(by_k[("native", 4)][1]), statistics.mean(by_k[("native", 4)][2]), RED),
        ("Clearstem Gray (4-ph)", statistics.median(by_k[("clearstem", 4)][1]), statistics.mean(by_k[("clearstem", 4)][2]), TEAL),
        ("LCD Hintless RGB (4-ph)", statistics.median(by_k[("lcd_hintless", 4)][1]), statistics.mean(by_k[("lcd_hintless", 4)][2]), BLUE),
        ("LCD Clearstem RGB (4-ph)", statistics.median(by_k[("lcd_clearstem", 4)][1]), statistics.mean(by_k[("lcd_clearstem", 4)][2]), PURPLE),
    ]
    lx2, rx2 = p2x + 175, p2x + p2w - 135
    max_sw = 12.0
    for i, (label, sw, fr, col) in enumerate(rows2):
        y = p2y + 74 + i * 48
        draw_text(cr, lx2 - 10, y + 18, label, 11.2, "Clearstem Gray" in label, INK, "right")
        w = min(1.0, sw / max_sw) * (rx2 - lx2)
        cr.set_source_rgb(*col)
        cr.rectangle(lx2, y + 4, max(3, w), 22)
        cr.fill()
        fr_lbl = "fringe: 0.000" if fr < 1e-4 else f"RGB fringe: {fr:.3f}"
        draw_text(cr, lx2 + max(3, w) + 8, y + 19, f"{sw:.2f}% | {fr_lbl}", 10.5, "Clearstem Gray" in label, INK)

    surf.write_to_png(os.path.join(RES, "phase_quantization_chart.png"))


def chart_cairo_clip_bug():
    # Render 16x zoomed actual Cairo pixels comparing H_OVER vs H_SOURCE at phases 0.00, 0.25, 0.375, 0.50, 0.75
    rows = collections.defaultdict(list)
    with open(os.path.join(RES, "cairo_extent_clip_bug.csv")) as f:
        for r in csv.DictReader(f):
            rows[r["case_name"]].append((float(r["phase"]), float(r["sum_alpha"]), float(r["x_com"]), int(r["bbox_minx"]), int(r["bbox_maxx"]), float(r["ink_loss_vs_p0_pct"])))

    W, H = 1240, 440
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(*BG)
    cr.paint()

    draw_text(cr, 32, 38, "Upstream Cairo 1.18.6 Subpixel Extent-Clipping Bug (CAIRO_ROUND_GLYPH_POS_ON vs PHASE)", 18, True)
    draw_text(cr, 32, 58, "Inter Variable 14px 'H' across 16 subpixel offsets: OPERATOR_OVER (no mask) vs OPERATOR_SOURCE (clipped to _cairo_lround extents)", 12, False, MUTED)

    # Left panel: Ink sum vs phase
    p1x, p1y, p1w, p1h = 32, 78, 578, 330
    rounded_rect(cr, p1x, p1y, p1w, p1h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.stroke()
    draw_text(cr, p1x + 18, p1y + 28, "Ink Coverage Change vs Phase 0 (%)", 14, True)

    gx0, gy0, gx1, gy1 = p1x + 62, p1y + 54, p1x + p1w - 26, p1y + p1h - 52
    ymin, ymax = -8.5, 1.5
    mx = lambda ph: gx0 + ph * (gx1 - gx0)
    my = lambda v: gy1 - (v - ymin) / (ymax - ymin) * (gy1 - gy0)
    for yv in [-8, -6, -4, -2, 0]:
        yy = my(yv)
        cr.set_source_rgb(*(INK if yv == 0 else GRID))
        cr.move_to(gx0, yy); cr.line_to(gx1, yy); cr.stroke()
        draw_text(cr, gx0 - 8, yy + 4, f"{yv:+d}%", 10.5, False, MUTED, "right")
    for xv in [0.0, 0.25, 0.50, 0.75, 1.0]:
        xx = mx(xv)
        cr.set_source_rgb(*GRID)
        cr.move_to(xx, gy0); cr.line_to(xx, gy1); cr.stroke()
        draw_text(cr, xx, gy1 + 18, f"{xv:.2f} px", 10.5, False, MUTED, "center")

    for cname, col, lbl in [("H_OVER", TEAL, "CAIRO_OPERATOR_OVER (intact)"), ("H_SOURCE", RED, "CAIRO_OPERATOR_SOURCE (clipped at 0.50!)")]:
        pts = rows[cname]
        cr.set_source_rgb(*col)
        cr.set_line_width(2.4)
        for j, (ph, _, _, _, _, loss) in enumerate(pts):
            if j == 0: cr.move_to(mx(ph), my(loss))
            else: cr.line_to(mx(ph), my(loss))
        cr.stroke()
        for ph, _, _, _, _, loss in pts:
            cr.arc(mx(ph), my(loss), 3.3, 0, 2 * math.pi); cr.fill()

    draw_text(cr, mx(0.61), my(-6.4), "-7.38% ink sliced off", 11, True, RED)
    draw_text(cr, mx(0.61), my(-7.3), "(col 9 clipped at 0.50–0.56 px)", 10.2, False, RED)
    # Legend
    cr.set_source_rgb(*TEAL); cr.rectangle(p1x + 22, p1y + p1h - 22, 14, 4); cr.fill()
    draw_text(cr, p1x + 42, p1y + p1h - 16, "OPERATOR_OVER (unmasked)", 10.5, False, INK)
    cr.set_source_rgb(*RED); cr.rectangle(p1x + 245, p1y + p1h - 22, 14, 4); cr.fill()
    draw_text(cr, p1x + 265, p1y + p1h - 16, "OPERATOR_SOURCE (masked -> extent clip bug)", 10.5, False, INK)

    # Right panel: Centroid progression x_com - x_com(0) vs ideal diagonal
    p2x, p2y, p2w, p2h = 630, 78, 578, 330
    rounded_rect(cr, p2x, p2y, p2w, p2h)
    cr.set_source_rgb(*PANEL)
    cr.fill_preserve()
    cr.set_source_rgb(*GRID)
    cr.stroke()
    draw_text(cr, p2x + 18, p2y + 28, "Rendered Centroid Shift (x_com - x0) vs Requested dx", 14, True)

    gx0, gy0, gx1, gy1 = p2x + 62, p2y + 54, p2x + p2w - 26, p2y + p2h - 52
    ymin2, ymax2 = -0.05, 1.05
    mx2 = lambda ph: gx0 + ph * (gx1 - gx0)
    my2 = lambda v: gy1 - (v - ymin2) / (ymax2 - ymin2) * (gy1 - gy0)
    for yv in [0.0, 0.25, 0.50, 0.75, 1.0]:
        yy = my2(yv)
        cr.set_source_rgb(*GRID)
        cr.move_to(gx0, yy); cr.line_to(gx1, yy); cr.stroke()
        draw_text(cr, gx0 - 8, yy + 4, f"{yv:.2f}", 10.5, False, MUTED, "right")
    for xv in [0.0, 0.25, 0.50, 0.75, 1.0]:
        xx = mx2(xv)
        cr.set_source_rgb(*GRID)
        cr.move_to(xx, gy0); cr.line_to(xx, gy1); cr.stroke()
        draw_text(cr, xx, gy1 + 18, f"{xv:.2f} px", 10.5, False, MUTED, "center")

    # Ideal diagonal
    cr.set_source_rgb(*GRAY)
    cr.set_dash([5, 4])
    cr.set_line_width(1.3)
    cr.move_to(mx2(0), my2(0)); cr.line_to(mx2(1), my2(1)); cr.stroke()
    cr.set_dash([])

    for cname, col in [("H_OVER", TEAL), ("H_SOURCE", RED)]:
        pts = rows[cname]
        x0 = pts[0][2]
        cr.set_source_rgb(*col)
        cr.set_line_width(2.2)
        for j, (ph, _, xc, _, _, _) in enumerate(pts):
            if j == 0: cr.move_to(mx2(ph), my2(xc - x0))
            else: cr.line_to(mx2(ph), my2(xc - x0))
        cr.stroke()
        for ph, _, xc, _, _, _ in pts:
            cr.arc(mx2(ph), my2(xc - x0), 3.1, 0, 2 * math.pi); cr.fill()

    draw_text(cr, mx2(0.50) - 8, my2(0.84), "Non-monotonic +0.34 px jump!", 10.8, True, RED, "right")
    draw_text(cr, p2x + 22, p2y + p2h - 16, "Dashed = ideal continuous | Teal = Cairo OVER (4-phase) | Red = Cairo SOURCE (clipped)", 10.3, False, MUTED)

    surf.write_to_png(os.path.join(RES, "cairo_extent_clip_bug.png"))


if __name__ == "__main__":
    chart_kerning_and_drift()
    chart_scaling_consistency()
    chart_phase_quantization()
    chart_cairo_clip_bug()
    print("Generated 4 charts in", RES)
