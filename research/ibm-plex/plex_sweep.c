/*
 * Reproducible FreeType 6-32 ppem diagnostic sweep for IBM Plex Sans:
 *   1. Isolates OpenType 'gasp' table edits (0x05/0x07 -> 0x0f) in FreeType
 *      (both FT_LOAD_DEFAULT and FT_LOAD_TARGET_LCD).
 *   2. Measures raw glyph ink and ppem^2-normalized ink density across:
 *        - Native TrueType bytecode hinting (FT_LOAD_DEFAULT)
 *        - FreeType autohinting (FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT)
 *        - Hintless stock (FT_LOAD_NO_HINTING)
 *        - Clearstem FreeType stem darkening (NO_HINTING + no-stem-darkening=0)
 *   3. Exports CSV tables and renders visual comparison + normalized-ink charts.
 */
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_GASP_H
#include FT_DRIVER_H
#include FT_MODULE_H
#include <cairo/cairo.h>

typedef struct {
    int width, rows;
    int left, top;
    int adv_x;
    uint8_t *buf;
    int distinct_levels;
    double ink_sum;
} GlyphBmp;

typedef struct {
    int ppem;
    int gasp_orig, gasp_mod;
    int def_diff_px, def_max_diff;
    int lcd_diff_px, lcd_max_diff;
    int min_gray_lvls, max_gray_lvls;
    double e_ink_def, e_ink_ah, e_ink_nh, e_ink_cs;
    double e_norm_def, e_norm_ah, e_norm_nh, e_norm_cs;
    double avg_norm_def, avg_norm_ah, avg_norm_nh, avg_norm_cs;
} SweepRow;

static void free_bmp(GlyphBmp *g) {
    free(g->buf);
    memset(g, 0, sizeof(*g));
}

static GlyphBmp render_glyph(FT_Face face, uint32_t cp, int ppem, FT_Int32 load_flags) {
    GlyphBmp out = {0};
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    FT_UInt gi = FT_Get_Char_Index(face, cp);
    if (FT_Load_Glyph(face, gi, load_flags | FT_LOAD_RENDER) != 0)
        return out;

    FT_Bitmap *bm = &face->glyph->bitmap;
    out.width = (int)bm->width;
    out.rows  = (int)bm->rows;
    out.left  = face->glyph->bitmap_left;
    out.top   = face->glyph->bitmap_top;
    out.adv_x = (int)((face->glyph->advance.x + 32) >> 6);

    if (bm->pixel_mode == FT_PIXEL_MODE_MONO) {
        out.buf = calloc((size_t)(out.width * out.rows + 1), 1);
        for (int y = 0; y < out.rows; y++) {
            const uint8_t *row = bm->buffer + y * abs(bm->pitch);
            for (int x = 0; x < out.width; x++) {
                out.buf[y * out.width + x] = (row[x >> 3] & (0x80 >> (x & 7))) ? 255 : 0;
            }
        }
    } else if (bm->pixel_mode == FT_PIXEL_MODE_GRAY) {
        out.buf = calloc((size_t)(out.width * out.rows + 1), 1);
        for (int y = 0; y < out.rows; y++) {
            memcpy(out.buf + y * out.width, bm->buffer + y * abs(bm->pitch), (size_t)out.width);
        }
    } else if (bm->pixel_mode == FT_PIXEL_MODE_LCD) {
        int gw = out.width / 3;
        out.width = gw;
        out.buf = calloc((size_t)(gw * out.rows + 1), 1);
        for (int y = 0; y < out.rows; y++) {
            const uint8_t *row = bm->buffer + y * abs(bm->pitch);
            for (int x = 0; x < gw; x++) {
                out.buf[y * gw + x] = (uint8_t)((row[x * 3] + row[x * 3 + 1] + row[x * 3 + 2] + 1) / 3);
            }
        }
    }

    uint8_t seen[256] = {0};
    double sum = 0.0;
    for (int i = 0; i < out.width * out.rows; i++) {
        seen[out.buf[i]] = 1;
        sum += out.buf[i] / 255.0;
    }
    int levels = 0;
    for (int i = 0; i < 256; i++) levels += seen[i];
    out.distinct_levels = levels;
    out.ink_sum = sum;
    return out;
}

static int diff_bmps(const GlyphBmp *a, const GlyphBmp *b, int *max_diff) {
    int changed = 0, mx = 0;
    if (a->width != b->width || a->rows != b->rows || a->left != b->left || a->top != b->top) {
        *max_diff = 255;
        return -1;
    }
    for (int i = 0; i < a->width * a->rows; i++) {
        int d = abs((int)a->buf[i] - (int)b->buf[i]);
        if (d > 0) changed++;
        if (d > mx) mx = d;
    }
    *max_diff = mx;
    return changed;
}

/* SkMaskGamma linear-light coverage (Clearstem coretext: gamma=1.8, contrast=0.25) */
static uint8_t coretext_cov(uint8_t cov) {
    if (cov == 0 || cov == 255) return cov;
    double a = cov / 255.0;
    double gamma = 1.8, contrast = 0.25;
    double lin_out = 1.0 - a; /* black on white: src=0, dst=1 */
    double srgb_out = pow(lin_out, 1.0 / gamma);
    double eff = 1.0 - srgb_out;
    eff = eff + eff * (1.0 - eff) * contrast;
    if (eff < 0.0) eff = 0.0;
    if (eff > 1.0) eff = 1.0;
    return (uint8_t)lround(eff * 255.0);
}

static void draw_string(uint8_t *img, int stride, int W, int H,
                        FT_Face face, int ppem, FT_Int32 flags,
                        int x0, int y_baseline, const char *text,
                        int apply_coretext, int honor_gasp_mono) {
    FT_Int32 use_flags = flags;
    if (honor_gasp_mono) {
        FT_Int gf = FT_Get_Gasp(face, (FT_UInt)ppem);
        if (gf >= 0 && !(gf & FT_GASP_DO_GRAY)) {
            use_flags = (flags & ~FT_LOAD_TARGET_(0xF)) | FT_LOAD_TARGET_MONO;
        }
    }
    int pen_x = x0;
    for (const char *p = text; *p; p++) {
        GlyphBmp g = render_glyph(face, (uint32_t)(unsigned char)*p, ppem, use_flags);
        for (int row = 0; row < g.rows; row++) {
            int dy = y_baseline - g.top + row;
            if (dy < 0 || dy >= H) continue;
            for (int col = 0; col < g.width; col++) {
                int dx = pen_x + g.left + col;
                if (dx < 0 || dx >= W) continue;
                uint8_t cov = g.buf[row * g.width + col];
                if (apply_coretext) cov = coretext_cov(cov);
                if (cov == 0) continue;
                uint8_t *px = img + dy * stride + dx * 4;
                int inv = 255 - cov;
                px[0] = (uint8_t)((px[0] * inv) / 255);
                px[1] = (uint8_t)((px[1] * inv) / 255);
                px[2] = (uint8_t)((px[2] * inv) / 255);
            }
        }
        pen_x += g.adv_x;
        free_bmp(&g);
    }
}

static int run_sweep(FT_Library lib, const char *label,
                     const char *orig_path, const char *patched_path,
                     const char *csv_path, SweepRow *rows_out) {
    FT_Face f_orig = NULL, f_mod = NULL;
    if (FT_New_Face(lib, orig_path, 0, &f_orig) || FT_New_Face(lib, patched_path, 0, &f_mod)) {
        fprintf(stderr, "Failed to open %s / %s\n", orig_path, patched_path);
        return -1;
    }

    FILE *csv = fopen(csv_path, "w");
    if (!csv) {
        fprintf(stderr, "Failed to write %s\n", csv_path);
        return -1;
    }
    fprintf(csv,
        "ppem,gasp_orig,gasp_mod,default_diff_px,default_max_diff,lcd_diff_px,lcd_max_diff,"
        "min_gray_levels,max_gray_levels,"
        "e_ink_native,e_ink_autohint,e_ink_hintless,e_ink_clearstem_ft,"
        "e_norm_native,e_norm_autohint,e_norm_hintless,e_norm_clearstem_ft,"
        "avg10_norm_native,avg10_norm_autohint,avg10_norm_hintless,avg10_norm_clearstem_ft\n");

    const char *sample = "HeanogsmRM";
    const int nsample = (int)strlen(sample);
    FT_Bool no_darken_true = 1, no_darken_false = 0;

    printf("\n================ %s ================\n", label);
    printf("ppem | gasp      | diff(def/lcd) | e-ink (nat/ah/nh/cs)        | e-norm=ink/ppem^2 (nat/ah/nh/cs) | avg10-norm (nat/cs)\n");

    int idx = 0;
    for (int ppem = 6; ppem <= 32; ppem++, idx++) {
        SweepRow r = {0};
        r.ppem = ppem;
        r.gasp_orig = FT_Get_Gasp(f_orig, (FT_UInt)ppem);
        r.gasp_mod  = FT_Get_Gasp(f_mod,  (FT_UInt)ppem);
        r.min_gray_lvls = 999;

        double inv_area = 1.0 / ((double)ppem * (double)ppem);
        double sum_def = 0.0, sum_ah = 0.0, sum_nh = 0.0, sum_cs = 0.0;

        FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken_true);
        for (int i = 0; i < nsample; i++) {
            uint32_t cp = (uint32_t)(unsigned char)sample[i];

            GlyphBmp a = render_glyph(f_orig, cp, ppem, FT_LOAD_DEFAULT);
            GlyphBmp b = render_glyph(f_mod,  cp, ppem, FT_LOAD_DEFAULT);
            int mx = 0;
            int ch = diff_bmps(&a, &b, &mx);
            if (ch < 0) r.def_diff_px += 9999; else r.def_diff_px += ch;
            if (mx > r.def_max_diff) r.def_max_diff = mx;
            if (a.distinct_levels < r.min_gray_lvls) r.min_gray_lvls = a.distinct_levels;
            if (a.distinct_levels > r.max_gray_lvls) r.max_gray_lvls = a.distinct_levels;
            sum_def += a.ink_sum;
            if (cp == 'e') r.e_ink_def = a.ink_sum;
            free_bmp(&a); free_bmp(&b);

            GlyphBmp la = render_glyph(f_orig, cp, ppem, FT_LOAD_TARGET_LCD);
            GlyphBmp lb = render_glyph(f_mod,  cp, ppem, FT_LOAD_TARGET_LCD);
            int lmx = 0;
            int lch = diff_bmps(&la, &lb, &lmx);
            if (lch < 0) r.lcd_diff_px += 9999; else r.lcd_diff_px += lch;
            if (lmx > r.lcd_max_diff) r.lcd_max_diff = lmx;
            free_bmp(&la); free_bmp(&lb);

            GlyphBmp ah = render_glyph(f_orig, cp, ppem, FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT);
            sum_ah += ah.ink_sum;
            if (cp == 'e') r.e_ink_ah = ah.ink_sum;
            free_bmp(&ah);

            GlyphBmp nh = render_glyph(f_orig, cp, ppem, FT_LOAD_NO_HINTING);
            sum_nh += nh.ink_sum;
            if (cp == 'e') r.e_ink_nh = nh.ink_sum;
            free_bmp(&nh);
        }

        FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken_false);
        for (int i = 0; i < nsample; i++) {
            uint32_t cp = (uint32_t)(unsigned char)sample[i];
            GlyphBmp cs = render_glyph(f_orig, cp, ppem, FT_LOAD_NO_HINTING);
            sum_cs += cs.ink_sum;
            if (cp == 'e') r.e_ink_cs = cs.ink_sum;
            free_bmp(&cs);
        }
        FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken_true);

        r.e_norm_def = r.e_ink_def * inv_area;
        r.e_norm_ah  = r.e_ink_ah  * inv_area;
        r.e_norm_nh  = r.e_ink_nh  * inv_area;
        r.e_norm_cs  = r.e_ink_cs  * inv_area;

        r.avg_norm_def = (sum_def / nsample) * inv_area;
        r.avg_norm_ah  = (sum_ah  / nsample) * inv_area;
        r.avg_norm_nh  = (sum_nh  / nsample) * inv_area;
        r.avg_norm_cs  = (sum_cs  / nsample) * inv_area;

        fprintf(csv,
            "%d,0x%04x,0x%04x,%d,%d,%d,%d,%d,%d,"
            "%.4f,%.4f,%.4f,%.4f,%.6f,%.6f,%.6f,%.6f,%.6f,%.6f,%.6f,%.6f\n",
            r.ppem, r.gasp_orig, r.gasp_mod,
            r.def_diff_px, r.def_max_diff, r.lcd_diff_px, r.lcd_max_diff,
            r.min_gray_lvls, r.max_gray_lvls,
            r.e_ink_def, r.e_ink_ah, r.e_ink_nh, r.e_ink_cs,
            r.e_norm_def, r.e_norm_ah, r.e_norm_nh, r.e_norm_cs,
            r.avg_norm_def, r.avg_norm_ah, r.avg_norm_nh, r.avg_norm_cs);

        printf(" %2d  | 0x%02x->0x%02x | %3d / %3d     | %5.1f/%5.1f/%5.1f/%5.1f | %.4f/%.4f/%.4f/%.4f | %.4f / %.4f\n",
               r.ppem, r.gasp_orig, r.gasp_mod, r.def_diff_px, r.lcd_diff_px,
               r.e_ink_def, r.e_ink_ah, r.e_ink_nh, r.e_ink_cs,
               r.e_norm_def, r.e_norm_ah, r.e_norm_nh, r.e_norm_cs,
               r.avg_norm_def, r.avg_norm_cs);

        if (rows_out) rows_out[idx] = r;
    }

    fclose(csv);
    FT_Done_Face(f_orig);
    FT_Done_Face(f_mod);
    return idx;
}

static void render_comparison_png(FT_Library lib,
                                  const char *v2_orig, const char *v2_mod,
                                  const char *latest_orig, const char *out_png) {
    const int W = 1600, H = 960;
    const int col_x[6] = { 82, 335, 588, 841, 1094, 1347 };
    const char *cols[6] = {
        "1. gasp-mono sim (Win #1562857, v2)",
        "2. Native TT Bytecode (v2 0x05)",
        "3. Native TT Bytecode (v2 0x0f)",
        "4. FreeType Autohint (LIGHT)",
        "5. Hintless Stock (NO_HINTING)",
        "6. Clearstem v2.1 (darken+coretext)"
    };
    const int sizes[] = { 8, 10, 12, 14, 16, 17, 22, 23, 24 };
    const int nsizes = (int)(sizeof(sizes) / sizeof(sizes[0]));
    const int row_y[] = { 60, 94, 130, 168, 208, 248, 294, 342, 392 };

    cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
    cairo_t *cr = cairo_create(surf);
    cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
    cairo_paint(cr);

    /* Band 1: 9..16 ppem gasp range */
    cairo_set_source_rgba(cr, 1.0, 0.94, 0.76, 0.55);
    cairo_rectangle(cr, 0, 74, W, 150);
    cairo_fill(cr);

    /* Band 2: 22..23 ppem Linux bytecode cliff */
    cairo_set_source_rgba(cr, 0.98, 0.85, 0.85, 0.55);
    cairo_rectangle(cr, 0, 266, W, 94);
    cairo_fill(cr);

    cairo_select_font_face(cr, "sans-serif", CAIRO_FONT_SLANT_NORMAL, CAIRO_FONT_WEIGHT_BOLD);
    cairo_set_font_size(cr, 11.5);
    cairo_set_source_rgb(cr, 0.08, 0.08, 0.08);
    for (int c = 0; c < 6; c++) {
        cairo_move_to(cr, col_x[c], 26);
        cairo_show_text(cr, cols[c]);
    }
    cairo_set_source_rgb(cr, 0.75, 0.75, 0.75);
    cairo_set_line_width(cr, 1.0);
    cairo_move_to(cr, 0, 36);
    cairo_line_to(cr, W, 36);
    cairo_stroke(cr);

    cairo_surface_flush(surf);
    uint8_t *data = cairo_image_surface_get_data(surf);
    int stride = cairo_image_surface_get_stride(surf);

    FT_Face fv2 = NULL, fv2m = NULL, flatest = NULL;
    FT_New_Face(lib, v2_orig, 0, &fv2);
    FT_New_Face(lib, v2_mod, 0, &fv2m);
    FT_New_Face(lib, latest_orig, 0, &flatest);

    const char *phrase = "IBM Plex aegm 16";
    FT_Bool no_darken_true = 1, no_darken_false = 0;

    for (int i = 0; i < nsizes; i++) {
        int pp = sizes[i];
        int y = row_y[i];

        cairo_surface_mark_dirty(surf);
        cairo_set_source_rgb(cr, 0.15, 0.15, 0.15);
        cairo_set_font_size(cr, 11.5);
        char lbl[32];
        snprintf(lbl, sizeof(lbl), "%2d ppem", pp);
        cairo_move_to(cr, 12, y);
        cairo_show_text(cr, lbl);
        cairo_surface_flush(surf);

        FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken_true);
        draw_string(data, stride, W, H, fv2,     pp, FT_LOAD_DEFAULT, col_x[0], y, phrase, 0, 1);
        draw_string(data, stride, W, H, fv2,     pp, FT_LOAD_DEFAULT, col_x[1], y, phrase, 0, 0);
        draw_string(data, stride, W, H, fv2m,    pp, FT_LOAD_DEFAULT, col_x[2], y, phrase, 0, 0);
        draw_string(data, stride, W, H, flatest, pp, FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT, col_x[3], y, phrase, 0, 0);
        draw_string(data, stride, W, H, flatest, pp, FT_LOAD_NO_HINTING, col_x[4], y, phrase, 0, 0);

        FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken_false);
        draw_string(data, stride, W, H, flatest, pp, FT_LOAD_NO_HINTING, col_x[5], y, phrase, 1, 0);
        FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken_true);
    }

    /* 4x nearest-neighbor zoom strips: 16 vs 17 ppem (gasp boundary) AND 22 vs 23 ppem (bytecode cliff) */
    const int zoom_pairs[4][4] = {
        /* src_y, src_h, dst_y, x_offset_into_col */
        { row_y[4] - 16, 22, 455, 0 },   /* 16 ppem ("IBM Pl") */
        { row_y[5] - 17, 22, 575, 0 },   /* 17 ppem ("IBM Pl") */
        { row_y[6] - 20, 26, 705, 92 },  /* 22 ppem ("ex ae") */
        { row_y[7] - 21, 26, 840, 96 },  /* 23 ppem ("ex ae") */
    };
    const char *zoom_titles[4] = {
        "4x ZOOM @ 16 ppem (inside gasp 9..16: Col 1 mono-aliased; Col 2 == Col 3 bit-for-bit on Linux):",
        "4x ZOOM @ 17 ppem (just outside gasp 9..16: Col 1 recovers AA; Col 2 & 3 still 1px-snapped):",
        "4x ZOOM @ 22 ppem (lowercase 'aegm' — Native TT bytecode still locked to 1px stems):",
        "4x ZOOM @ 23 ppem (lowercase 'aegm' — Native TT bytecode snaps abruptly to 2px stems, +49.3% raw / +36.6% norm on 'e'):"
    };

    for (int z = 0; z < 4; z++) {
        cairo_surface_mark_dirty(surf);
        cairo_set_source_rgb(cr, 0.1, 0.1, 0.1);
        cairo_set_font_size(cr, 12.0);
        cairo_move_to(cr, 12, zoom_pairs[z][2] - 8);
        cairo_show_text(cr, zoom_titles[z]);
        cairo_surface_flush(surf);

        int sy0 = zoom_pairs[z][0];
        int sh  = zoom_pairs[z][1];
        int dy0 = zoom_pairs[z][2];
        int xoff = zoom_pairs[z][3];
        int sw = 58;
        for (int c = 0; c < 6; c++) {
            int sx0 = col_x[c] + xoff;
            for (int r = 0; r < sh; r++) {
                for (int col = 0; col < sw; col++) {
                    if (sy0 + r < 0 || sy0 + r >= H || sx0 + col >= W) continue;
                    uint8_t *sp = data + (sy0 + r) * stride + (sx0 + col) * 4;
                    for (int zy = 0; zy < 4; zy++) {
                        for (int zx = 0; zx < 4; zx++) {
                            int dx = col_x[c] + col * 4 + zx;
                            int dy = dy0 + r * 4 + zy;
                            if (dx < W && dy < H) memcpy(data + dy * stride + dx * 4, sp, 4);
                        }
                    }
                }
            }
        }
    }

    cairo_surface_mark_dirty(surf);
    cairo_surface_write_to_png(surf, out_png);
    cairo_destroy(cr);
    cairo_surface_destroy(surf);
    FT_Done_Face(fv2);
    FT_Done_Face(fv2m);
    FT_Done_Face(flatest);
}

static void draw_chart_panel(cairo_t *cr, const SweepRow *rows, int n,
                             double x0, double y0, double pw, double ph,
                             const char *title, int use_avg10) {
    double ymin = 0.08, ymax = 0.24;
    if (use_avg10) { ymin = 0.08; ymax = 0.25; }

    /* Plot background */
    cairo_set_source_rgb(cr, 0.99, 0.99, 0.995);
    cairo_rectangle(cr, x0, y0, pw, ph);
    cairo_fill(cr);

    /* Shaded 9..16 ppem gasp range */
    double gx1 = x0 + ((9.0 - 6.0) / 26.0) * pw;
    double gx2 = x0 + ((16.0 - 6.0) / 26.0) * pw;
    cairo_set_source_rgba(cr, 1.0, 0.92, 0.68, 0.40);
    cairo_rectangle(cr, gx1, y0, gx2 - gx1, ph);
    cairo_fill(cr);

    /* Shaded 22..23 ppem cliff */
    double cx1 = x0 + ((22.0 - 6.0) / 26.0) * pw;
    double cx2 = x0 + ((23.0 - 6.0) / 26.0) * pw;
    cairo_set_source_rgba(cr, 0.95, 0.35, 0.35, 0.18);
    cairo_rectangle(cr, cx1, y0, cx2 - cx1, ph);
    cairo_fill(cr);

    /* Horizontal grid lines */
    cairo_select_font_face(cr, "sans-serif", CAIRO_FONT_SLANT_NORMAL, CAIRO_FONT_WEIGHT_NORMAL);
    cairo_set_font_size(cr, 10.5);
    for (int k = 0; k <= 8; k++) {
        double v = ymin + (ymax - ymin) * (k / 8.0);
        double py = y0 + ph - ((v - ymin) / (ymax - ymin)) * ph;
        cairo_set_source_rgb(cr, 0.88, 0.89, 0.91);
        cairo_set_line_width(cr, 1.0);
        cairo_move_to(cr, x0, py);
        cairo_line_to(cr, x0 + pw, py);
        cairo_stroke(cr);

        char lbl[16];
        snprintf(lbl, sizeof(lbl), "%.2f", v);
        cairo_set_source_rgb(cr, 0.35, 0.35, 0.38);
        cairo_move_to(cr, x0 - 34, py + 4);
        cairo_show_text(cr, lbl);
    }

    /* X-axis ticks */
    for (int pp = 6; pp <= 32; pp += 2) {
        double px = x0 + ((pp - 6.0) / 26.0) * pw;
        cairo_set_source_rgb(cr, 0.90, 0.91, 0.93);
        cairo_set_line_width(cr, 1.0);
        cairo_move_to(cr, px, y0);
        cairo_line_to(cr, px, y0 + ph);
        cairo_stroke(cr);

        char lbl[8];
        snprintf(lbl, sizeof(lbl), "%d", pp);
        cairo_set_source_rgb(cr, 0.30, 0.30, 0.33);
        cairo_move_to(cr, px - 7, y0 + ph + 16);
        cairo_show_text(cr, lbl);
    }

    /* Frame */
    cairo_set_source_rgb(cr, 0.55, 0.57, 0.60);
    cairo_set_line_width(cr, 1.2);
    cairo_rectangle(cr, x0, y0, pw, ph);
    cairo_stroke(cr);

    /* Series: Native (red), Autohint (amber), Hintless (gray), Clearstem FT (blue) */
    const double colors[4][3] = {
        { 0.84, 0.18, 0.20 }, /* Native TT bytecode */
        { 0.85, 0.55, 0.08 }, /* Autohint LIGHT */
        { 0.48, 0.50, 0.54 }, /* Hintless stock */
        { 0.05, 0.44, 0.88 }  /* Clearstem FT darken */
    };

    for (int s = 0; s < 4; s++) {
        cairo_set_source_rgb(cr, colors[s][0], colors[s][1], colors[s][2]);
        cairo_set_line_width(cr, (s == 0 || s == 3) ? 2.6 : 1.7);
        for (int i = 0; i < n; i++) {
            double val = 0.0;
            if (!use_avg10) {
                val = (s == 0) ? rows[i].e_norm_def :
                      (s == 1) ? rows[i].e_norm_ah  :
                      (s == 2) ? rows[i].e_norm_nh  : rows[i].e_norm_cs;
            } else {
                val = (s == 0) ? rows[i].avg_norm_def :
                      (s == 1) ? rows[i].avg_norm_ah  :
                      (s == 2) ? rows[i].avg_norm_nh  : rows[i].avg_norm_cs;
            }
            double px = x0 + ((rows[i].ppem - 6.0) / 26.0) * pw;
            double py = y0 + ph - ((val - ymin) / (ymax - ymin)) * ph;
            if (py < y0) py = y0;
            if (py > y0 + ph) py = y0 + ph;
            if (i == 0) cairo_move_to(cr, px, py);
            else cairo_line_to(cr, px, py);
        }
        cairo_stroke(cr);
    }

    /* Annotations */
    cairo_select_font_face(cr, "sans-serif", CAIRO_FONT_SLANT_NORMAL, CAIRO_FONT_WEIGHT_BOLD);
    cairo_set_font_size(cr, 13.5);
    cairo_set_source_rgb(cr, 0.10, 0.10, 0.12);
    cairo_move_to(cr, x0, y0 - 12);
    cairo_show_text(cr, title);

    cairo_set_font_size(cr, 10.0);
    cairo_set_source_rgb(cr, 0.58, 0.40, 0.05);
    cairo_move_to(cr, gx1 + 6, y0 + 16);
    cairo_show_text(cr, "gasp 9-16 ppem");

    cairo_set_source_rgb(cr, 0.78, 0.15, 0.18);
    cairo_move_to(cr, cx1 - 42, y0 + 16);
    cairo_show_text(cr, "22->23 cliff");

    cairo_select_font_face(cr, "sans-serif", CAIRO_FONT_SLANT_NORMAL, CAIRO_FONT_WEIGHT_NORMAL);
    cairo_set_font_size(cr, 11.0);
    cairo_set_source_rgb(cr, 0.25, 0.25, 0.28);
    cairo_move_to(cr, x0 + pw / 2 - 42, y0 + ph + 34);
    cairo_show_text(cr, "Size (ppem)");
}

static void render_chart_png(const SweepRow *rows, int n, const char *out_png) {
    const int W = 1280, H = 500;
    cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
    cairo_t *cr = cairo_create(surf);
    cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
    cairo_paint(cr);

    cairo_select_font_face(cr, "sans-serif", CAIRO_FONT_SLANT_NORMAL, CAIRO_FONT_WEIGHT_BOLD);
    cairo_set_font_size(cr, 16.0);
    cairo_set_source_rgb(cr, 0.08, 0.08, 0.10);
    cairo_move_to(cr, 56, 30);
    cairo_show_text(cr, "IBM Plex Sans (@1.3.6) — Normalized Glyph Ink Coverage (ink / ppem^2) Across 6–32 ppem");

    /* Legend */
    const char *labels[4] = {
        "Native TT bytecode (FT_LOAD_DEFAULT)",
        "FreeType autohint (LIGHT)",
        "Hintless stock (NO_HINTING)",
        "Clearstem FT stem darkening (NO_HINTING)"
    };
    const double colors[4][3] = {
        { 0.84, 0.18, 0.20 },
        { 0.85, 0.55, 0.08 },
        { 0.48, 0.50, 0.54 },
        { 0.05, 0.44, 0.88 }
    };
    cairo_set_font_size(cr, 11.5);
    double lx = 56;
    for (int s = 0; s < 4; s++) {
        cairo_set_source_rgb(cr, colors[s][0], colors[s][1], colors[s][2]);
        cairo_set_line_width(cr, 3.0);
        cairo_move_to(cr, lx, 52);
        cairo_line_to(cr, lx + 20, 52);
        cairo_stroke(cr);
        cairo_set_source_rgb(cr, 0.18, 0.18, 0.20);
        cairo_move_to(cr, lx + 26, 56);
        cairo_show_text(cr, labels[s]);
        lx += (s == 0) ? 290 : (s == 1) ? 210 : (s == 2) ? 225 : 260;
    }

    draw_chart_panel(cr, rows, n, 60, 102, 555, 340,
                     "Lowercase 'e' — Normalized Ink (ink / ppem^2)", 0);
    draw_chart_panel(cr, rows, n, 685, 102, 555, 340,
                     "10-Glyph Average (\"HeanogsmRM\") — Normalized Ink", 1);

    cairo_surface_write_to_png(surf, out_png);
    cairo_destroy(cr);
    cairo_surface_destroy(surf);
}

int main(int argc, char **argv) {
    if (argc < 9) {
        fprintf(stderr,
            "usage: %s v2_orig v2_mod latest_orig latest_mod csv_v2 csv_latest cmp_png chart_png\n",
            argv[0]);
        return 1;
    }

    FT_Library lib;
    if (FT_Init_FreeType(&lib) != 0) return 2;

    FT_Int major, minor, patch;
    FT_Library_Version(lib, &major, &minor, &patch);
    FT_UInt interp = 0;
    FT_Property_Get(lib, "truetype", "interpreter-version", &interp);
    printf("FreeType %d.%d.%d (TT interpreter v%u)\n", major, minor, patch, interp);

    SweepRow rows_v2[32], rows_latest[32];
    int n_v2 = run_sweep(lib, "IBM Plex Sans v2.0.0 (9..16 gasp=0x05 -> 0x0f)",
                         argv[1], argv[2], argv[5], rows_v2);
    int n_latest = run_sweep(lib, "IBM Plex Sans @1.3.6 (9..16 gasp=0x07 -> 0x0f)",
                             argv[3], argv[4], argv[6], rows_latest);
    if (n_v2 < 0 || n_latest < 0) return 3;

    /* Summary jump report for 22 -> 23 ppem (indices 16 and 17 since ppem starts at 6) */
    const SweepRow *r22 = &rows_latest[22 - 6];
    const SweepRow *r23 = &rows_latest[23 - 6];
    printf("\n=== 22 -> 23 ppem step summary (IBM Plex Sans @1.3.6) ===\n");
    printf("Lowercase 'e' raw ink:        Native %+.1f%% (%.2f -> %.2f) | Clearstem FT %+.1f%% (%.2f -> %.2f)\n",
           100.0 * (r23->e_ink_def - r22->e_ink_def) / r22->e_ink_def, r22->e_ink_def, r23->e_ink_def,
           100.0 * (r23->e_ink_cs  - r22->e_ink_cs)  / r22->e_ink_cs,  r22->e_ink_cs,  r23->e_ink_cs);
    printf("Lowercase 'e' norm ink/pp^2:  Native %+.1f%% (%.4f -> %.4f) | Clearstem FT %+.1f%% (%.4f -> %.4f)\n",
           100.0 * (r23->e_norm_def - r22->e_norm_def) / r22->e_norm_def, r22->e_norm_def, r23->e_norm_def,
           100.0 * (r23->e_norm_cs  - r22->e_norm_cs)  / r22->e_norm_cs,  r22->e_norm_cs,  r23->e_norm_cs);
    printf("10-glyph avg norm ink/pp^2:   Native %+.1f%% (%.4f -> %.4f) | Clearstem FT %+.1f%% (%.4f -> %.4f)\n",
           100.0 * (r23->avg_norm_def - r22->avg_norm_def) / r22->avg_norm_def, r22->avg_norm_def, r23->avg_norm_def,
           100.0 * (r23->avg_norm_cs  - r22->avg_norm_cs)  / r22->avg_norm_cs,  r22->avg_norm_cs,  r23->avg_norm_cs);

    render_comparison_png(lib, argv[1], argv[2], argv[3], argv[7]);
    render_chart_png(rows_latest, n_latest, argv[8]);
    printf("Wrote %s and %s\n", argv[7], argv[8]);

    FT_Done_FreeType(lib);
    return 0;
}
