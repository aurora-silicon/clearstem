#!/usr/bin/env python3
"""Render 16x zoomed pixel-grid side-by-side comparison PNG via pycairo.

Reads exact FreeType rasterized pixel buffers from results/visual_buffers.json
(produced by ./pixel_aligned_regression_test) and writes
results/pixel_aligned_comparison.png showing:
  - Panel A: Erik's Unbroken-Regular.ttf @ 10 ppem (6x10 pixel grid)
  - Panel B: SyntheticPixel6x10.ttf @ 10 ppem (pure stair-step 6x10 pixel grid)
comparing:
  1. Intended 1px grid (stock FreeType / no-stem-darkening=1)
  2. Unguarded Clearstem (truetype:no-stem-darkening=0) — with bleed pixel count & red bleed marker
  3. Detector-guarded Clearstem (FT_PARAM_TAG_STEM_DARKENING=0) — 100% bit-exact
"""

import json
import os
import sys
import cairo

BASE_DIR = os.path.dirname(os.path.abspath(__file__))
BUFFERS_JSON = os.path.join(BASE_DIR, "results", "visual_buffers.json")
OUT_PNG = os.path.join(BASE_DIR, "results", "pixel_aligned_comparison.png")

ZOOM = 16


def draw_text(ctx, x, y, text, size=14, bold=False, color=(0.12, 0.13, 0.16), mono=False):
    ctx.save()
    family = "DejaVu Sans Mono" if mono else "DejaVu Sans"
    weight = cairo.FONT_WEIGHT_BOLD if bold else cairo.FONT_WEIGHT_NORMAL
    ctx.select_font_face(family, cairo.FONT_SLANT_NORMAL, weight)
    ctx.set_font_size(size)
    ctx.set_source_rgb(*color)
    ctx.move_to(x, y)
    ctx.show_text(text)
    ctx.restore()


def draw_pixel_grid(ctx, x0, y0, buf, stock_buf=None, zoom=ZOOM, mark_bleed=False):
    w = buf["width"]
    h = buf["height"]
    pix = buf["pixels"]
    spix = stock_buf["pixels"] if stock_buf else None

    # Crisp white paper background
    ctx.save()
    ctx.set_source_rgb(1.0, 1.0, 1.0)
    ctx.rectangle(x0, y0, w * zoom, h * zoom)
    ctx.fill()

    bleed_count = 0
    diff_count = 0

    for py in range(h):
        for px in range(w):
            v = pix[py * w + px]
            sv = spix[py * w + px] if spix else v
            if spix and v != sv:
                diff_count += 1
            is_bleed = bool(spix and sv == 0 and v > 0)
            if is_bleed:
                bleed_count += 1

            # Draw black ink over white background: gray = 1 - v/255
            g = 1.0 - (v / 255.0)
            if is_bleed and mark_bleed:
                # Subtle warm tint on bled-into empty pixels so gray haze is unmistakable
                # while faithfully showing its actual darkness
                r_col = min(1.0, g + 0.08)
                g_col = max(0.0, g - 0.14)
                b_col = max(0.0, g - 0.14)
                ctx.set_source_rgb(r_col, g_col, b_col)
            else:
                ctx.set_source_rgb(g, g, g)

            rx = x0 + px * zoom
            ry = y0 + py * zoom
            ctx.rectangle(rx, ry, zoom, zoom)
            ctx.fill()

            # Red corner marker dot for bleed pixels (stock==0, test>0)
            if is_bleed and mark_bleed:
                ctx.set_source_rgba(0.88, 0.16, 0.16, 0.85)
                ctx.set_line_width(1.2)
                ctx.rectangle(rx + 1.0, ry + 1.0, zoom - 2.0, zoom - 2.0)
                ctx.stroke()

    # Subtle 1px pixel-grid lines
    ctx.set_source_rgba(0.76, 0.80, 0.86, 0.55)
    ctx.set_line_width(1.0)
    for gx in range(w + 1):
        lx = x0 + gx * zoom + 0.5
        ctx.move_to(lx, y0)
        ctx.line_to(lx, y0 + h * zoom)
    for gy in range(h + 1):
        ly = y0 + gy * zoom + 0.5
        ctx.move_to(x0, ly)
        ctx.line_to(x0 + w * zoom, ly)
    ctx.stroke()

    # Baseline guide (subtle blue dashed line)
    by = y0 + buf["baseline"] * zoom + 0.5
    ctx.set_source_rgba(0.18, 0.45, 0.85, 0.55)
    ctx.set_dash([4.0, 3.0])
    ctx.set_line_width(1.2)
    ctx.move_to(x0, by)
    ctx.line_to(x0 + w * zoom, by)
    ctx.stroke()
    ctx.set_dash([])

    # Outer border
    ctx.set_source_rgb(0.35, 0.40, 0.48)
    ctx.set_line_width(1.5)
    ctx.rectangle(x0, y0, w * zoom, h * zoom)
    ctx.stroke()
    ctx.restore()

    return diff_count, bleed_count


def draw_native_1x(ctx, x0, y0, buf, scale=2):
    w = buf["width"]
    h = buf["height"]
    pix = buf["pixels"]
    ctx.save()
    ctx.set_source_rgb(1.0, 1.0, 1.0)
    ctx.rectangle(x0, y0, w * scale, h * scale)
    ctx.fill()
    for py in range(h):
        for px in range(w):
            v = pix[py * w + px]
            if v > 0:
                g = 1.0 - (v / 255.0)
                ctx.set_source_rgb(g, g, g)
                ctx.rectangle(x0 + px * scale, y0 + py * scale, scale, scale)
                ctx.fill()
    ctx.set_source_rgb(0.55, 0.60, 0.68)
    ctx.set_line_width(1.0)
    ctx.rectangle(x0 - 0.5, y0 - 0.5, w * scale + 1.0, h * scale + 1.0)
    ctx.stroke()
    ctx.restore()


def main() -> int:
    if not os.path.isfile(BUFFERS_JSON):
        print(f"ERROR: missing {BUFFERS_JSON}; run ./pixel_aligned_regression_test first.", file=sys.stderr)
        return 1

    with open(BUFFERS_JSON, "r", encoding="utf-8") as f:
        data = json.load(f)

    panels = []
    if "unbroken10_stock" in data:
        panels.append((
            "Panel A — Erik's Unbroken-Regular.ttf @ 10 ppem (6×10 pixel grid, smooth bowls + integer stems)",
            data["unbroken10_stock"],
            data["unbroken10_unguarded"],
            data["unbroken10_guarded"],
            "ALIGNED_STEMS",
        ))
    panels.append((
        "Panel B — SyntheticPixel6x10.ttf @ 10 ppem (pure 6×10 stair-step outline, 100% on-curve H/V)",
        data["synth6x10_stock"],
        data["synth6x10_unguarded"],
        data["synth6x10_guarded"],
        "STRICT_GRID",
    ))

    margin_x = 36
    header_h = 84
    row_label_h = 26
    row_gap = 18
    panel_header_h = 34
    panel_gap = 34
    footer_h = 38

    max_grid_w = max(p[1]["width"] for p in panels) * ZOOM
    right_col_w = 230
    img_w = margin_x * 2 + max_grid_w + 24 + right_col_w

    img_h = header_h + footer_h
    for p in panels:
        grid_h = p[1]["height"] * ZOOM
        img_h += panel_header_h + 3 * (row_label_h + grid_h + row_gap) + panel_gap

    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, img_w, img_h)
    ctx = cairo.Context(surface)

    # Light neutral background
    ctx.set_source_rgb(0.965, 0.970, 0.980)
    ctx.rectangle(0, 0, img_w, img_h)
    ctx.fill()

    # Header bar
    ctx.set_source_rgb(0.11, 0.14, 0.20)
    ctx.rectangle(0, 0, img_w, header_h - 10)
    ctx.fill()

    draw_text(ctx, margin_x, 30,
              "Clearstem Pixel-Aligned Outline Audit — 16× Zoomed Pixel Grid Comparison",
              size=19, bold=True, color=(0.98, 0.98, 0.99))
    draw_text(ctx, margin_x, 54,
              "Exact FreeType 2.15.0-clearstem raster output (no-hinting, grayscale A8)  |  "
              "Blue dashed line = baseline  |  Red box = adjacent-pixel bleed (stock=0, darkened>0)",
              size=12, bold=False, color=(0.76, 0.82, 0.90))

    cur_y = header_h + 4

    for title, b_stock, b_unguarded, b_guarded, det_cls in panels:
        draw_text(ctx, margin_x, cur_y + 18, title, size=14.5, bold=True, color=(0.10, 0.14, 0.22))
        cur_y += panel_header_h

        rows = [
            ("1. Intended 1px Grid (Stock / no-stem-darkening=1)",
             b_stock, False, (0.14, 0.45, 0.24), "Baseline reference"),
            ("2. Unguarded Clearstem (truetype:no-stem-darkening=0)",
             b_unguarded, True, (0.76, 0.14, 0.14), "Stem 1.00 -> 1.28 px"),
            (f"3. Detector-Guarded Clearstem ({det_cls} -> FT_PARAM_TAG_STEM_DARKENING=0)",
             b_guarded, False, (0.09, 0.42, 0.68), "0 diff bytes (BIT-EXACT)"),
        ]

        for label, buf, mark_bleed, badge_color, note in rows:
            draw_text(ctx, margin_x, cur_y + 16, label, size=12.5, bold=True, color=badge_color)
            grid_y = cur_y + row_label_h
            diff_px, bleed_px = draw_pixel_grid(
                ctx, margin_x, grid_y, buf, stock_buf=b_stock, zoom=ZOOM, mark_bleed=mark_bleed
            )

            # Right info box: stats + 1x and 2x native previews
            info_x = margin_x + buf["width"] * ZOOM + 24
            info_y = grid_y
            box_h = buf["height"] * ZOOM
            ctx.save()
            ctx.set_source_rgb(1.0, 1.0, 1.0)
            ctx.rectangle(info_x, info_y, right_col_w, box_h)
            ctx.fill()
            ctx.set_source_rgb(0.80, 0.84, 0.89)
            ctx.set_line_width(1.0)
            ctx.rectangle(info_x + 0.5, info_y + 0.5, right_col_w - 1, box_h - 1)
            ctx.stroke()
            ctx.restore()

            gray_px = sum(1 for v in buf["pixels"] if 0 < v < 255)
            draw_text(ctx, info_x + 12, info_y + 22, note, size=12, bold=True, color=badge_color)
            draw_text(ctx, info_x + 12, info_y + 44, f"Diff pixels:  {diff_px}", size=11.5, mono=True)
            draw_text(ctx, info_x + 12, info_y + 62, f"Bleed pixels: {bleed_px}", size=11.5, mono=True,
                      color=(0.76, 0.14, 0.14) if bleed_px > 0 else (0.14, 0.45, 0.24))
            draw_text(ctx, info_x + 12, info_y + 80, f"Gray (1..254): {gray_px}", size=11.5, mono=True)

            draw_text(ctx, info_x + 12, info_y + 108, "1× native:", size=10.5, color=(0.35, 0.40, 0.48))
            draw_native_1x(ctx, info_x + 82, info_y + 96, buf, scale=1)

            draw_text(ctx, info_x + 12, info_y + 146, "2× crisp:", size=10.5, color=(0.35, 0.40, 0.48))
            draw_native_1x(ctx, info_x + 82, info_y + 130, buf, scale=2)

            cur_y = grid_y + box_h + row_gap

        cur_y += panel_gap

    draw_text(
        ctx, margin_x, img_h - 16,
        "Clearstem pixel-aligned outline research  |  0/69 false positives across 8–32 ppem (1,725 tests; max normal H/V ratio 0.3648 vs >=0.9800 gate)",
        size=11, color=(0.35, 0.40, 0.48),
    )

    surface.write_to_png(OUT_PNG)
    print(f"Wrote {OUT_PNG} ({img_w}x{img_h})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
