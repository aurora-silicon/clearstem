/*
 * Minimal Standalone Reproducer for Upstream Cairo 1.18.6 Subpixel Extent-Clipping Bug
 *
 * Zero Pango, zero GTK, zero Clearstem patches. Pure Cairo + FreeType.
 *
 * Root cause in upstream Cairo 1.18.6 (commit 018b3424a10e, tag 1.18.6):
 *   1. src/cairo-image-surface.c:1045 sets CAIRO_ROUND_GLYPH_POS_ON on every image surface.
 *   2. src/cairo-scaled-font.c:2216-2234 (_cairo_scaled_font_single_glyph_device_extents)
 *      and :2292-2305 (_cairo_scaled_font_glyph_device_extents) therefore compute clip/mask
 *      extents using _cairo_lround(glyph->x), which rounds x = 8.500 UP to 9.
 *   3. src/cairo-image-compositor.c:1136-1137 (composite_glyphs, HAS_PIXMAN_GLYPHS) instead
 *      renders glyphs at POSITION(x) = floor(x + 0.125) = 8 with PHASE(x) = 2 (+0.50 px
 *      outline shift via FT_Outline_Translate in src/cairo-ft-font.c:2465-2468).
 *   4. Whenever info->use_mask == TRUE (e.g., CAIRO_OPERATOR_SOURCE, or overlapping glyphs
 *      under CAIRO_OPERATOR_OVER), pixman_composite_glyphs() clips to info->extents and
 *      slices off the leftmost pixel column at fractional x in [0.50, 0.875).
 *
 * Build:
 *   gcc -O2 -Wall -Wextra cairo_subpixel_clip_repro.c -o cairo_subpixel_clip_repro \
 *       $(pkg-config --cflags --libs cairo freetype2) -lm
 *
 * Run against unmodified upstream Cairo 1.18.6:
 *   LD_LIBRARY_PATH=/path/to/clean-cairo-build/src ./cairo_subpixel_clip_repro /usr/share/fonts/inter/InterVariable.ttf
 */

#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <math.h>
#include <cairo/cairo.h>
#include <cairo/cairo-ft.h>
#include <ft2build.h>
#include FT_FREETYPE_H

static void measure_glyph(cairo_font_face_t *ff, cairo_font_options_t *opts,
                          unsigned long gid, cairo_operator_t op, double dx,
                          double *out_sum, double *out_xcom, int *out_minx, int *out_maxx) {
    cairo_surface_t *s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32);
    cairo_t *cr = cairo_create(s);
    cairo_set_font_face(cr, ff);
    cairo_set_font_size(cr, 14.0);
    cairo_set_font_options(cr, opts);
    cairo_set_operator(cr, op);
    cairo_set_source_rgba(cr, 1, 1, 1, 1);

    cairo_glyph_t g = { .index = gid, .x = 8.0 + dx, .y = 20.0 };
    cairo_show_glyphs(cr, &g, 1);
    cairo_surface_flush(s);

    const uint8_t *data = cairo_image_surface_get_data(s);
    int stride = cairo_image_surface_get_stride(s);
    double sum = 0.0, sx = 0.0;
    int minx = 999, maxx = -1;
    for (int y = 0; y < 32; y++) {
        const uint32_t *row = (const uint32_t *)(data + y * stride);
        for (int x = 0; x < 32; x++) {
            uint8_t a = (uint8_t)((row[x] >> 24) & 0xff);
            if (a) {
                if (x < minx) minx = x;
                if (x > maxx) maxx = x;
                sum += a / 255.0;
                sx += (x + 0.5) * (a / 255.0);
            }
        }
    }
    *out_sum = sum;
    *out_xcom = sum > 0.0 ? sx / sum : -1.0;
    *out_minx = minx;
    *out_maxx = maxx;

    cairo_destroy(cr);
    cairo_surface_destroy(s);
}

static void measure_overlapping_pair(cairo_font_face_t *ff, cairo_font_options_t *opts,
                                     unsigned long gid, double dx,
                                     double *out_sum, int *out_minx, int *out_maxx) {
    /* Two overlapping glyphs (e.g. tight italic/kerned pair) forces overlap=TRUE -> use_mask=TRUE
       even under standard CAIRO_OPERATOR_OVER! */
    cairo_surface_t *s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 48, 32);
    cairo_t *cr = cairo_create(s);
    cairo_set_font_face(cr, ff);
    cairo_set_font_size(cr, 14.0);
    cairo_set_font_options(cr, opts);
    cairo_set_operator(cr, CAIRO_OPERATOR_OVER);
    cairo_set_source_rgba(cr, 1, 1, 1, 1);

    cairo_glyph_t gs[2] = {
        { .index = gid, .x = 8.0 + dx,  .y = 20.0 },
        { .index = gid, .x = 12.0 + dx, .y = 20.0 }
    };
    cairo_show_glyphs(cr, gs, 2);
    cairo_surface_flush(s);

    const uint8_t *data = cairo_image_surface_get_data(s);
    int stride = cairo_image_surface_get_stride(s);
    double sum = 0.0;
    int minx = 999, maxx = -1;
    for (int y = 0; y < 32; y++) {
        const uint32_t *row = (const uint32_t *)(data + y * stride);
        for (int x = 0; x < 48; x++) {
            uint8_t a = (uint8_t)((row[x] >> 24) & 0xff);
            if (a) {
                if (x < minx) minx = x;
                if (x > maxx) maxx = x;
                sum += a / 255.0;
            }
        }
    }
    *out_sum = sum;
    *out_minx = minx;
    *out_maxx = maxx;
    cairo_destroy(cr);
    cairo_surface_destroy(s);
}

int main(int argc, char **argv) {
    const char *font_path = (argc > 1) ? argv[1] : "/usr/share/fonts/inter/InterVariable.ttf";
    printf("Cairo runtime version: %s\n", cairo_version_string());
    printf("Font: %s (14 px, 'H', HINT_STYLE_NONE, HINT_METRICS_OFF, GRAY)\n\n", font_path);

    FT_Library ft;
    FT_Face face;
    if (FT_Init_FreeType(&ft) || FT_New_Face(ft, font_path, 0, &face)) {
        fprintf(stderr, "ERROR: failed to load font %s\n", font_path);
        return 1;
    }
    unsigned long gid = FT_Get_Char_Index(face, 'H');
    cairo_font_face_t *ff = cairo_ft_font_face_create_for_ft_face(face, 0);
    cairo_font_options_t *opts = cairo_font_options_create();
    cairo_font_options_set_antialias(opts, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_style(opts, CAIRO_HINT_STYLE_NONE);
    cairo_font_options_set_hint_metrics(opts, CAIRO_HINT_METRICS_OFF);

    printf("Phase   | OVER sum   x_com   bbox    | SOURCE sum x_com   bbox    (delta)  | OVERLAP-OVER sum bbox\n");
    printf("--------+----------------------------+-------------------------------------+----------------------\n");
    double base_over = 0, base_src = 0, base_ovl = 0;
    int clipped_source = 0, clipped_overlap = 0;
    for (int k = 0; k < 8; k++) {
        double dx = k * 0.125;
        double s_ov, xc_ov, s_sr, xc_sr, s_ol;
        int min_ov, max_ov, min_sr, max_sr, min_ol, max_ol;
        measure_glyph(ff, opts, gid, CAIRO_OPERATOR_OVER, dx, &s_ov, &xc_ov, &min_ov, &max_ov);
        measure_glyph(ff, opts, gid, CAIRO_OPERATOR_SOURCE, dx, &s_sr, &xc_sr, &min_sr, &max_sr);
        measure_overlapping_pair(ff, opts, gid, dx, &s_ol, &min_ol, &max_ol);
        if (k == 0) { base_over = s_ov; base_src = s_sr; base_ovl = s_ol; }
        double d_sr = (s_sr - base_src) / base_src * 100.0;
        double d_ol = (s_ol - base_ovl) / base_ovl * 100.0;
        if (dx == 0.5 && min_sr > min_ov) clipped_source = 1;
        if (dx == 0.5 && min_ol > min_ov) clipped_overlap = 1;
        printf("0.%03d   | %7.3f  %7.4f  [%2d..%2d] | %7.3f  %7.4f  [%2d..%2d] (%+5.2f%%) | %7.3f [%2d..%2d] (%+5.2f%%)\n",
               (int)llround(dx * 1000), s_ov, xc_ov, min_ov, max_ov,
               s_sr, xc_sr, min_sr, max_sr, d_sr, s_ol, min_ol, max_ol, d_ol);
    }
    (void)base_over;
    printf("\nResult: SOURCE clipped at phase 0.50 = %s | OVERLAPPING OVER clipped at phase 0.50 = %s\n",
           clipped_source ? "YES (BUG REPRODUCED)" : "NO",
           clipped_overlap ? "YES (BUG REPRODUCED)" : "NO");

    cairo_font_options_destroy(opts);
    cairo_font_face_destroy(ff);
    FT_Done_Face(face);
    FT_Done_FreeType(ft);
    return (clipped_source || clipped_overlap) ? 0 : 2;
}
