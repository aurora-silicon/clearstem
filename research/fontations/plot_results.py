#!/usr/bin/env python3
"""
Merge FreeType (corpus_summary.csv) and Skrifa (skrifa_summary.csv) into
combined_comparison.csv and render publication-grade engine_comparison_chart.png
using pycairo.
"""
import argparse
import csv
import statistics
import cairo

MODES_8 = [
    ("ft_native",            "FT Native",          (0.84, 0.22, 0.22)),
    ("ft_autohint",          "FT Autohint",        (0.88, 0.56, 0.10)),
    ("ft_hintless",          "FT Hintless",        (0.56, 0.58, 0.62)),
    ("ft_clearstem",         "FT Clearstem",       (0.10, 0.45, 0.86)),
    ("skrifa_hinted_strong", "Skrifa Strong",      (0.68, 0.14, 0.36)),
    ("skrifa_hinted_smooth", "Skrifa Smooth*",     (0.85, 0.36, 0.14)),
    ("skrifa_hintless",      "Skrifa Hintless",    (0.38, 0.42, 0.48)),
    ("skrifa_clearstem",     "Skrifa Clearstem",   (0.04, 0.62, 0.54)),
]


def load_and_merge(ft_csv, sk_csv, out_combined):
    with open(ft_csv, newline="") as f:
        ft_reader = csv.DictReader(f)
        fieldnames = list(ft_reader.fieldnames)
        ft_rows = []
        for r in ft_reader:
            r2 = dict(r)
            r2["mode"] = "ft_" + r["mode"]
            ft_rows.append(r2)

    with open(sk_csv, newline="") as f:
        sk_rows = list(csv.DictReader(f))

    combined = ft_rows + sk_rows
    with open(out_combined, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=fieldnames)
        w.writeheader()
        w.writerows(combined)
    print(f"Wrote {len(combined)} rows ({len(ft_rows)} FT + {len(sk_rows)} Skrifa) to {out_combined}")
    return combined


def draw_panel_box(cr, x, y, w, h, title, subtitle=""):
    cr.set_source_rgb(0.985, 0.987, 0.992)
    cr.rectangle(x, y, w, h)
    cr.fill()
    cr.set_source_rgb(0.84, 0.86, 0.90)
    cr.set_line_width(1.0)
    cr.rectangle(x, y, w, h)
    cr.stroke()

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(13.0)
    cr.set_source_rgb(0.10, 0.11, 0.14)
    cr.move_to(x + 12, y + 22)
    cr.show_text(title)
    if subtitle:
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.5)
        cr.set_source_rgb(0.38, 0.40, 0.45)
        cr.move_to(x + 12, y + 38)
        cr.show_text(subtitle)


def draw_hbar_panel(cr, x, y, w, h, title, subtitle, values, xmax, fmt, label_right=True, ref_line=None):
    draw_panel_box(cr, x, y, w, h, title, subtitle)
    lx = x + 132
    ly = y + 52
    pw = w - 275
    ph = h - 72
    n = len(values)
    row_h = ph / max(n, 1)

    # Grid lines
    for i in range(5):
        frac = i / 4.0
        gx = lx + frac * pw
        cr.set_source_rgb(0.89, 0.90, 0.93)
        cr.set_line_width(1.0)
        cr.move_to(gx, ly)
        cr.line_to(gx, ly + ph)
        cr.stroke()
        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(9.5)
        cr.set_source_rgb(0.38, 0.40, 0.45)
        tick_val = xmax * frac
        tstr = f"{tick_val:.0f}" if xmax >= 10 else f"{tick_val:.1f}"
        cr.move_to(gx - 8, ly + ph + 13)
        cr.show_text(tstr)

    if ref_line is not None and ref_line <= xmax:
        rx = lx + (ref_line / xmax) * pw
        cr.save()
        cr.set_dash([4.0, 3.0])
        cr.set_source_rgb(0.75, 0.20, 0.22)
        cr.set_line_width(1.2)
        cr.move_to(rx, ly)
        cr.line_to(rx, ly + ph)
        cr.stroke()
        cr.restore()

    for idx, (label, val, color, extra) in enumerate(values):
        by = ly + idx * row_h + row_h * 0.18
        bh = row_h * 0.64
        # Separator between FT and Skrifa
        if idx == 4:
            sep_y = ly + idx * row_h - 1.5
            cr.set_source_rgb(0.76, 0.78, 0.83)
            cr.set_line_width(1.0)
            cr.move_to(x + 12, sep_y)
            cr.line_to(x + w - 12, sep_y)
            cr.stroke()

        cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD if "Clearstem" in label else cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(10.8)
        cr.set_source_rgb(0.14, 0.15, 0.18)
        cr.move_to(x + 12, by + bh * 0.72)
        cr.show_text(label)

        bw = max(1.5, min(val / xmax, 1.0) * pw) if val > 0 else 1.5
        cr.set_source_rgb(*color)
        cr.rectangle(lx, by, bw, bh)
        cr.fill()

        if label_right:
            cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD if "Clearstem" in label else cairo.FONT_WEIGHT_NORMAL)
            cr.set_font_size(10.0)
            cr.set_source_rgb(0.16, 0.17, 0.20)
            txt = fmt.format(val) + (f" {extra}" if extra else "")
            cr.move_to(lx + bw + 6, by + bh * 0.72)
            cr.show_text(txt)


def render_chart(combined, safeguard_csv, out_png):
    by_mode = {}
    for m, _, _ in MODES_8:
        by_mode[m] = [r for r in combined if r["mode"] == m]

    safe_rows = []
    if safeguard_csv:
        with open(safeguard_csv, newline="") as f:
            safe_rows = [r for r in csv.DictReader(f) if r["mode"] == "skrifa_clearstem_safe"]

    W, H = 1480, 860
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    cr = cairo.Context(surf)
    cr.set_source_rgb(1, 1, 1)
    cr.paint()

    # Main title
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(18.0)
    cr.set_source_rgb(0.08, 0.09, 0.12)
    cr.move_to(28, 34)
    cr.show_text("Multi-Engine 69-Face Corpus Benchmark: FreeType 2.15.0 vs Fontations / Skrifa 0.50.0 (+ Zeno)")

    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(11.5)
    cr.set_source_rgb(0.32, 0.34, 0.40)
    cr.move_to(28, 54)
    safe_note = ""
    if safe_rows:
        sc10 = statistics.mean(float(r["counters_preserved_10_pct"]) for r in safe_rows)
        sc12 = statistics.mean(float(r["counters_preserved_12_pct"]) for r in safe_rows)
        sc14 = statistics.mean(float(r["counters_preserved_14_pct"]) for r in safe_rows)
        safe_note = f"  |  Phase 4 Safeguard prototype: {sc10:.1f}%/{sc12:.1f}%/{sc14:.1f}% counters @ 10/12/14ppem"
    cr.show_text(f"Exact shared HarfBuzz glyph IDs across 13 writing systems, 8-32 ppem. *Skrifa Smooth = Skia SkFontationsScalerContext mode.{safe_note}")

    pw, ph = 700, 365
    gap = 24
    x0, y0 = 28, 72

    # Panel A: Individual-Glyph >=10% Cliffs (total across 69 faces) + Faces >=10% avg cliff
    vals_a = []
    for m, lbl, col in MODES_8:
        rs = by_mode[m]
        gtot = sum(int(r["glyph_cliff_count_10pct"]) for r in rs)
        f10 = sum(1 for r in rs if int(r["cliff_count_10pct"]) > 0)
        vals_a.append((lbl, float(gtot), col, f"({f10}/69 faces)"))
    draw_hbar_panel(
        cr, x0, y0, pw, ph,
        "A. Individual-Glyph >=10% Ink Cliffs (8-32 ppem, lower is better)",
        "Total glyph-level >=10% single-ppem jumps across all 69 faces (avg-cliff faces in parentheses)",
        vals_a, 1300.0, "{:.0f}"
    )

    # Panel B: Counter Preservation (@ 10-14 ppem mean across 10, 12, 14)
    vals_b = []
    for m, lbl, col in MODES_8:
        rs = by_mode[m]
        c10 = statistics.mean(float(r["counters_preserved_10_pct"]) for r in rs)
        c12 = statistics.mean(float(r["counters_preserved_12_pct"]) for r in rs)
        c14 = statistics.mean(float(r["counters_preserved_14_pct"]) for r in rs)
        cmean = (c10 + c12 + c14) / 3.0
        vals_b.append((lbl, cmean, col, f"({c10:.0f}/{c12:.0f}/{c14:.0f}%)"))
    draw_hbar_panel(
        cr, x0 + pw + gap, y0, pw, ph,
        "B. Multi-Hole Counter Preservation @ 10/12/14 ppem (higher is better)",
        "Mean % of open connected interior counter components preserved vs hintless baseline",
        vals_b, 100.0, "{:.1f}%"
    )

    # Panel C: Subpixel Contrast-Energy Swing (@ 14 ppem) + Adv Drift
    vals_c = []
    for m, lbl, col in MODES_8:
        rs = by_mode[m]
        sw = statistics.mean(float(r["subpixel_energy_swing_pct"]) for r in rs)
        adv = statistics.mean(float(r["adv_drift_max_pct"]) for r in rs)
        vals_c.append((lbl, sw, col, f"(adv {adv:.2f}%)"))
    draw_hbar_panel(
        cr, x0, y0 + ph + gap, pw, ph,
        "C. Fractional Subpixel Shimmer @ 14 ppem (lower is better)",
        "Mean contrast-energy swing E=sum(a^2)/sum(a) over dx=0..0.75px (max linear adv. drift in parens)",
        vals_c, 10.0, "{:.2f}%"
    )

    # Panel D: Uncached Rasterization Performance (us/glyph @ 14 ppem)
    vals_d = []
    for m, lbl, col in MODES_8:
        rs = by_mode[m]
        us = statistics.mean(float(r["us_per_glyph"]) for r in rs)
        us_tt = statistics.mean(float(r["us_per_glyph"]) for r in rs if r["driver"] == "TrueType")
        us_cff = statistics.mean(float(r["us_per_glyph"]) for r in rs if r["driver"] == "CFF")
        vals_d.append((lbl, us, col, f"(TT {us_tt:.1f} / CFF {us_cff:.1f})"))
    draw_hbar_panel(
        cr, x0 + pw + gap, y0 + ph + gap, pw, ph,
        "D. Uncached Rasterization Latency @ 14 ppem (us/glyph, lower is better)",
        "Mean us/glyph across all 69 faces (TrueType n=51 vs CFF n=18 breakdown in parentheses)",
        vals_d, 7.0, "{:.2f} us"
    )

    # Footer
    cr.select_font_face("sans-serif", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(10.0)
    cr.set_source_rgb(0.42, 0.44, 0.50)
    cr.move_to(28, H - 12)
    cr.show_text("CBox clipping: 0 clips across all 8 modes & 69 faces. Pre-rasterization outline diff (Skrifa vs FT hintless): 0.00000 px max vertex error across 7-font isolation subset.")

    surf.write_to_png(out_png)
    print(f"Chart written to {out_png} ({W}x{H})")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ft-summary", required=True)
    ap.add_argument("--skrifa-summary", required=True)
    ap.add_argument("--safeguard-summary", default="")
    ap.add_argument("--out-combined", required=True)
    ap.add_argument("--out-chart", required=True)
    args = ap.parse_args()

    combined = load_and_merge(args.ft_summary, args.skrifa_summary, args.out_combined)
    render_chart(combined, args.safeguard_summary, args.out_chart)


if __name__ == "__main__":
    main()
