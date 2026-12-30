#!/usr/bin/env python3
"""
Analyze Qt 6.12.1 Widgets + Quick empirical probe outputs, compute exact
pixel diffs vs stock FreeType via pycairo, enrich CSVs, and render a
4-panel publication-grade comparison chart (`results/qt6_gamma_comparison.png`).
"""

import csv
import math
import os
import cairo

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BUILD = os.path.join(ROOT, ".build")
RES = os.path.join(ROOT, "results")


def png_diff(path_a, path_b):
    """Return (mean_abs_rgb_diff, max_abs_rgb_diff, changed_pixels) for two PNGs."""
    if not (os.path.exists(path_a) and os.path.exists(path_b)):
        return (-1.0, -1, -1)
    sa = cairo.ImageSurface.create_from_png(path_a)
    sb = cairo.ImageSurface.create_from_png(path_b)
    if sa.get_width() != sb.get_width() or sa.get_height() != sb.get_height():
        return (-1.0, -1, -1)
    da = memoryview(sa.get_data())
    db = memoryview(sb.get_data())
    n_bytes = len(da)
    total_abs = 0
    max_abs = 0
    changed_px = 0
    # ARGB32 little-endian: B, G, R, A
    for i in range(0, n_bytes, 4):
        d0 = abs(da[i] - db[i])
        d1 = abs(da[i + 1] - db[i + 1])
        d2 = abs(da[i + 2] - db[i + 2])
        if d0 or d1 or d2:
            changed_px += 1
            m = d0 if d0 >= d1 and d0 >= d2 else (d1 if d1 >= d2 else d2)
            if m > max_abs:
                max_abs = m
            total_abs += d0 + d1 + d2
    n_px = n_bytes // 4
    mean_abs = total_abs / (3.0 * n_px) if n_px else 0.0
    return (mean_abs, max_abs, changed_px)


def enrich_widgets():
    raw_path = os.path.join(BUILD, "qt6_widgets_raw.csv")
    out_path = os.path.join(RES, "qt6_widgets_gamma.csv")
    dumps = os.path.join(BUILD, "dumps_widgets")

    with open(raw_path, newline="") as f:
        rows = list(csv.DictReader(f))

    # Index BoW and WoB for ratio computation
    by_key = {}
    for r in rows:
        k = (r["ft_mode"], r["mask_mode"], r["font_id"], r["px_size"], r["hint_mode"], r["color_pair"])
        by_key[k] = r

    out_fields = list(rows[0].keys()) + [
        "bow_wob_srgb_ratio",
        "bow_wob_phys_ratio",
        "sim_g17_bow_wob_phys_ratio",
        "mean_abs_diff_vs_stock",
        "max_abs_diff_vs_stock",
        "changed_px_vs_stock",
    ]

    enriched = []
    for r in rows:
        nr = dict(r)
        k_bow = (r["ft_mode"], r["mask_mode"], r["font_id"], r["px_size"], r["hint_mode"], "BoW")
        k_wob = (r["ft_mode"], r["mask_mode"], r["font_id"], r["px_size"], r["hint_mode"], "WoB")
        bow = by_key.get(k_bow)
        wob = by_key.get(k_wob)
        if bow and wob and float(wob["srgb_ink"]) > 0 and float(wob["phys_ink"]) > 0:
            nr["bow_wob_srgb_ratio"] = f"{float(bow['srgb_ink']) / float(wob['srgb_ink']):.4f}"
            nr["bow_wob_phys_ratio"] = f"{float(bow['phys_ink']) / float(wob['phys_ink']):.4f}"
            if float(bow["sim_g17_phys_ink"]) > 0 and float(wob["sim_g17_phys_ink"]) > 0:
                nr["sim_g17_bow_wob_phys_ratio"] = f"{float(bow['sim_g17_phys_ink']) / float(wob['sim_g17_phys_ink']):.4f}"
            else:
                nr["sim_g17_bow_wob_phys_ratio"] = "-1.0000"
        else:
            nr["bow_wob_srgb_ratio"] = "-1.0000"
            nr["bow_wob_phys_ratio"] = "-1.0000"
            nr["sim_g17_bow_wob_phys_ratio"] = "-1.0000"

        if r["ft_mode"] == "stock":
            nr["mean_abs_diff_vs_stock"] = "0.0000"
            nr["max_abs_diff_vs_stock"] = "0"
            nr["changed_px_vs_stock"] = "0"
        else:
            p_cur = os.path.join(
                dumps,
                f"{r['ft_mode']}_{r['mask_mode']}_{r['font_id']}_{r['px_size']}px_{r['hint_mode']}_{r['color_pair']}.png",
            )
            p_stk = os.path.join(
                dumps,
                f"stock_{r['mask_mode']}_{r['font_id']}_{r['px_size']}px_{r['hint_mode']}_{r['color_pair']}.png",
            )
            md, mx, cp = png_diff(p_cur, p_stk)
            nr["mean_abs_diff_vs_stock"] = f"{md:.4f}"
            nr["max_abs_diff_vs_stock"] = str(mx)
            nr["changed_px_vs_stock"] = str(cp)

        enriched.append(nr)

    with open(out_path, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=out_fields)
        w.writeheader()
        w.writerows(enriched)

    return enriched


def enrich_quick():
    raw_path = os.path.join(BUILD, "qt6_quick_raw.csv")
    out_path = os.path.join(RES, "qt6_quick_gamma.csv")
    dumps = os.path.join(BUILD, "dumps_quick")

    with open(raw_path, newline="") as f:
        rows = list(csv.DictReader(f))

    by_key = {}
    for r in rows:
        k = (r["ft_mode"], r["render_type"], r["font_id"], r["px_size"], r["color_pair"])
        by_key[k] = r

    out_fields = list(rows[0].keys()) + [
        "bow_wob_srgb_ratio",
        "bow_wob_phys_ratio",
        "mean_abs_diff_vs_stock",
        "max_abs_diff_vs_stock",
        "changed_px_vs_stock",
    ]

    enriched = []
    for r in rows:
        nr = dict(r)
        k_bow = (r["ft_mode"], r["render_type"], r["font_id"], r["px_size"], "BoW")
        k_wob = (r["ft_mode"], r["render_type"], r["font_id"], r["px_size"], "WoB")
        bow = by_key.get(k_bow)
        wob = by_key.get(k_wob)
        if bow and wob and float(wob["srgb_ink"]) > 0 and float(wob["phys_ink"]) > 0:
            nr["bow_wob_srgb_ratio"] = f"{float(bow['srgb_ink']) / float(wob['srgb_ink']):.4f}"
            nr["bow_wob_phys_ratio"] = f"{float(bow['phys_ink']) / float(wob['phys_ink']):.4f}"
        else:
            nr["bow_wob_srgb_ratio"] = "-1.0000"
            nr["bow_wob_phys_ratio"] = "-1.0000"

        if r["ft_mode"] == "stock":
            nr["mean_abs_diff_vs_stock"] = "0.0000"
            nr["max_abs_diff_vs_stock"] = "0"
            nr["changed_px_vs_stock"] = "0"
        else:
            p_cur = os.path.join(
                dumps,
                f"{r['ft_mode']}_{r['render_type']}_{r['font_id']}_{r['px_size']}px_{r['color_pair']}.png",
            )
            p_stk = os.path.join(
                dumps,
                f"stock_{r['render_type']}_{r['font_id']}_{r['px_size']}px_{r['color_pair']}.png",
            )
            md, mx, cp = png_diff(p_cur, p_stk)
            nr["mean_abs_diff_vs_stock"] = f"{md:.4f}"
            nr["max_abs_diff_vs_stock"] = str(mx)
            nr["changed_px_vs_stock"] = str(cp)

        enriched.append(nr)

    with open(out_path, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=out_fields)
        w.writeheader()
        w.writerows(enriched)

    return enriched


def draw_text(ctx, x, y, text, size=12, bold=False, color=(0.12, 0.14, 0.18), align="left"):
    ctx.select_font_face(
        "Inter",
        cairo.FONT_SLANT_NORMAL,
        cairo.FONT_WEIGHT_BOLD if bold else cairo.FONT_WEIGHT_NORMAL,
    )
    ctx.set_font_size(size)
    ctx.set_source_rgb(*color)
    ext = ctx.text_extents(text)
    if align == "center":
        x -= ext.width / 2.0 + ext.x_bearing
    elif align == "right":
        x -= ext.width + ext.x_bearing
    ctx.move_to(x, y)
    ctx.show_text(text)


def rounded_rect(ctx, x, y, w, h, r=8):
    ctx.new_sub_path()
    ctx.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    ctx.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    ctx.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    ctx.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    ctx.close_path()


def draw_chart(w_rows, q_rows):
    W, H = 1520, 1020
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    ctx = cairo.Context(surf)

    # Background
    ctx.set_source_rgb(0.975, 0.98, 0.99)
    ctx.rectangle(0, 0, W, H)
    ctx.fill()

    # Title banner
    draw_text(
        ctx, 40, 44,
        "Qt 6.12.1 Gamma-Corrected Text Compositing & Clearstem Compatibility",
        size=22, bold=True, color=(0.08, 0.11, 0.17),
    )
    draw_text(
        ctx, 40, 68,
        "Empirical measurements at 15 px (Hamburgefonstiv 0123456789 ...) | Platform FontSmoothingGamma = 1.7 (Wayland, XCB, Offscreen)",
        size=13, bold=False, color=(0.35, 0.40, 0.48),
    )

    # Color palette
    C_STOCK = (0.48, 0.55, 0.65)     # Slate
    C_UNPATCH = (0.86, 0.28, 0.25)   # Coral/Red (gap!)
    C_PATCH = (0.14, 0.60, 0.42)     # Emerald (fixed / CFF parity)
    C_CFF = (0.18, 0.45, 0.78)       # Blue (CFF already gamma-corrected)
    C_AMBER = (0.88, 0.58, 0.12)     # Amber
    C_TEXT = (0.12, 0.15, 0.20)
    C_MUTED = (0.42, 0.47, 0.55)
    C_GRID = (0.88, 0.90, 0.93)

    # Helper lookup
    w_idx = {
        (r["ft_mode"], r["mask_mode"], r["font_id"], int(r["px_size"]), r["hint_mode"], r["color_pair"]): r
        for r in w_rows
    }
    q_idx = {
        (r["ft_mode"], r["render_type"], r["font_id"], int(r["px_size"]), r["color_pair"]): r
        for r in q_rows
    }

    fonts = [
        ("InterVariable", "InterVariable\n(TrueType)"),
        ("IBMPlexSans", "IBMPlexSans\n(TrueType)"),
        ("SourceSerif4", "SourceSerif4\n(CFF/OTF)"),
        ("GeistMono", "GeistMono\n(CFF/OTF)"),
    ]

    def draw_panel_box(x, y, w, h, title, subtitle):
        rounded_rect(ctx, x, y, w, h, 10)
        ctx.set_source_rgb(1.0, 1.0, 1.0)
        ctx.fill_preserve()
        ctx.set_source_rgb(0.84, 0.87, 0.91)
        ctx.set_line_width(1.2)
        ctx.stroke()
        draw_text(ctx, x + 20, y + 30, title, size=15, bold=True, color=C_TEXT)
        draw_text(ctx, x + 20, y + 48, subtitle, size=11.5, bold=False, color=C_MUTED)

    # =========================================================================
    # PANEL A: BoW / WoB Physical Luminance Ink Asymmetry (Qt Widgets A8, 15px)
    # =========================================================================
    px_a, py_a, pw_a, ph_a = 36, 90, 710, 425
    draw_panel_box(
        px_a, py_a, pw_a, ph_a,
        "A. Qt Widgets (QPainter A8): BoW / WoB Physical Weight Ratio",
        "Lower is more balanced (1.00 = ideal physical parity; CFF gets gamma=1.7, TrueType gets gamma=1.0)",
    )

    gx, gy, gw, gh = px_a + 64, py_a + 92, pw_a - 126, ph_a - 165
    y_max = 2.4
    # Grid lines
    for yv in [0.0, 0.5, 1.0, 1.5, 2.0]:
        yy = gy + gh * (1.0 - yv / y_max)
        ctx.set_source_rgb(*(C_PATCH if yv == 1.0 else C_GRID))
        ctx.set_line_width(1.5 if yv == 1.0 else 0.9)
        if yv == 1.0:
            ctx.set_dash([5, 4])
        ctx.move_to(gx, yy)
        ctx.line_to(gx + gw, yy)
        ctx.stroke()
        ctx.set_dash([])
        draw_text(ctx, gx - 10, yy + 4, f"{yv:.1f}x", size=10.5, color=C_MUTED, align="right")

    draw_text(ctx, gx + gw + 6, gy + gh * (1.0 - 1.0 / y_max) + 3, "Ideal\n1.0x".replace("\n", " "), size=9.5, bold=True, color=C_PATCH, align="left")

    # Legend for Panel A
    leg_a = [
        ("Stock FT (unpatched Qt6)", C_STOCK),
        ("Clearstem FT (unpatched Qt6)", C_UNPATCH),
        ("Clearstem FT + Qt6 γ=1.7 patch (or native CFF)", C_PATCH),
    ]
    lx = gx
    for lbl, col in leg_a:
        ctx.set_source_rgb(*col)
        ctx.rectangle(lx, py_a + 64, 11, 11)
        ctx.fill()
        draw_text(ctx, lx + 16, py_a + 74, lbl, size=10.5, color=C_TEXT)
        lx += 165 if "Stock" in lbl else (180 if "unpatched" in lbl else 220)

    group_w = gw / len(fonts)
    bar_w = 34
    for i, (fid, flbl) in enumerate(fonts):
        cx = gx + group_w * (i + 0.5)
        r_stk = w_idx[("stock", "A8", fid, 15, "HintNone", "BoW")]
        r_clr = w_idx[("clearstem", "A8", fid, 15, "HintNone", "BoW")]
        v_stk = float(r_stk["bow_wob_phys_ratio"])
        v_clr = float(r_clr["bow_wob_phys_ratio"])
        is_tt = r_clr["ft_format"] == "TrueType"
        v_pat = float(r_clr["sim_g17_bow_wob_phys_ratio"]) if is_tt else v_clr

        bars = [
            (v_stk, C_STOCK, f"{v_stk:.2f}x"),
            (v_clr, C_UNPATCH if is_tt else C_CFF, f"{v_clr:.2f}x"),
            (v_pat, C_PATCH, f"{v_pat:.2f}x"),
        ]
        for j, (val, col, txt) in enumerate(bars):
            bx = cx + (j - 1) * (bar_w + 6) - bar_w / 2.0
            bh = gh * min(val, y_max) / y_max
            by = gy + gh - bh
            ctx.set_source_rgb(*col)
            rounded_rect(ctx, bx, by, bar_w, bh, 3)
            ctx.fill()
            draw_text(ctx, bx + bar_w / 2.0, by - 5, txt, size=9.8, bold=(j == 1 and is_tt), color=col if j > 0 else C_MUTED, align="center")

        lines = flbl.split("\n")
        draw_text(ctx, cx, gy + gh + 18, lines[0], size=11, bold=True, color=C_TEXT, align="center")
        draw_text(ctx, cx, gy + gh + 32, lines[1], size=10, color=C_MUTED, align="center")
        tag = "expectsGamma=0" if is_tt else "expectsGamma=1"
        draw_text(ctx, cx, gy + gh + 47, tag, size=9.5, bold=True, color=C_UNPATCH if is_tt else C_CFF, align="center")

    # =========================================================================
    # PANEL B: Physical Ink Coverage (BoW vs WoB) — InterVariable & SourceSerif4
    # =========================================================================
    px_b, py_b, pw_b, ph_b = 774, 90, 710, 425
    draw_panel_box(
        px_b, py_b, pw_b, ph_b,
        "B. Qt Widgets (QPainter A8, 15 px): Physical Display Ink (BoW vs WoB)",
        "Unpatched Qt6 bloats Clearstem TrueType BoW (+17% phys / +20-23% sRGB); γ=1.7 balances BoW & lifts WoB",
    )

    gx, gy, gw, gh = px_b + 64, py_b + 92, pw_b - 94, ph_b - 165
    y_max_b = 2000.0
    for yv in [0, 500, 1000, 1500, 2000]:
        yy = gy + gh * (1.0 - yv / y_max_b)
        ctx.set_source_rgb(*C_GRID)
        ctx.set_line_width(0.9)
        ctx.move_to(gx, yy)
        ctx.line_to(gx + gw, yy)
        ctx.stroke()
        draw_text(ctx, gx - 10, yy + 4, f"{yv}", size=10.5, color=C_MUTED, align="right")

    # Legend for Panel B
    leg_b = [
        ("BoW (#000 on #FFF) physical ink", (0.16, 0.22, 0.34)),
        ("WoB (#FFF on #000) physical ink", (0.28, 0.65, 0.84)),
    ]
    lx = gx
    for lbl, col in leg_b:
        ctx.set_source_rgb(*col)
        ctx.rectangle(lx, py_b + 64, 11, 11)
        ctx.fill()
        draw_text(ctx, lx + 16, py_b + 74, lbl, size=10.5, color=C_TEXT)
        lx += 240

    cases_b = [
        ("Inter TT\nStock", "stock", "InterVariable", False),
        ("Inter TT\nClearstem\n(unpatched)", "clearstem", "InterVariable", False),
        ("Inter TT\nClearstem\n+ Qt6 γ=1.7", "clearstem", "InterVariable", True),
        ("Plex TT\nClearstem\n(unpatched)", "clearstem", "IBMPlexSans", False),
        ("Plex TT\nClearstem\n+ Qt6 γ=1.7", "clearstem", "IBMPlexSans", True),
        ("Serif CFF\nNative Qt6\n(γ=1.7 on)", "clearstem", "SourceSerif4", False),
    ]
    gw_b = gw / len(cases_b)
    bw_b = 28
    for i, (lbl, ftm, fid, use_sim) in enumerate(cases_b):
        cx = gx + gw_b * (i + 0.5)
        r_bow = w_idx[(ftm, "A8", fid, 15, "HintNone", "BoW")]
        r_wob = w_idx[(ftm, "A8", fid, 15, "HintNone", "WoB")]
        v_bow = float(r_bow["sim_g17_phys_ink"]) if use_sim else float(r_bow["phys_ink"])
        v_wob = float(r_wob["sim_g17_phys_ink"]) if use_sim else float(r_wob["phys_ink"])

        for j, (val, col) in enumerate([(v_bow, (0.16, 0.22, 0.34)), (v_wob, (0.28, 0.65, 0.84))]):
            bx = cx + (j - 0.5) * (bw_b + 4) - bw_b / 2.0
            bh = gh * min(val, y_max_b) / y_max_b
            by = gy + gh - bh
            ctx.set_source_rgb(*col)
            rounded_rect(ctx, bx, by, bw_b, bh, 3)
            ctx.fill()
            draw_text(ctx, bx + bw_b / 2.0, by - 5, f"{int(round(val))}", size=9.2, color=col, align="center")

        for li, line in enumerate(lbl.split("\n")):
            col = C_UNPATCH if "unpatched" in line else (C_PATCH if "γ=1.7" in line else C_TEXT)
            draw_text(ctx, cx, gy + gh + 16 + li * 13, line, size=9.8, bold=(li == 0), color=col, align="center")

    # =========================================================================
    # PANEL C: Hinting Style × FreeType Driver Routing (InterVariable 15px A8)
    # =========================================================================
    px_c, py_c, pw_c, ph_c = 36, 535, 710, 445
    draw_panel_box(
        px_c, py_c, pw_c, ph_c,
        "C. TrueType Hinting Style × FreeType Driver Routing (15 px A8)",
        "HintNone uses truetype; HintLight uses autofitter; HintFull uses truetype ONLY if font has bytecode (Plex vs Inter)",
    )

    gx, gy, gw, gh = px_c + 64, py_c + 96, pw_c - 94, ph_c - 175
    y_max_c = 1600.0
    for yv in [0, 400, 800, 1200, 1600]:
        yy = gy + gh * (1.0 - yv / y_max_c)
        ctx.set_source_rgb(*C_GRID)
        ctx.set_line_width(0.9)
        ctx.move_to(gx, yy)
        ctx.line_to(gx + gw, yy)
        ctx.stroke()
        draw_text(ctx, gx - 10, yy + 4, f"{yv}", size=10.5, color=C_MUTED, align="right")

    leg_c = [
        ("Stock FT (all off)", C_STOCK),
        ("Clearstem (tt:nsd=0, af:nsd=1)", C_AMBER),
        ("Clearstem + AF (tt:nsd=0, af:nsd=0)", C_PATCH),
    ]
    lx = gx
    for lbl, col in leg_c:
        ctx.set_source_rgb(*col)
        ctx.rectangle(lx, py_c + 66, 11, 11)
        ctx.fill()
        draw_text(ctx, lx + 16, py_c + 76, lbl, size=10.5, color=C_TEXT)
        lx += 165 if "Stock" in lbl else 205

    hints = [
        ("InterVariable", "HintNone", "Inter: HintNone", "NO_HINTING\n→ truetype"),
        ("InterVariable", "HintLight", "Inter: HintLight", "TARGET_LIGHT\n→ autofitter!"),
        ("InterVariable", "HintFull", "Inter: HintFull", "no bytecode\n→ norm autofit"),
        ("IBMPlexSans", "HintFull", "Plex: HintFull", "has bytecode\n→ truetype"),
    ]
    gw_c = gw / len(hints)
    bw_c = 30
    for i, (fid, hid, htitle, hdesc) in enumerate(hints):
        cx = gx + gw_c * (i + 0.5)
        r_stk = w_idx[("stock", "A8", fid, 15, hid, "BoW")]
        r_clr = w_idx[("clearstem", "A8", fid, 15, hid, "BoW")]
        r_af = w_idx[("clearstem_af", "A8", fid, 15, hid, "BoW")]
        vals = [
            (float(r_stk["raw_cov_sum"]), C_STOCK),
            (float(r_clr["raw_cov_sum"]), C_AMBER),
            (float(r_af["raw_cov_sum"]), C_PATCH),
        ]
        base_cov = vals[0][0]
        for j, (v, col) in enumerate(vals):
            bx = cx + (j - 1) * (bw_c + 5) - bw_c / 2.0
            bh = gh * min(v, y_max_c) / y_max_c
            by = gy + gh - bh
            ctx.set_source_rgb(*col)
            rounded_rect(ctx, bx, by, bw_c, bh, 3)
            ctx.fill()
            pct = (v - base_cov) / base_cov * 100.0 if base_cov > 0 else 0.0
            txt = f"{int(round(v))}" if j == 0 else f"{pct:+.1f}%"
            draw_text(ctx, bx + bw_c / 2.0, by - 5, txt, size=8.6, bold=(abs(pct) > 1.0), color=col if j > 0 else C_MUTED, align="center")

        draw_text(ctx, cx, gy + gh + 18, htitle, size=10.8, bold=True, color=C_TEXT, align="center")
        for li, line in enumerate(hdesc.split("\n")):
            draw_text(ctx, cx, gy + gh + 32 + li * 13, line, size=9.5, color=C_UNPATCH if "autofit" in line else C_MUTED, align="center")

    draw_text(ctx, gx, py_c + ph_c - 12, "Y-axis: raw FreeType glyph coverage sum (independent of blending gamma)", size=10, color=C_MUTED)

    # =========================================================================
    # PANEL D: Qt Quick (QQuickText) QtRendering (SDF) vs NativeRendering (15px)
    # =========================================================================
    px_d, py_d, pw_d, ph_d = 774, 535, 710, 445
    draw_panel_box(
        px_d, py_d, pw_d, ph_d,
        "D. Qt Quick (QQuickText, 15 px): SDF vs NativeRendering under Clearstem",
        "QtRendering (SDF) bypasses Clearstem completely (0.0% Δ); NativeRendering gets darkening but NO gamma",
    )

    gx, gy, gw, gh = px_d + 64, py_d + 96, pw_d - 94, ph_d - 175
    y_max_d = 28.0
    for yv in [0, 5, 10, 15, 20, 25]:
        yy = gy + gh * (1.0 - yv / y_max_d)
        ctx.set_source_rgb(*C_GRID)
        ctx.set_line_width(0.9)
        ctx.move_to(gx, yy)
        ctx.line_to(gx + gw, yy)
        ctx.stroke()
        draw_text(ctx, gx - 10, yy + 4, f"+{yv}%", size=10.5, color=C_MUTED, align="right")

    leg_d = [
        ("Text.QtRendering (SDF) Δ vs Stock", C_STOCK),
        ("Text.NativeRendering (RHI mask) Δ vs Stock", C_UNPATCH),
    ]
    lx = gx
    for lbl, col in leg_d:
        ctx.set_source_rgb(*col)
        ctx.rectangle(lx, py_d + 66, 11, 11)
        ctx.fill()
        draw_text(ctx, lx + 16, py_d + 76, lbl, size=10.5, color=C_TEXT)
        lx += 265

    gw_d = gw / len(fonts)
    bw_d = 40
    for i, (fid, flbl) in enumerate(fonts):
        cx = gx + gw_d * (i + 0.5)
        q_sdf_stk = q_idx[("stock", "QtRendering", fid, 15, "BoW")]
        q_sdf_clr = q_idx[("clearstem", "QtRendering", fid, 15, "BoW")]
        q_nat_stk = q_idx[("stock", "NativeRendering", fid, 15, "BoW")]
        q_nat_clr = q_idx[("clearstem", "NativeRendering", fid, 15, "BoW")]

        d_sdf = (float(q_sdf_clr["srgb_ink"]) - float(q_sdf_stk["srgb_ink"])) / float(q_sdf_stk["srgb_ink"]) * 100.0
        d_nat = (float(q_nat_clr["srgb_ink"]) - float(q_nat_stk["srgb_ink"])) / float(q_nat_stk["srgb_ink"]) * 100.0
        nat_ratio = float(q_nat_clr["bow_wob_phys_ratio"])

        for j, (val, col) in enumerate([(d_sdf, C_STOCK), (d_nat, C_UNPATCH if fid in ("InterVariable", "IBMPlexSans") else C_CFF)]):
            bx = cx + (j - 0.5) * (bw_d + 8) - bw_d / 2.0
            bh = max(3.0, gh * min(max(val, 0.0), y_max_d) / y_max_d)
            by = gy + gh - bh
            ctx.set_source_rgb(*col)
            rounded_rect(ctx, bx, by, bw_d, bh, 3)
            ctx.fill()
            draw_text(ctx, bx + bw_d / 2.0, by - 5, f"{val:+.1f}%", size=10, bold=(abs(val) > 1.0), color=col, align="center")

        lines = flbl.split("\n")
        draw_text(ctx, cx, gy + gh + 18, lines[0], size=11, bold=True, color=C_TEXT, align="center")
        draw_text(ctx, cx, gy + gh + 32, lines[1], size=10, color=C_MUTED, align="center")
        draw_text(ctx, cx, gy + gh + 47, f"Native BoW/WoB: {nat_ratio:.2f}x", size=9.5, bold=True, color=C_UNPATCH, align="center")

    draw_text(ctx, gx, py_d + ph_d - 12, "Note: Qt6 overrides cff:no-stem-darkening=0 at init, so CFF stock==clearstem (0.0% Δ). NativeRendering ignores gamma even for CFF.", size=9.6, color=C_MUTED)

    out_png = os.path.join(RES, "qt6_gamma_comparison.png")
    surf.write_to_png(out_png)
    print(f"Wrote chart: {out_png}")


def print_summary(w_rows, q_rows):
    w_idx = {
        (r["ft_mode"], r["mask_mode"], r["font_id"], int(r["px_size"]), r["hint_mode"], r["color_pair"]): r
        for r in w_rows
    }
    q_idx = {
        (r["ft_mode"], r["render_type"], r["font_id"], int(r["px_size"]), r["color_pair"]): r
        for r in q_rows
    }

    print("\n=== WIDGETS A8 SUMMARY (15px, HintNone) ===")
    print(f"{'Font':<14} {'Fmt':<9} {'Mode':<10} {'ExpG':<5} {'RawCov':>8} {'BoW_sRGB':>9} {'WoB_sRGB':>9} {'BoW_Phys':>9} {'WoB_Phys':>9} {'PhysRatio':>9} {'SimG17_R':>9} {'DiffPx':>7}")
    for fid in ["InterVariable", "IBMPlexSans", "SourceSerif4", "GeistMono"]:
        for ftm in ["stock", "clearstem"]:
            rb = w_idx[(ftm, "A8", fid, 15, "HintNone", "BoW")]
            rw = w_idx[(ftm, "A8", fid, 15, "HintNone", "WoB")]
            print(
                f"{fid:<14} {rb['ft_format']:<9} {ftm:<10} {rb['expects_gamma_a8']:<5} "
                f"{float(rb['raw_cov_sum']):>8.1f} {float(rb['srgb_ink']):>9.1f} {float(rw['srgb_ink']):>9.1f} "
                f"{float(rb['phys_ink']):>9.1f} {float(rw['phys_ink']):>9.1f} {float(rb['bow_wob_phys_ratio']):>8.2f}x "
                f"{float(rb['sim_g17_bow_wob_phys_ratio']):>8.2f}x {rb['changed_px_vs_stock']:>7}"
            )

    print("\n=== WIDGETS A32 (RGB LCD) SUMMARY (15px, HintNone) ===")
    for fid in ["InterVariable", "IBMPlexSans", "SourceSerif4", "GeistMono"]:
        for ftm in ["stock", "clearstem"]:
            rb = w_idx[(ftm, "A32", fid, 15, "HintNone", "BoW")]
            rw = w_idx[(ftm, "A32", fid, 15, "HintNone", "WoB")]
            print(
                f"{fid:<14} {rb['ft_format']:<9} {ftm:<10} expA32={rb['expects_gamma_a32']} chromaPx={rb['chroma_diff_px']:<5} "
                f"BoW_phys={float(rb['phys_ink']):>7.1f} WoB_phys={float(rw['phys_ink']):>7.1f} ratio={float(rb['bow_wob_phys_ratio']):.2f}x "
                f"diffPx={rb['changed_px_vs_stock']}"
            )

    print("\n=== WIDGETS HINTING × DRIVER SUMMARY (InterVariable 15px A8) ===")
    for hid in ["HintNone", "HintLight", "HintFull"]:
        for ftm in ["stock", "clearstem", "clearstem_af"]:
            rb = w_idx[(ftm, "A8", "InterVariable", 15, hid, "BoW")]
            print(
                f"{hid:<10} {ftm:<13} rawCov={float(rb['raw_cov_sum']):>7.1f} BoW_phys={float(rb['phys_ink']):>7.1f} "
                f"diffPx={rb['changed_px_vs_stock']:>5} maxDiff={rb['max_abs_diff_vs_stock']}"
            )

    print("\n=== QT QUICK SUMMARY (15px, BoW vs WoB) ===")
    for fid in ["InterVariable", "IBMPlexSans", "SourceSerif4", "GeistMono"]:
        for rtype in ["QtRendering", "NativeRendering"]:
            rs = q_idx[("stock", rtype, fid, 15, "BoW")]
            rc = q_idx[("clearstem", rtype, fid, 15, "BoW")]
            rcw = q_idx[("clearstem", rtype, fid, 15, "WoB")]
            pct = (float(rc["srgb_ink"]) - float(rs["srgb_ink"])) / float(rs["srgb_ink"]) * 100.0
            print(
                f"{fid:<14} {rtype:<16} stk={float(rs['srgb_ink']):>7.1f} clr={float(rc['srgb_ink']):>7.1f} ({pct:+5.1f}%) "
                f"BoW_phys={float(rc['phys_ink']):>7.1f} WoB_phys={float(rcw['phys_ink']):>7.1f} ratio={float(rc['bow_wob_phys_ratio']):.2f}x "
                f"diffPx={rc['changed_px_vs_stock']} maxDiff={rc['max_abs_diff_vs_stock']}"
            )


if __name__ == "__main__":
    w_rows = enrich_widgets()
    q_rows = enrich_quick()
    print_summary(w_rows, q_rows)
    draw_chart(w_rows, q_rows)
