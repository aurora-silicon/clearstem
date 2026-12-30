/*
 * app_eval_pango.c — Real Pango + Cairo application-stack rendering evaluator.
 *
 * Dynamically links against libpango-1.0, libpangocairo-1.0, libcairo, and
 * libfreetype so running with LD_LIBRARY_PATH=/path/to/patched/freetype +
 * FREETYPE_PROPERTIES + CLEARSTEM_CAIRO_GAMMA evaluates genuine application
 * rendering (shaping, fontconfig, Pango layout, Cairo glyph atlas & compositing).
 */

#include <cairo/cairo.h>
#include <pango/pangocairo.h>

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void set_rgb(cairo_t *cr, double r, double g, double b) {
    cairo_set_source_rgb(cr, r, g, b);
}

static void draw_text(cairo_t *cr, PangoContext *ctx, const char *desc_str,
                      const char *text, double x, double y, double width,
                      double r, double g, double b, double *out_h) {
    PangoLayout *layout = pango_layout_new(ctx);
    PangoFontDescription *desc = pango_font_description_from_string(desc_str);
    pango_layout_set_font_description(layout, desc);
    if (width > 0.0) {
        pango_layout_set_width(layout, (int)(width * PANGO_SCALE));
        pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
    }
    pango_layout_set_text(layout, text, -1);

    cairo_move_to(cr, x, y);
    set_rgb(cr, r, g, b);
    pango_cairo_show_layout(cr, layout);

    int lw = 0, lh = 0;
    pango_layout_get_pixel_size(layout, &lw, &lh);
    if (out_h) *out_h = (double)lh;

    pango_font_description_free(desc);
    g_object_unref(layout);
}

int main(int argc, char **argv) {
    const char *out_path = "out.png";
    const char *theme    = "light";
    const char *hint     = "none";
    const char *label    = "Mode";
    const char *sublabel = "";

    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--out") && i + 1 < argc) out_path = argv[++i];
        else if (!strcmp(argv[i], "--theme") && i + 1 < argc) theme = argv[++i];
        else if (!strcmp(argv[i], "--hint") && i + 1 < argc) hint = argv[++i];
        else if (!strcmp(argv[i], "--label") && i + 1 < argc) label = argv[++i];
        else if (!strcmp(argv[i], "--sublabel") && i + 1 < argc) sublabel = argv[++i];
    }

    const int W = 520;
    const int H = 740;
    const int is_dark = !strcmp(theme, "dark");

    cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
    cairo_t *cr = cairo_create(surf);

    /* Theme palette */
    double bg_r = is_dark ? 0.094 : 1.000;
    double bg_g = is_dark ? 0.102 : 1.000;
    double bg_b = is_dark ? 0.122 : 1.000;

    double card_r = is_dark ? 0.133 : 0.965;
    double card_g = is_dark ? 0.145 : 0.969;
    double card_b = is_dark ? 0.173 : 0.976;

    double fg_r = is_dark ? 0.925 : 0.102;
    double fg_g = is_dark ? 0.933 : 0.110;
    double fg_b = is_dark ? 0.953 : 0.129;

    double mut_r = is_dark ? 0.620 : 0.400;
    double mut_g = is_dark ? 0.647 : 0.427;
    double mut_b = is_dark ? 0.702 : 0.478;

    double acc_r = is_dark ? 0.420 : 0.145;
    double acc_g = is_dark ? 0.678 : 0.388;
    double acc_b = is_dark ? 0.980 : 0.898;

    set_rgb(cr, bg_r, bg_g, bg_b);
    cairo_paint(cr);

    /* Configure Cairo/Pango font options cleanly (gray AA, exact requested hinting) */
    cairo_font_options_t *fopt = cairo_font_options_create();
    cairo_font_options_set_antialias(fopt, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_metrics(fopt, CAIRO_HINT_METRICS_OFF);
    if (!strcmp(hint, "slight")) {
        cairo_font_options_set_hint_style(fopt, CAIRO_HINT_STYLE_SLIGHT);
    } else if (!strcmp(hint, "full")) {
        cairo_font_options_set_hint_style(fopt, CAIRO_HINT_STYLE_FULL);
    } else {
        cairo_font_options_set_hint_style(fopt, CAIRO_HINT_STYLE_NONE);
    }

    PangoContext *ctx = pango_cairo_create_context(cr);
    pango_cairo_context_set_font_options(ctx, fopt);
    pango_cairo_context_set_resolution(ctx, 72.0); /* 1 pt == 1 px (exact ppem control) */

    double y = 14.0, h = 0.0;

    /* Header banner */
    set_rgb(cr, card_r, card_g, card_b);
    cairo_rectangle(cr, 12.0, 10.0, W - 24.0, 52.0);
    cairo_fill(cr);

    draw_text(cr, ctx, "Inter SemiBold 14", label, 22.0, y + 2.0, W - 44.0,
              acc_r, acc_g, acc_b, &h);
    draw_text(cr, ctx, "Inter Regular 10.5", sublabel, 22.0, y + 22.0, W - 44.0,
              mut_r, mut_g, mut_b, &h);
    y = 74.0;

    /* 1. UI controls & labels (13px / 11px) */
    draw_text(cr, ctx, "Inter Medium 10.5", "UI LABELS & CONTROLS (13px / 11px)",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 6.0;
    draw_text(cr, ctx, "Inter Regular 13",
              "Appearance   Typography   Notifications   Keyboard   Network",
              18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h);
    y += h + 4.0;
    draw_text(cr, ctx, "Inter Regular 11",
              "Automatic optical compensation preserves stroke proportions across light and dark UI surfaces.",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 14.0;

    /* 2. Editorial body prose (14px sans) */
    draw_text(cr, ctx, "Inter Medium 10.5", "BODY PROSE (Inter 14px)",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 6.0;
    draw_text(cr, ctx, "Inter Regular 14",
              "The quick brown fox jumps over 13 lazy dogs! Handgloves, minimum, "
              "illumination, waffle, 0123456789. Crisp counters in a, e, o, s, g, and @ "
              "matter just as much as stem regularity when reading long paragraphs.",
              18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h);
    y += h + 14.0;

    /* 3. High-contrast Serif (18px heading + 13px body) */
    draw_text(cr, ctx, "Inter Medium 10.5", "HIGH-CONTRAST SERIF (Liberation Serif 18px / 13px)",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 6.0;
    draw_text(cr, ctx, "Liberation Serif Regular 18",
              "Typographic Hairlines & Ball Terminals",
              18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h);
    y += h + 4.0;
    draw_text(cr, ctx, "Liberation Serif Regular 13",
              "Hamburgefontsiv — Delicate serifs, oblique brackets, and fine crossbars "
              "should stay true to the designer's contrast ratio without turning heavy.",
              18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h);
    y += h + 14.0;

    /* 4. Monospace code card (12.5px) */
    draw_text(cr, ctx, "Inter Medium 10.5", "MONOSPACE CODE (JetBrainsMono 12.5px)",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 6.0;
    set_rgb(cr, card_r, card_g, card_b);
    cairo_rectangle(cr, 14.0, y - 4.0, W - 28.0, 82.0);
    cairo_fill(cr);
    draw_text(cr, ctx, "JetBrainsMono Nerd Font Regular 12",
              "fn delta_opt(w: f64, s: f64) -> f64 {\n"
              "    let r = w / 1.80; // Nyquist (O0 != l1I)\n"
              "    s * (0.16 / (1.0 + r*r)) * ramp(w)\n"
              "}",
              22.0, y + 3.0, W - 44.0, fg_r, fg_g, fg_b, &h);
    y += 92.0;

    /* 5. Weight ladder (Inter Thin 100 -> Bold 700 at 14px) */
    draw_text(cr, ctx, "Inter Medium 10.5", "WEIGHT FIDELITY LADDER (Inter 14px: 100 / 300 / 400 / 700)",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 6.0;
    draw_text(cr, ctx, "Inter Thin 14",    "100 Thin    — Hamburgefonts 0123456789 minimum", 18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h); y += h + 3.0;
    draw_text(cr, ctx, "Inter Light 14",   "300 Light   — Hamburgefonts 0123456789 minimum", 18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h); y += h + 3.0;
    draw_text(cr, ctx, "Inter Regular 14", "400 Regular — Hamburgefonts 0123456789 minimum", 18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h); y += h + 3.0;
    draw_text(cr, ctx, "Inter Bold 14",    "700 Bold    — Hamburgefonts 0123456789 minimum", 18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h); y += h + 14.0;

    /* 6. Dense CJK + small UI micro-text */
    draw_text(cr, ctx, "Inter Medium 10.5", "DENSE CJK & SMALL UI (14px CJK / 10.5px Latin)",
              18.0, y, W - 36.0, mut_r, mut_g, mut_b, &h);
    y += h + 6.0;
    draw_text(cr, ctx, "Noto Sans CJK JP Regular 14",
              "繁體中文・漢字密度テスト・鬱憂警響驚・日本語 0123456789",
              18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h);
    y += h + 5.0;
    draw_text(cr, ctx, "Inter Regular 10.5",
              "Small 10.5px UI: status=ok  latency=1.4ms  cache=1x-atlas  dpi=agnostic  hinting=orthogonal",
              18.0, y, W - 36.0, fg_r, fg_g, fg_b, &h);

    cairo_surface_flush(surf);

    /* Compute simple panel foreground ink proxy (mean abs luminance difference from background) */
    const unsigned char *data = cairo_image_surface_get_data(surf);
    int stride = cairo_image_surface_get_stride(surf);
    double bg_luma = 0.2126 * bg_r + 0.7152 * bg_g + 0.0722 * bg_b;
    double ink_sum = 0.0;
    for (int row = 72; row < H; row++) {
        const unsigned char *p = data + (size_t)row * (size_t)stride;
        for (int col = 0; col < W; col++) {
            double b = p[col * 4 + 0] / 255.0;
            double g = p[col * 4 + 1] / 255.0;
            double r = p[col * 4 + 2] / 255.0;
            double l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            ink_sum += fabs(l - bg_luma);
        }
    }
    printf("PANEL %-26s theme=%-5s hint=%-6s ink_proxy=%.2f\n",
           label, theme, hint, ink_sum);

    cairo_surface_write_to_png(surf, out_path);

    g_object_unref(ctx);
    cairo_font_options_destroy(fopt);
    cairo_destroy(cr);
    cairo_surface_destroy(surf);
    return 0;
}
