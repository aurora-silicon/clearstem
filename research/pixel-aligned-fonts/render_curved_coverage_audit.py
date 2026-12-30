#!/usr/bin/env python3
"""
render_curved_coverage_audit.py

Generates results/unbroken_curved_coverage_audit.png from
results/curved_audit_buffers.json and results/curved_glyph_coverage_audit.csv.

Visually proves on Unbroken-Regular.ttf @ 10 ppem (both BoW and WoB):
  - Straight-stem 'H' (binary 0/255) is untouched by coverage correction alone,
    but bleeds under outline darkening.
  - Curved antialiased glyphs ('o', 'e', 's', 'g', '0') are altered on EVERY
    antialiased pixel by coverage correction EVEN WHEN outline darkening is OFF.
  - Disabling antialiasing (mono_aa_off) destroys curved bowls completely.
"""

import csv
import json
from pathlib import Path
import cairo

BASE_DIR = Path(__file__).resolve().parent
BUFFERS_JSON = BASE_DIR / "results/curved_audit_buffers.json"
AUDIT_CSV = BASE_DIR / "results/curved_glyph_coverage_audit.csv"
OUT_PNG = BASE_DIR / "results/unbroken_curved_coverage_audit.png"

GLYPHS = ["H", "o", "e", "s", "g", "0"]
ZOOM = 13

ROWS_SPEC = [
    ("ref_off_off",                      "(OFF, OFF) Reference",          "Designer-intended grayscale AA", (0.12, 0.50, 0.25)),
    ("darken_only",                      "(ON,  OFF) Darken Only",        "FT stem darkening alone",        (0.78, 0.20, 0.16)),
    ("cov_only_srgb_linear",             "(OFF, ON)  Cov: sRGB Linear",   "IEC 61966-2-1 (~2.2), c=0",      (0.75, 0.42, 0.05)),
    ("cov_only_clearstem_oled_145_090",  "(OFF, ON)  Cov: Clearstem OLED","Cairo/GTK4 perceptual 1.45/0.90", (0.65, 0.25, 0.65)),
    ("cov_only_qt6_g17",                 "(OFF, ON)  Cov: Qt6 g=1.7",     "Qt6 FontSmoothingGamma=1.7",     (0.15, 0.42, 0.72)),
    ("full_on_on_clearstem_oled_145_090","(ON,  ON)  Full Clearstem",     "FT darken + OLED 1.45/0.90",     (0.68, 0.12, 0.12)),
    ("mono_aa_off",                      "(AA=OFF)   Monochrome",         "FT_RENDER_MODE_MONO (1-bit)",    (0.40, 0.42, 0.48)),
]


def draw_text(ctx, x, y, text, size=13, bold=False, color=(0.12, 0.13, 0.16), mono=False):
    ctx.save()
    family = "DejaVu Sans Mono" if mono else "DejaVu Sans"
    weight = cairo.FONT_WEIGHT_BOLD if bold else cairo.FONT_WEIGHT_NORMAL
    ctx.select_font_face(family, cairo.FONT_SLANT_NORMAL, weight)
    ctx.set_font_size(size)
    ctx.set_source_rgb(*color)
    ctx.move_to(x, y)
    ctx.show_text(text)
    ctx.restore()


def load_curved_aggregates():
    agg = {}
    with open(AUDIT_CSV, encoding="utf-8") as f:
        for r in csv.DictReader(f):
            if r["ppem"] != "10" or r["group"] != "curved":
                continue
            key = (r["polarity"], r["mode"])
            e = agg.setdefault(key, {"chg": 0, "bld": 0, "max_d": 0, "ref_m": 0.0, "test_m": 0.0})
            e["chg"] += int(r["changed_px"])
            e["bld"] += int(r["bleed_px"])
            e["max_d"] = max(e["max_d"], int(r["max_delta"]))
            e["ref_m"] += float(r["ref_mass"])
            e["test_m"] += float(r["test_mass"])
    for e in agg.values():
        e["mass_pct"] = ((e["test_m"] - e["ref_m"]) / e["ref_m"] * 100.0) if e["ref_m"] > 0 else 0.0
    return agg


def sample_buf(buf, gx, gy, bg_luma):
    lx = gx - buf["min_x"]
    ly = buf["max_y"] - 1 - gy
    if lx < 0 or lx >= buf["w"] or ly < 0 or ly >= buf["h"]:
        return bg_luma
    return buf["luma"][ly * buf["w"] + lx]


def draw_glyph_tile(ctx, x0, y0, cell_w, cell_h, buf, ref_buf, polarity, mode_id):
    bg_luma = 255 if polarity == "BoW" else 0
    is_wob = (polarity == "WoB")

    # Compute common aligned window centered on ref_buf
    # Standard 8x12 window (x=0..7, y=8..-3) fits H/0 top overhang AND g full descender with margin
    gx0 = 0
    gy_top = 9  # top row is gy=8 down to gy=-3 -> 12 rows (covers full descender of 'g')
    gw = cell_w
    gh = cell_h

    ctx.save()
    for ry in range(gh):
        gy = gy_top - 1 - ry
        for rx in range(gw):
            gx = gx0 + rx
            val = sample_buf(buf, gx, gy, bg_luma)
            rval = sample_buf(ref_buf, gx, gy, bg_luma)
            g = val / 255.0
            ctx.set_source_rgb(g, g, g)
            px = x0 + rx * ZOOM
            py = y0 + ry * ZOOM
            ctx.rectangle(px, py, ZOOM, ZOOM)
            ctx.fill()

            # Highlight differing pixels with a crisp inner border
            if mode_id != "ref_off_off" and val != rval:
                is_bleed = (rval == bg_luma and val != bg_luma)
                if is_bleed:
                    # Bright red frame for adjacent-pixel bleed
                    ctx.set_source_rgba(0.92, 0.16, 0.16, 0.90)
                else:
                    # Amber/cyan frame for AA coverage shift
                    if is_wob:
                        ctx.set_source_rgba(0.20, 0.82, 0.95, 0.85)
                    else:
                        ctx.set_source_rgba(0.90, 0.52, 0.05, 0.85)
                ctx.set_line_width(1.3)
                ctx.rectangle(px + 1.0, py + 1.0, ZOOM - 2.0, ZOOM - 2.0)
                ctx.stroke()

    # Subtle pixel grid
    if is_wob:
        ctx.set_source_rgba(0.32, 0.35, 0.42, 0.45)
    else:
        ctx.set_source_rgba(0.75, 0.78, 0.84, 0.55)
    ctx.set_line_width(0.8)
    for rx in range(gw + 1):
        lx = x0 + rx * ZOOM + 0.5
        ctx.move_to(lx, y0)
        ctx.line_to(lx, y0 + gh * ZOOM)
    for ry in range(gh + 1):
        ly = y0 + ry * ZOOM + 0.5
        ctx.move_to(x0, ly)
        ctx.line_to(x0 + gw * ZOOM, ly)
    ctx.stroke()

    # Border
    ctx.set_source_rgb(0.42, 0.46, 0.54)
    ctx.set_line_width(1.2)
    ctx.rectangle(x0, y0, gw * ZOOM, gh * ZOOM)
    ctx.stroke()
    ctx.restore()


def main():
    raw = json.loads(BUFFERS_JSON.read_text(encoding="utf-8"))
    by_key = {(d["glyph"], d["ppem"], d["polarity"], d["mode"]): d for d in raw}
    agg = load_curved_aggregates()

    cell_w, cell_h = 8, 12  # 8*13 = 104 px wide, 12*13 = 156 px tall
    tile_w = cell_w * ZOOM
    tile_h = cell_h * ZOOM

    margin_x = 32
    label_col_w = 344
    col_gap = 28
    row_h = tile_h + 36  # 156 + 36 = 192 px per row (plenty of breathing room for caption)

    width = margin_x * 2 + label_col_w + len(GLYPHS) * tile_w + (len(GLYPHS) - 1) * col_gap
    header_h = 92
    panel_header_h = 54
    panel_h = panel_header_h + len(ROWS_SPEC) * row_h + 18
    panel_gap = 28
    footer_h = 44
    height = header_h + 2 * panel_h + panel_gap + footer_h

    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, width, height)
    ctx = cairo.Context(surf)

    # Background
    ctx.set_source_rgb(0.965, 0.970, 0.980)
    ctx.rectangle(0, 0, width, height)
    ctx.fill()

    # Main Title
    draw_text(
        ctx, margin_x, 36,
        "Unbroken-Regular.ttf @ 10 ppem: Straight Stems vs Curved Antialiased Glyphs (2x2 Matrix + Mono)",
        size=19, bold=True, color=(0.10, 0.12, 0.16),
    )
    draw_text(
        ctx, margin_x, 60,
        "Proof that outline-darkening opt-out alone fails on Unbroken's quadratic-Bezier curves when compositor coverage correction stays active",
        size=13, bold=False, color=(0.30, 0.34, 0.42),
    )
    draw_text(
        ctx, margin_x, 80,
        "13x zoomed pixel grid  |  Red box = adjacent-pixel bleed (bg -> non-bg)  |  Amber/Cyan box = AA coverage shift on curved bowls",
        size=12, bold=False, color=(0.38, 0.42, 0.50),
    )

    panels = [
        ("BoW", "Panel A — Dark-on-Light (#000000 on #FFFFFF)", header_h),
        ("WoB", "Panel B — Light-on-Dark (#FFFFFF on #000000)", header_h + panel_h + panel_gap),
    ]

    for pol, ptitle, py0 in panels:
        # Panel card
        ctx.save()
        ctx.set_source_rgb(1.0, 1.0, 1.0)
        ctx.rectangle(margin_x - 10, py0, width - 2 * (margin_x - 10), panel_h)
        ctx.fill()
        ctx.set_source_rgb(0.80, 0.83, 0.88)
        ctx.set_line_width(1.2)
        ctx.rectangle(margin_x - 10, py0, width - 2 * (margin_x - 10), panel_h)
        ctx.stroke()
        ctx.restore()

        draw_text(ctx, margin_x + 4, py0 + 26, ptitle, size=15, bold=True, color=(0.12, 0.14, 0.18))

        # Column headers
        gx_start = margin_x + label_col_w
        for gi, ch in enumerate(GLYPHS):
            cx = gx_start + gi * (tile_w + col_gap)
            gtype = "straight" if ch == "H" else "curved"
            lbl = f"'{ch}' ({gtype})"
            draw_text(ctx, cx + 6, py0 + 47, lbl, size=12, bold=True,
                      color=(0.15, 0.35, 0.65) if ch == "H" else (0.35, 0.22, 0.55))

        for ri, (mode_id, mtitle, msub, accent) in enumerate(ROWS_SPEC):
            ry = py0 + panel_header_h + ri * row_h

            # Subtle row divider
            if ri > 0:
                ctx.save()
                ctx.set_source_rgb(0.90, 0.92, 0.95)
                ctx.set_line_width(1.0)
                ctx.move_to(margin_x, ry - 6)
                ctx.line_to(width - margin_x, ry - 6)
                ctx.stroke()
                ctx.restore()

            # Accent bar
            ctx.save()
            ctx.set_source_rgb(*accent)
            ctx.rectangle(margin_x + 2, ry + 8, 5, tile_h - 16)
            ctx.fill()
            ctx.restore()

            # Row label & 16-curved-glyph aggregate summary
            draw_text(ctx, margin_x + 16, ry + 26, mtitle, size=13, bold=True, color=accent, mono=True)
            draw_text(ctx, margin_x + 16, ry + 46, msub, size=11.5, color=(0.30, 0.34, 0.40))

            a = agg[(pol, mode_id)]
            draw_text(
                ctx, margin_x + 16, ry + 74,
                f"16 curved glyphs @ 10 ppem:",
                size=11, bold=True, color=(0.22, 0.25, 0.30),
            )
            draw_text(
                ctx, margin_x + 16, ry + 92,
                f"  changed: {a['chg']} px  (bleed: {a['bld']} px)",
                size=11, color=(0.22, 0.25, 0.30), mono=True,
            )
            draw_text(
                ctx, margin_x + 16, ry + 110,
                f"  max dL:  {a['max_d']:3d}/255   mass: {a['mass_pct']:+6.2f}%",
                size=11, color=(0.22, 0.25, 0.30), mono=True,
            )

            # Glyph tiles
            for gi, ch in enumerate(GLYPHS):
                cx = gx_start + gi * (tile_w + col_gap)
                buf = by_key[(ch, 10, pol, mode_id)]
                ref_buf = by_key[(ch, 10, pol, "ref_off_off")]
                draw_glyph_tile(ctx, cx, ry + 2, cell_w, cell_h, buf, ref_buf, pol, mode_id)

                if mode_id == "ref_off_off":
                    cap = "0 px (ref)"
                    cap_col = (0.15, 0.48, 0.25)
                elif buf["changed_px"] == 0:
                    cap = "0 px (exact)"
                    cap_col = (0.15, 0.48, 0.25)
                else:
                    cap = f"{buf['changed_px']}px d{buf['max_delta']} {buf['mass_delta_pct']:+.1f}%"
                    cap_col = (0.72, 0.18, 0.16) if buf["bleed_px"] > 0 else (0.62, 0.34, 0.05)
                draw_text(ctx, cx + 1, ry + tile_h + 18, cap, size=10.2, bold=False, color=cap_col, mono=True)

    # Footer
    draw_text(
        ctx, margin_x, height - 16,
        "Generated from Unbroken-Regular.ttf (OFL-1.1) via curved_glyph_coverage_audit.c + Clearstem FreeType 2.15.0  |  All curves fix binary 0/255 endpoints but shift 1..254 AA pixels.",
        size=11, color=(0.40, 0.44, 0.52),
    )

    surf.write_to_png(str(OUT_PNG))
    print(f"Wrote {OUT_PNG} ({width}x{height})")


if __name__ == "__main__":
    main()
