#!/usr/bin/env python3
"""
Generate summary charts from results/corpus_summary.csv using pycairo.
"""
import argparse
import csv
import math
import os
import statistics
import cairo

COLORS = {
    "native":    (0.84, 0.18, 0.20),
    "autohint":  (0.85, 0.55, 0.08),
    "hintless":  (0.48, 0.50, 0.54),
    "clearstem": (0.05, 0.44, 0.88),
}
LABELS = {
    "native":    "Native (FT_LOAD_DEFAULT)",
    "autohint":  "Autohint (LIGHT)",
    "hintless":  "Hintless (NO_HINTING)",
    "clearstem": "Clearstem (NO_HINTING + darken)",
}
MODES = ("native", "autohint", "hintless", "clearstem")


def draw_legend(cr, x0, y0):
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(11.5)
    x = x0
    for m in MODES:
        cr.set_source_rgb(*COLORS[m])
        cr.rectangle(x, y0 - 9, 14, 10)
        cr.fill()
        cr.set_source_rgb(0.15, 0.15, 0.18)
        cr.move_to(x + 20, y0)
        cr.show_text(LABELS[m])
        ext = cr.text_extents(LABELS[m])
        x += ext.x_advance + 42


def draw_cliffs_and_perf(rows, out_png):
    W, H = 1360, 560
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(1, 1, 1)
    cr.paint()

    by_mode = {m: [r for r in rows if r["mode"] == m] for m in MODES}
    n_faces = len(by_mode["native"])
    nat_10 = sum(1 for r in by_mode["native"] if int(r["cliff_count_10pct"]) > 0)
    ah_10 = sum(1 for r in by_mode["autohint"] if int(r["cliff_count_10pct"]) > 0)
    cs_10 = sum(1 for r in by_mode["clearstem"] if int(r["cliff_count_10pct"]) > 0)

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(16.5)
    cr.set_source_rgb(0.08, 0.08, 0.10)
    cr.move_to(40, 32)
    cr.show_text(f"Clearstem {n_faces}-Face Multi-Script Corpus (FreeType 2.15.0) — Size-Step Cliffs & Rasterization Speed")
    draw_legend(cr, 40, 58)

    # ---------------- LEFT PANEL: Top 10 Worst Single-PPEM Cliffs ----------------
    lx, ly, lw, lh = 225, 112, 430, 390
    cr.set_font_size(13.0)
    cr.set_source_rgb(0.10, 0.10, 0.12)
    cr.move_to(40, 92)
    cr.show_text(f"Worst Single-PPEM Norm. Ink Jumps (Faces >=10%: Native {nat_10}/{n_faces}, Autohint {ah_10}/{n_faces}, Clearstem {cs_10}/{n_faces})")

    cr.set_source_rgb(0.99, 0.99, 0.995)
    cr.rectangle(lx, ly, lw, lh)
    cr.fill()

    xmax = 25.0
    for tick in (0, 5, 10, 15, 20, 25):
        tx = lx + (tick / xmax) * lw
        cr.set_source_rgb(0.88, 0.89, 0.91)
        cr.set_line_width(1.0)
        cr.move_to(tx, ly)
        cr.line_to(tx, ly + lh)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.30, 0.30, 0.34)
        cr.move_to(tx - 10, ly + lh + 16)
        cr.show_text(f"{tick}%")

    # Dashed 10% cliff threshold
    t10 = lx + (10.0 / xmax) * lw
    cr.save()
    cr.set_dash([5.0, 4.0])
    cr.set_source_rgb(0.80, 0.20, 0.22)
    cr.set_line_width(1.4)
    cr.move_to(t10, ly)
    cr.line_to(t10, ly + lh)
    cr.stroke()
    cr.restore()

    nat_sorted = sorted(by_mode["native"], key=lambda r: float(r["max_step_pct"]), reverse=True)[:10]
    by_id = {(r["id"], r["mode"]): r for r in rows}

    row_h = lh / 10.0
    for idx, nr in enumerate(nat_sorted):
        ry = ly + idx * row_h + 6
        fid = nr["id"]
        lbl = nr["label"].replace(",Noto Sans Black Black,Regular", " Black").replace(",Noto Sans Medium Medium,Regular", " Medium")
        if len(lbl) > 27:
            lbl = lbl[:26] + "…"
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.15, 0.15, 0.18)
        cr.move_to(38, ry + 18)
        cr.show_text(lbl)

        for bi, m in enumerate(("native", "autohint", "clearstem")):
            val = float(by_id[(fid, m)]["max_step_pct"])
            bw = min(val, xmax) / xmax * lw
            bh = 7.5
            by = ry + bi * 8.5
            cr.set_source_rgb(*COLORS[m])
            cr.rectangle(lx, by, bw, bh)
            cr.fill()
            if m in ("native", "clearstem"):
                cr.set_font_size(9.0)
                cr.set_source_rgb(*COLORS[m])
                cr.move_to(lx + bw + 4, by + 7)
                cr.show_text(f"{val:.1f}%")

    cr.set_source_rgb(0.55, 0.57, 0.60)
    cr.set_line_width(1.2)
    cr.rectangle(lx, ly, lw, lh)
    cr.stroke()
    cr.set_font_size(11.0)
    cr.set_source_rgb(0.25, 0.25, 0.28)
    cr.move_to(lx + lw / 2 - 90, ly + lh + 35)
    cr.show_text("Max single-ppem normalized ink jump (%)")

    # ---------------- RIGHT PANEL: Median Uncached Rasterization Time ----------------
    rx, ry0, rw, rh = 740, 112, 580, 390
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(13.0)
    cr.set_source_rgb(0.10, 0.10, 0.12)
    cr.move_to(rx, 92)
    cr.show_text("Median Uncached Load+Render Time @ 14 ppem (us/glyph — lower is faster)")

    cr.set_source_rgb(0.99, 0.99, 0.995)
    cr.rectangle(rx, ry0, rw, rh)
    cr.fill()

    groups = [
        ("All 69\nFaces", rows),
        ("Hinted TT\n(n=39)", [r for r in rows if r["driver"] == "TrueType" and r["has_bytecode"] == "1"]),
        ("Unhinted TT\n(n=12)", [r for r in rows if r["driver"] == "TrueType" and r["has_bytecode"] == "0"]),
        ("CFF / OTF\n(n=18)", [r for r in rows if r["driver"] == "CFF"]),
        ("Complex\n(n=15)", [r for r in rows if r["script"] in ("arabic", "hebrew", "devanagari", "bengali", "gujarati", "tamil", "thai")]),
    ]
    ymax = 10.0
    for tick in range(0, 11, 2):
        py = ry0 + rh - (tick / ymax) * rh
        cr.set_source_rgb(0.88, 0.89, 0.91)
        cr.set_line_width(1.0)
        cr.move_to(rx, py)
        cr.line_to(rx + rw, py)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.30, 0.30, 0.34)
        cr.move_to(rx - 30, py + 4)
        cr.show_text(f"{tick}us")

    gw = rw / len(groups)
    bw = 20.0
    for gi, (glabel, sub) in enumerate(groups):
        gx = rx + gi * gw + 18
        for mi, m in enumerate(MODES):
            ms = [float(r["us_per_glyph"]) for r in sub if r["mode"] == m]
            val = statistics.median(ms) if ms else 0.0
            bh = min(val, ymax) / ymax * rh
            bx = gx + mi * (bw + 3)
            by = ry0 + rh - bh
            cr.set_source_rgb(*COLORS[m])
            cr.rectangle(bx, by, bw, bh)
            cr.fill()
            if m in ("native", "clearstem"):
                cr.set_font_size(8.8)
                cr.set_source_rgb(*COLORS[m])
                cr.move_to(bx - 1, by - 4)
                cr.show_text(f"{val:.1f}")

        cr.set_font_size(10.5)
        cr.set_source_rgb(0.18, 0.18, 0.22)
        for li, part in enumerate(glabel.split("\n")):
            cr.move_to(gx + 8, ry0 + rh + 16 + li * 13)
            cr.show_text(part)

    cr.set_source_rgb(0.55, 0.57, 0.60)
    cr.set_line_width(1.2)
    cr.rectangle(rx, ry0, rw, rh)
    cr.stroke()

    surf.write_to_png(out_png)


def draw_subpixel_and_counters(rows, out_png):
    W, H = 1360, 520
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(1, 1, 1)
    cr.paint()

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(16.5)
    cr.set_source_rgb(0.08, 0.08, 0.10)
    cr.move_to(40, 32)
    cr.show_text("Fractional Subpixel Contrast Shimmer (14 ppem) & Small-Size Counter Preservation (12 ppem)")
    draw_legend(cr, 40, 58)

    groups = [
        ("All 69\nFaces", rows),
        ("Hinted TT\n(n=39)", [r for r in rows if r["driver"] == "TrueType" and r["has_bytecode"] == "1"]),
        ("Unhinted TT\n(n=12)", [r for r in rows if r["driver"] == "TrueType" and r["has_bytecode"] == "0"]),
        ("CFF / OTF\n(n=18)", [r for r in rows if r["driver"] == "CFF"]),
        ("Complex\n(n=15)", [r for r in rows if r["script"] in ("arabic", "hebrew", "devanagari", "bengali", "gujarati", "tamil", "thai")]),
    ]

    # ---------------- LEFT PANEL: Subpixel Energy Swing % ----------------
    lx, ly, lw, lh = 65, 112, 585, 345
    cr.set_font_size(13.0)
    cr.set_source_rgb(0.10, 0.10, 0.12)
    cr.move_to(lx, 92)
    cr.show_text("Median Subpixel Contrast Swing across dx=0..0.75px (% — lower = less shimmer)")

    cr.set_source_rgb(0.99, 0.99, 0.995)
    cr.rectangle(lx, ly, lw, lh)
    cr.fill()

    ymax = 10.0
    for tick in range(0, 11, 2):
        py = ly + lh - (tick / ymax) * lh
        cr.set_source_rgb(0.88, 0.89, 0.91)
        cr.set_line_width(1.0)
        cr.move_to(lx, py)
        cr.line_to(lx + lw, py)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.30, 0.30, 0.34)
        cr.move_to(lx - 32, py + 4)
        cr.show_text(f"{tick}%")

    gw = lw / len(groups)
    bw = 20.0
    for gi, (glabel, sub) in enumerate(groups):
        gx = lx + gi * gw + 18
        for mi, m in enumerate(MODES):
            ms = [float(r["subpixel_energy_swing_pct"]) for r in sub if r["mode"] == m]
            val = statistics.median(ms) if ms else 0.0
            bh = min(val, ymax) / ymax * lh
            bx = gx + mi * (bw + 3)
            by = ly + lh - bh
            cr.set_source_rgb(*COLORS[m])
            cr.rectangle(bx, by, bw, bh)
            cr.fill()
            if m in ("native", "hintless", "clearstem"):
                cr.set_font_size(8.6)
                cr.set_source_rgb(*COLORS[m])
                cr.move_to(bx - 1, by - 4)
                cr.show_text(f"{val:.1f}")
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.18, 0.18, 0.22)
        for li, part in enumerate(glabel.split("\n")):
            cr.move_to(gx + 8, ly + lh + 16 + li * 13)
            cr.show_text(part)

    cr.set_source_rgb(0.55, 0.57, 0.60)
    cr.set_line_width(1.2)
    cr.rectangle(lx, ly, lw, lh)
    cr.stroke()

    # ---------------- RIGHT PANEL: Counter Preservation @ 12 ppem by Weight & Script ----------------
    rx, ry, rw, rh = 725, 112, 595, 345
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(13.0)
    cr.set_source_rgb(0.10, 0.10, 0.12)
    cr.move_to(rx, 92)
    cr.show_text("Mean Open-Counter Preservation @ 12 ppem (% of hintless baseline)")

    cr.set_source_rgb(0.99, 0.99, 0.995)
    cr.rectangle(rx, ry, rw, rh)
    cr.fill()

    cgroups = [
        ("Thin/Light\n(<=300)", [r for r in rows if int(r["weight"]) <= 300]),
        ("Regular\n(400-500)", [r for r in rows if 400 <= int(r["weight"]) <= 500]),
        ("Bold/Black\n(>=600)", [r for r in rows if int(r["weight"]) >= 600]),
        ("Complex\nScripts", [r for r in rows if r["script"] in ("arabic", "hebrew", "devanagari", "bengali", "gujarati", "tamil", "thai")]),
        ("CJK\n(n=8)", [r for r in rows if r["script"] == "cjk"]),
    ]

    ymin, ymax = 80.0, 102.0
    for tick in (80, 85, 90, 95, 100):
        py = ry + rh - ((tick - ymin) / (ymax - ymin)) * rh
        cr.set_source_rgb(0.88, 0.89, 0.91)
        cr.set_line_width(1.0)
        cr.move_to(rx, py)
        cr.line_to(rx + rw, py)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.30, 0.30, 0.34)
        cr.move_to(rx - 38, py + 4)
        cr.show_text(f"{tick}%")

    gw = rw / len(cgroups)
    bw = 20.0
    for gi, (glabel, sub) in enumerate(cgroups):
        gx = rx + gi * gw + 18
        for mi, m in enumerate(MODES):
            ms = [float(r["counters_preserved_12_pct"]) for r in sub if r["mode"] == m]
            val = statistics.mean(ms) if ms else 100.0
            clamped = max(ymin, min(ymax, val))
            bh = ((clamped - ymin) / (ymax - ymin)) * rh
            bx = gx + mi * (bw + 3)
            by = ry + rh - bh
            cr.set_source_rgb(*COLORS[m])
            cr.rectangle(bx, by, bw, bh)
            cr.fill()
            if m in ("native", "clearstem"):
                cr.set_font_size(8.4)
                cr.set_source_rgb(*COLORS[m])
                cr.move_to(bx - 3, by - 4)
                cr.show_text(f"{val:.1f}")
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.18, 0.18, 0.22)
        for li, part in enumerate(glabel.split("\n")):
            cr.move_to(gx + 6, ry + rh + 16 + li * 13)
            cr.show_text(part)

    cr.set_source_rgb(0.55, 0.57, 0.60)
    cr.set_line_width(1.2)
    cr.rectangle(rx, ry, rw, rh)
    cr.stroke()

    surf.write_to_png(out_png)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--summary", required=True)
    ap.add_argument("--out-dir", required=True)
    args = ap.parse_args()

    rows = list(csv.DictReader(open(args.summary)))
    os.makedirs(args.out_dir, exist_ok=True)
    draw_cliffs_and_perf(rows, os.path.join(args.out_dir, "corpus_cliffs_and_perf.png"))
    draw_subpixel_and_counters(rows, os.path.join(args.out_dir, "corpus_subpixel_and_counters.png"))
    print("Wrote corpus_cliffs_and_perf.png and corpus_subpixel_and_counters.png")


if __name__ == "__main__":
    main()
