/*
 * Self-contained reproducer and regression test for FreeType glyph bbox
 * clipping in Cairo masked compositing paths on upstream master (post-#990):
 *
 *   1. CAIRO_HINT_METRICS_OFF combined with outline hinting
 *      (CAIRO_HINT_STYLE_SLIGHT / MEDIUM / FULL):
 *      _cairo_ft_scaled_glyph_init_metrics() reloads the glyph at units_per_EM
 *      (unhinted) and computes scaled_glyph->bbox from those unhinted metrics,
 *      while _cairo_ft_scaled_glyph_init_surface() renders the target-size
 *      hinted outline. When outline hinting shifts ink outside the unhinted
 *      bbox, masked compositing paths (non-rectangular clip,
 *      CAIRO_OPERATOR_SOURCE, or overlapping CAIRO_OPERATOR_OVER) clip the
 *      glyph at both integer and fractional positions (positive & negative,
 *      X & Y axes).
 *
 *   2. CAIRO_ANTIALIAS_SUBPIXEL with FIR LCD filtering:
 *      FreeType's 3-tap/5-tap LCD filter pads rendered bitmaps by up to +/-1
 *      device pixel along the filter axis, which is omitted from
 *      scaled_glyph->bbox and clipped in overlapping CAIRO_OPERATOR_OVER
 *      masked paths.
 *
 * Uses an embedded 1064-byte synthetic TrueType font via FT_New_Memory_Face
 * (zero external font dependencies). Optional argv[1] tests an external font.
 */

#include <cairo.h>
#include <cairo-ft.h>
#include <ft2build.h>
#include FT_FREETYPE_H

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "synthetic_test_font.h"

#define W 64
#define H 64

static void render_glyphs(cairo_surface_t *surf, cairo_font_face_t *face,
                          double size, cairo_antialias_t aa,
                          cairo_hint_style_t hs, cairo_hint_metrics_t hm,
                          cairo_operator_t op,
                          const cairo_glyph_t *glyphs, int ng,
                          double sr, double sg, double sb, double sa,
                          double br, double bg, double bb, double ba,
                          double dev_off_x, double dev_off_y,
                          int use_clip)
{
    cairo_t *bg_cr = cairo_create(surf);
    cairo_set_operator(bg_cr, CAIRO_OPERATOR_SOURCE);
    cairo_set_source_rgba(bg_cr, br, bg, bb, ba);
    cairo_paint(bg_cr);
    cairo_destroy(bg_cr);

    if (dev_off_x != 0.0 || dev_off_y != 0.0)
        cairo_surface_set_device_offset(surf, dev_off_x, dev_off_y);

    cairo_t *cr = cairo_create(surf);
    if (use_clip) {
        /* Non-rectangular clip forces masked compositing without intersecting glyphs. */
        cairo_move_to(cr, -dev_off_x, -dev_off_y);
        cairo_line_to(cr, -dev_off_x + W, -dev_off_y);
        cairo_line_to(cr, -dev_off_x + W, -dev_off_y + H);
        cairo_line_to(cr, -dev_off_x + 1, -dev_off_y + H);
        cairo_close_path(cr);
        cairo_clip(cr);
    }

    cairo_font_options_t *opt = cairo_font_options_create();
    cairo_font_options_set_antialias(opt, aa);
    cairo_font_options_set_hint_style(opt, hs);
    cairo_font_options_set_hint_metrics(opt, hm);
    if (aa == CAIRO_ANTIALIAS_SUBPIXEL)
        cairo_font_options_set_subpixel_order(opt, CAIRO_SUBPIXEL_ORDER_RGB);
    cairo_set_font_options(cr, opt);
    cairo_font_options_destroy(opt);

    cairo_set_font_face(cr, face);
    cairo_set_font_size(cr, size);
    cairo_set_operator(cr, op);
    cairo_set_source_rgba(cr, sr, sg, sb, sa);
    cairo_show_glyphs(cr, glyphs, ng);

    cairo_destroy(cr);
    if (dev_off_x != 0.0 || dev_off_y != 0.0)
        cairo_surface_set_device_offset(surf, 0.0, 0.0);
    cairo_surface_flush(surf);
}

static int compare_surfaces(cairo_surface_t *a, cairo_surface_t *b,
                            int x0, int x1, int y0, int y1,
                            int *max_diff, double *ink_a, double *ink_b)
{
    int st = cairo_image_surface_get_stride(a);
    const uint8_t *da = cairo_image_surface_get_data(a);
    const uint8_t *db = cairo_image_surface_get_data(b);
    int diffs = 0, md = 0;
    double sa = 0.0, sb = 0.0;
    for (int y = y0; y < y1; y++) {
        for (int x = x0; x < x1; x++) {
            const uint8_t *pa = da + y * st + x * 4;
            const uint8_t *pb = db + y * st + x * 4;
            sa += pa[3] / 255.0;
            sb += pb[3] / 255.0;
            int pd = 0;
            for (int c = 0; c < 4; c++) {
                int d = abs((int)pa[c] - (int)pb[c]);
                if (d > md) md = d;
                if (d) pd = 1;
            }
            diffs += pd;
        }
    }
    if (max_diff) *max_diff = md;
    if (ink_a) *ink_a = sa;
    if (ink_b) *ink_b = sb;
    return diffs;
}

static int run_suite(const char *label, FT_Face ftf, const char *chars)
{
    cairo_font_face_t *face = cairo_ft_font_face_create_for_ft_face(ftf, 0);
    cairo_surface_t *s1 = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
    cairo_surface_t *s2 = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
    cairo_surface_t *r1 = cairo_image_surface_create(CAIRO_FORMAT_RGB24, W, H);
    cairo_surface_t *r2 = cairo_image_surface_create(CAIRO_FORMAT_RGB24, W, H);

    int total_fails = 0;
    printf("\n=== Suite: %s ===\n", label);

    /* 1. Positive XY sweep (8x8 phases) under GRAY + HINT_STYLE_SLIGHT/FULL + HINT_METRICS_OFF */
    cairo_hint_style_t hstyles[] = { CAIRO_HINT_STYLE_NONE, CAIRO_HINT_STYLE_SLIGHT, CAIRO_HINT_STYLE_FULL };
    const char *hs_names[] = { "NONE", "SLIGHT", "FULL" };

    for (int ih = 0; ih < 3; ih++) {
        int clip_fails = 0, src_fails = 0, neg_fails = 0;
        double worst_pct = 0.0;
        char worst_ch = '?';
        int max_d = 0;

        for (size_t ic = 0; ic < strlen(chars); ic++) {
            unsigned long gid = FT_Get_Char_Index(ftf, (unsigned char)chars[ic]);
            if (!gid) continue;

            for (int iy = 0; iy < 8; iy++) {
                for (int ix = 0; ix < 8; ix++) {
                    double x = 16.0 + ix / 8.0;
                    double y = 32.0 + iy / 8.0;
                    cairo_glyph_t g = { gid, x, y };
                    int md = 0;
                    double ia = 0, ib = 0;

                    /* OVER unclipped vs OVER non-rectangular clip */
                    render_glyphs(s1, face, 14.0, CAIRO_ANTIALIAS_GRAY, hstyles[ih], CAIRO_HINT_METRICS_OFF,
                                  CAIRO_OPERATOR_OVER, &g, 1, 1,1,1,1, 0,0,0,0, 0,0, 0);
                    render_glyphs(s2, face, 14.0, CAIRO_ANTIALIAS_GRAY, hstyles[ih], CAIRO_HINT_METRICS_OFF,
                                  CAIRO_OPERATOR_OVER, &g, 1, 1,1,1,1, 0,0,0,0, 0,0, 1);
                    if (compare_surfaces(s1, s2, 0, W, 0, H, &md, &ia, &ib)) {
                        clip_fails++;
                        if (md > max_d) max_d = md;
                        double pct = ia > 0 ? 100.0 * (ib - ia) / ia : 0.0;
                        if (pct < worst_pct) { worst_pct = pct; worst_ch = chars[ic]; }
                    }

                    /* OVER unclipped vs SOURCE masked */
                    render_glyphs(s2, face, 14.0, CAIRO_ANTIALIAS_GRAY, hstyles[ih], CAIRO_HINT_METRICS_OFF,
                                  CAIRO_OPERATOR_SOURCE, &g, 1, 1,1,1,1, 0,0,0,0, 0,0, 0);
                    if (compare_surfaces(s1, s2, 0, W, 0, H, &md, &ia, &ib)) {
                        src_fails++;
                        if (md > max_d) max_d = md;
                    }

                    /* Negative coordinates (device_offset = +32,+48) */
                    cairo_glyph_t gn = { gid, -16.0 - ix / 8.0, -16.0 - iy / 8.0 };
                    render_glyphs(s1, face, 14.0, CAIRO_ANTIALIAS_GRAY, hstyles[ih], CAIRO_HINT_METRICS_OFF,
                                  CAIRO_OPERATOR_OVER, &gn, 1, 1,1,1,1, 0,0,0,0, 32,48, 0);
                    render_glyphs(s2, face, 14.0, CAIRO_ANTIALIAS_GRAY, hstyles[ih], CAIRO_HINT_METRICS_OFF,
                                  CAIRO_OPERATOR_OVER, &gn, 1, 1,1,1,1, 0,0,0,0, 32,48, 1);
                    if (compare_surfaces(s1, s2, 0, W, 0, H, &md, &ia, &ib)) {
                        neg_fails++;
                        if (md > max_d) max_d = md;
                    }
                }
            }
        }
        printf("  GRAY %-6s HM_OFF: pos_clip=%3d  pos_SOURCE=%3d  neg_clip=%3d  max_diff=%3d  worst='%c' (%.2f%%)\n",
               hs_names[ih], clip_fails, src_fails, neg_fails, max_d, worst_ch, worst_pct);
        total_fails += clip_fails + src_fails + neg_fails;
    }

    /* 2. Overlapping CAIRO_OPERATOR_OVER (translucent alpha=0.5) under SLIGHT + HM_OFF */
    {
        unsigned long gidH = FT_Get_Char_Index(ftf, 'H');
        int ov_fails = 0, md = 0;
        for (int iy = 0; iy < 8; iy++) {
            for (int ix = 0; ix < 8; ix++) {
                cairo_glyph_t gs[2] = {
                    { gidH, 16.0 + ix / 8.0, 32.0 + iy / 8.0 },
                    { gidH, 20.0 + ix / 8.0, 32.0 + iy / 8.0 }
                };
                /* Single glyph reference on non-overlapping left side (x=14..18) vs overlapping pair */
                render_glyphs(s1, face, 14.0, CAIRO_ANTIALIAS_GRAY, CAIRO_HINT_STYLE_SLIGHT, CAIRO_HINT_METRICS_OFF,
                              CAIRO_OPERATOR_OVER, &gs[0], 1, 1,1,1,0.5, 0,0,0,0, 0,0, 0);
                render_glyphs(s2, face, 14.0, CAIRO_ANTIALIAS_GRAY, CAIRO_HINT_STYLE_SLIGHT, CAIRO_HINT_METRICS_OFF,
                              CAIRO_OPERATOR_OVER, gs, 2, 1,1,1,0.5, 0,0,0,0, 0,0, 0);
                int d = 0;
                if (compare_surfaces(s1, s2, 14, 19, 0, H, &d, NULL, NULL)) {
                    ov_fails++;
                    if (d > md) md = d;
                }
            }
        }
        printf("  GRAY SLIGHT HM_OFF overlapping translucent OVER (64 phases): fails=%d max_diff=%d\n", ov_fails, md);
        total_fails += ov_fails;
    }

    /* 3. CAIRO_OPERATOR_SOURCE semantics on pre-filled opaque RED background */
    {
        unsigned long gidH = FT_Get_Char_Index(ftf, 'H');
        int sem_fails = 0;
        for (int ix = 0; ix < 8; ix++) {
            cairo_glyph_t g = { gidH, 16.0 + ix / 8.0, 32.5 };
            render_glyphs(s1, face, 14.0, CAIRO_ANTIALIAS_GRAY, CAIRO_HINT_STYLE_SLIGHT, CAIRO_HINT_METRICS_OFF,
                          CAIRO_OPERATOR_SOURCE, &g, 1, 1,1,1,0.5, 1,0,0,1, 0,0, 0);
            render_glyphs(s2, face, 14.0, CAIRO_ANTIALIAS_GRAY, CAIRO_HINT_STYLE_SLIGHT, CAIRO_HINT_METRICS_OFF,
                          CAIRO_OPERATOR_SOURCE, &g, 1, 1,1,1,0.5, 1,0,0,1, 0,0, 1);
            int md = 0;
            if (compare_surfaces(s1, s2, 0, W, 0, H, &md, NULL, NULL))
                sem_fails++;
            /* Also ensure background alpha outside glyph wasn't cleared to 0 */
            const uint8_t *d1 = cairo_image_surface_get_data(s1);
            int st = cairo_image_surface_get_stride(s1);
            if (d1[0 * st + 0 * 4 + 3] != 255) sem_fails++;
        }
        printf("  CAIRO_OPERATOR_SOURCE on opaque red BG semantics (8 phases): fails=%d\n", sem_fails);
        total_fails += sem_fails;
    }

    /* 4. CAIRO_ANTIALIAS_SUBPIXEL (RGB LCD) overlapping OVER outer LCD filter column */
    {
        unsigned long gidH = FT_Get_Char_Index(ftf, 'H');
        int lcd_fails = 0, md = 0;
        for (int ix = 0; ix < 8; ix++) {
            cairo_glyph_t gs[2] = {
                { gidH, 16.0 + ix / 8.0, 32.0 },
                { gidH, 21.0 + ix / 8.0, 32.0 }
            };
            render_glyphs(r1, face, 14.0, CAIRO_ANTIALIAS_SUBPIXEL, CAIRO_HINT_STYLE_NONE, CAIRO_HINT_METRICS_ON,
                          CAIRO_OPERATOR_OVER, &gs[0], 1, 1,1,1,1, 0,0,0,1, 0,0, 0);
            render_glyphs(r2, face, 14.0, CAIRO_ANTIALIAS_SUBPIXEL, CAIRO_HINT_STYLE_NONE, CAIRO_HINT_METRICS_ON,
                          CAIRO_OPERATOR_OVER, gs, 2, 1,1,1,1, 0,0,0,1, 0,0, 0);
            int d = 0;
            if (compare_surfaces(r1, r2, 14, 18, 0, H, &d, NULL, NULL)) {
                lcd_fails++;
                if (d > md) md = d;
            }
        }
        printf("  SUBPIXEL RGB LCD overlapping OVER outer-column (8 phases): fails=%d max_diff=%d\n", lcd_fails, md);
        total_fails += lcd_fails;
    }

    /* 5. Public cairo_scaled_font_glyph_extents() linearity under HINT_METRICS_OFF */
    {
        unsigned long gidH = FT_Get_Char_Index(ftf, 'H');
        cairo_font_options_t *opt = cairo_font_options_create();
        cairo_font_options_set_antialias(opt, CAIRO_ANTIALIAS_GRAY);
        cairo_font_options_set_hint_style(opt, CAIRO_HINT_STYLE_SLIGHT);
        cairo_font_options_set_hint_metrics(opt, CAIRO_HINT_METRICS_OFF);
        cairo_matrix_t fm1, fm2, id;
        cairo_matrix_init_scale(&fm1, 14.0, 14.0);
        cairo_matrix_init_scale(&fm2, 28.0, 28.0);
        cairo_matrix_init_identity(&id);
        cairo_scaled_font_t *sf1 = cairo_scaled_font_create(face, &fm1, &id, opt);
        cairo_scaled_font_t *sf2 = cairo_scaled_font_create(face, &fm2, &id, opt);
        cairo_glyph_t g = { gidH, 0.0, 0.0 };
        cairo_text_extents_t e1, e2;
        cairo_scaled_font_glyph_extents(sf1, &g, 1, &e1);
        cairo_scaled_font_glyph_extents(sf2, &g, 1, &e2);
        double adv_err = fabs(e2.x_advance - 2.0 * e1.x_advance);
        double h_err = fabs(e2.height - 2.0 * e1.height);
        int lin_fail = (adv_err > 1e-6 || h_err > 1e-6);
        printf("  Public HINT_METRICS_OFF linearity (14 vs 28px): adv_err=%.2e h_err=%.2e %s\n",
               adv_err, h_err, lin_fail ? "FAIL" : "PASS");
        total_fails += lin_fail;
        cairo_scaled_font_destroy(sf1);
        cairo_scaled_font_destroy(sf2);
        cairo_font_options_destroy(opt);
    }

    cairo_surface_destroy(s1);
    cairo_surface_destroy(s2);
    cairo_surface_destroy(r1);
    cairo_surface_destroy(r2);
    cairo_font_face_destroy(face);
    return total_fails;
}

int main(int argc, char **argv)
{
    printf("Cairo runtime version: %s\n", cairo_version_string());

    FT_Library ft;
    if (FT_Init_FreeType(&ft) != 0) {
        fprintf(stderr, "FT_Init_FreeType failed\n");
        return 1;
    }

    FT_Int maj, min, pat;
    FT_Library_Version(ft, &maj, &min, &pat);
    printf("FreeType runtime version: %d.%d.%d\n", maj, min, pat);

    int total_fails = 0;

    FT_Face synth_face = NULL;
    if (FT_New_Memory_Face(ft, SYNTHETIC_TEST_FONT_TTF,
                           (FT_Long)sizeof(SYNTHETIC_TEST_FONT_TTF), 0, &synth_face) != 0) {
        fprintf(stderr, "FT_New_Memory_Face failed\n");
        return 1;
    }
    total_fails += run_suite("Embedded Synthetic TrueType Font (1064 bytes, 1000 UPM)", synth_face, "HOTI-ox");
    FT_Done_Face(synth_face);

    for (int i = 1; i < argc; i++) {
        FT_Face ext_face = NULL;
        if (FT_New_Face(ft, argv[i], 0, &ext_face) == 0) {
            total_fails += run_suite(argv[i], ext_face, "HOTI-oxeag");
            FT_Done_Face(ext_face);
        } else {
            fprintf(stderr, "Warning: could not open optional font %s\n", argv[i]);
        }
    }

    FT_Done_FreeType(ft);
    printf("\nTOTAL FAILURES: %d (%s)\n", total_fails, total_fails == 0 ? "PASS" : "FAIL");
    return total_fails == 0 ? 0 : 2;
}
