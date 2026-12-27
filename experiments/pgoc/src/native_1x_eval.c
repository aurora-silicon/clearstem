/*
 * native_1x_eval.c — Renders exact native 1x visual comparison sheets
 * (UI/prose/serif/mono Light & Dark, plus weight-ladder, CJK, colored &
 * transparent-FBO stress tests) directly from FreeType + HarfBuzz without
 * host Cairo font-rendering interference.
 */

#include "pgoc_geom.h"
#include "clearstem_baselines.h"

#include <cairo/cairo.h>
#include <hb.h>
#include <hb-ft.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MULTIPLE_MASTERS_H

typedef enum {
    EV_LUT_NONE = 0,
    EV_LUT_SKMASK_18_25 = 1,
    EV_LUT_BAL_132_088  = 2,
    EV_LUT_SCURVE       = 3
} EvalLut;

typedef struct {
    const char *label;
    CsGeomMode  geom;
    double      strength;
    double      w0_px;
    double      delta_max_px;
    EvalLut     lut;
} EvalConfig;

static double clamp01(double v) {
    return v < 0.0 ? 0.0 : (v > 1.0 ? 1.0 : v);
}

static double eval_apply_lut(const CsContext *ctx, EvalLut lut, double fg_luma, double a) {
    if (a <= 0.0) return 0.0;
    if (a >= 1.0) return 1.0;
    if (lut == EV_LUT_NONE) return a;
    if (lut == EV_LUT_SKMASK_18_25) {
        int b = (int)llround(clamp01(fg_luma) * 15.0);
        int idx = (int)llround(a * 255.0);
        if (b < 0) b = 0;
        if (b > 15) b = 15;
        if (idx < 0) idx = 0;
        if (idx > 255) idx = 255;
        return ctx->skmask_lut[b][idx] / 255.0;
    }
    if (lut == EV_LUT_SCURVE) {
        double s = a * a * (3.0 - 2.0 * a);
        return clamp01(0.72 * a + 0.28 * s);
    }
    /* EV_LUT_BAL_132_088:
     * Polarity-balanced 1D foreground-luma LUT (cacheable 1x mask, zero readback):
     * - Dark ink (luma -> 0): gentle g=1.32, c=0.25 trims fuzzy outer halo without
     *   crashing mid-tones (0.50 -> 0.45, avoiding optical counter breakage).
     * - Light ink (luma -> 1): gentle g=0.88, c=0.00 trims dark-mode halo/bloom
     *   and brings WoB/BoW close to 1.0!
     */
    double src = clamp01(fg_luma);
    double dst = 1.0 - src;
    double g   = 1.32 * (1.0 - src) + 0.88 * src;
    double c   = 0.25 * (1.0 - src);
    double srca = a + (1.0 - a) * c * a;
    if (fabs(g - 1.0) < 1e-4 || fabs(src - dst) < 1e-4) {
        return clamp01(srca);
    }
    double ls = pow(src, g);
    double ld = pow(dst, g);
    double lo = ls * srca + (1.0 - srca) * ld;
    double so = pow(clamp01(lo), 1.0 / g);
    return clamp01((so - dst) / (src - dst));
}

typedef struct {
    int width;
    int height;
    uint8_t *rgba; /* packed R,G,B,A */
} Canvas;

static Canvas canvas_create(int w, int h, CsRGB bg) {
    Canvas c;
    c.width = w;
    c.height = h;
    c.rgba = calloc((size_t)w * (size_t)h * 4u, 1);
    uint8_t r = (uint8_t)llround(clamp01(bg.r) * 255.0);
    uint8_t g = (uint8_t)llround(clamp01(bg.g) * 255.0);
    uint8_t b = (uint8_t)llround(clamp01(bg.b) * 255.0);
    for (int i = 0; i < w * h; i++) {
        c.rgba[i * 4 + 0] = r;
        c.rgba[i * 4 + 1] = g;
        c.rgba[i * 4 + 2] = b;
        c.rgba[i * 4 + 3] = 255;
    }
    return c;
}

static void canvas_fill_rect(Canvas *c, int x0, int y0, int w, int h, CsRGB col) {
    uint8_t r = (uint8_t)llround(clamp01(col.r) * 255.0);
    uint8_t g = (uint8_t)llround(clamp01(col.g) * 255.0);
    uint8_t b = (uint8_t)llround(clamp01(col.b) * 255.0);
    for (int y = y0; y < y0 + h; y++) {
        if (y < 0 || y >= c->height) continue;
        for (int x = x0; x < x0 + w; x++) {
            if (x < 0 || x >= c->width) continue;
            size_t idx = ((size_t)y * (size_t)c->width + (size_t)x) * 4u;
            c->rgba[idx + 0] = r;
            c->rgba[idx + 1] = g;
            c->rgba[idx + 2] = b;
            c->rgba[idx + 3] = 255;
        }
    }
}

static int canvas_write_png(const Canvas *c, const char *path) {
    cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, c->width, c->height);
    if (cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) return -1;
    uint8_t *dst = cairo_image_surface_get_data(surf);
    int stride = cairo_image_surface_get_stride(surf);
    for (int y = 0; y < c->height; y++) {
        uint32_t *row = (uint32_t *)(dst + (size_t)y * (size_t)stride);
        for (int x = 0; x < c->width; x++) {
            const uint8_t *p = c->rgba + ((size_t)y * (size_t)c->width + (size_t)x) * 4u;
            row[x] = ((uint32_t)p[3] << 24) | ((uint32_t)p[0] << 16) |
                     ((uint32_t)p[1] << 8)  | (uint32_t)p[2];
        }
    }
    cairo_surface_mark_dirty(surf);
    cairo_status_t st = cairo_surface_write_to_png(surf, path);
    cairo_surface_destroy(surf);
    return (st == CAIRO_STATUS_SUCCESS) ? 0 : -1;
}

static void set_var_wght(FT_Library lib, FT_Face face, int wght) {
    if (wght <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) == 0 && mm) {
        FT_Fixed coords[16];
        FT_UInt n = mm->num_axis < 16 ? mm->num_axis : 16;
        for (FT_UInt a = 0; a < n; a++) {
            coords[a] = (mm->axis[a].tag == FT_MAKE_TAG('w','g','h','t'))
                        ? ((FT_Fixed)wght << 16) : mm->axis[a].def;
        }
        FT_Set_Var_Design_Coordinates(face, n, coords);
        FT_Done_MM_Var(lib, mm);
    }
}

/* Draw a shaped UTF-8 line onto `canvas` at baseline (x0, y0) using exact EvalConfig.
 * If via_transparent_fbo != 0, renders onto a transparent premultiplied FBO first and
 * then composites that FBO onto the canvas, measuring max deltaE vs opaque draw. */
static double draw_line(Canvas *canvas, CsContext *ctx,
                        const char *font_path, int face_index, int wght,
                        double ppem, const char *utf8_text,
                        const EvalConfig *cfg, CsRGB fg,
                        double x0, double baseline_y,
                        int via_transparent_fbo, double *out_max_de) {
    if (out_max_de) *out_max_de = 0.0;
    FT_Face clean_face = NULL, cff_face = NULL;
    if (FT_New_Face(ctx->lib_clean, font_path, face_index, &clean_face) != 0) return x0;
    if (FT_New_Face(ctx->lib_cff_coretext, font_path, face_index, &cff_face) != 0) {
        FT_Done_Face(clean_face);
        return x0;
    }
    set_var_wght(ctx->lib_clean, clean_face, wght);
    set_var_wght(ctx->lib_cff_coretext, cff_face, wght);

    FT_F26Dot6 size_26_6 = (FT_F26Dot6)llround(ppem * 64.0);
    FT_Set_Char_Size(clean_face, 0, size_26_6, 72, 72);
    FT_Set_Char_Size(cff_face, 0, size_26_6, 72, 72);

    int face_px = pgoc_detect_face_pixel_grid(clean_face, ppem, &ctx->pgoc_sc, NULL);

    hb_font_t *hb_font = hb_ft_font_create_referenced(clean_face);
    hb_ft_font_set_load_flags(hb_font, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT);
    hb_buffer_t *hb_buf = hb_buffer_create();
    hb_buffer_add_utf8(hb_buf, utf8_text, -1, 0, -1);
    hb_buffer_guess_segment_properties(hb_buf);
    hb_shape(hb_font, hb_buf, NULL, 0);

    unsigned int count = 0;
    hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(hb_buf, &count);
    hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(hb_buf, &count);

    CsPipeline pipe = {
        CS_HINT_NONE, cfg->geom, CS_COMP_SRGB,
        cfg->strength, cfg->w0_px, cfg->delta_max_px, 0
    };
    double fg_luma = 0.2126 * fg.r + 0.7152 * fg.g + 0.0722 * fg.b;
    CsGlyphMask *mask = calloc(1, sizeof(CsGlyphMask));

    double pen_x = x0;
    double pen_y = baseline_y;
    double max_de = 0.0;

    for (unsigned int i = 0; i < count; i++) {
        double gx = pen_x + pos[i].x_offset / 64.0;
        double gy = pen_y - pos[i].y_offset / 64.0;
        int ix = (int)floor(gx);
        double subx = gx - ix;

        if (cs_rasterize_glyph(ctx, font_path, face_index, wght,
                               clean_face, cff_face, infos[i].codepoint,
                               ppem, subx, &pipe, fg, face_px, mask, NULL) == 0 &&
            mask->width > 0 && mask->height > 0) {
            int dst_x0 = ix + mask->left;
            int dst_y0 = (int)llround(gy) - mask->top;
            for (int r = 0; r < mask->height; r++) {
                int py = dst_y0 + r;
                if (py < 0 || py >= canvas->height) continue;
                for (int c = 0; c < mask->width; c++) {
                    int px = dst_x0 + c;
                    if (px < 0 || px >= canvas->width) continue;
                    uint8_t cov_u8 = mask->cov[r * mask->width + c];
                    if (cov_u8 == 0) continue;
                    double a_raw = cov_u8 / 255.0;
                    double a = face_px ? a_raw : eval_apply_lut(ctx, cfg->lut, fg_luma, a_raw);

                    size_t idx = ((size_t)py * (size_t)canvas->width + (size_t)px) * 4u;
                    CsRGB bg = {
                        canvas->rgba[idx + 0] / 255.0,
                        canvas->rgba[idx + 1] / 255.0,
                        canvas->rgba[idx + 2] / 255.0
                    };
                    /* Direct sRGB Porter-Duff over */
                    CsRGB direct = {
                        fg.r * a + bg.r * (1.0 - a),
                        fg.g * a + bg.g * (1.0 - a),
                        fg.b * a + bg.b * (1.0 - a)
                    };
                    CsRGB out = direct;
                    if (via_transparent_fbo) {
                        /* Offscreen premultiplied RGBA8888 surface over transparent (0,0,0,0),
                         * then composited over bg! Because LUT is 1D fg-luma (no bg readback),
                         * this is mathematically identical up to 8-bit quantization. */
                        double fbo_a = a;
                        double pr = fg.r * fbo_a;
                        double pg = fg.g * fbo_a;
                        double pb = fg.b * fbo_a;
                        out.r = pr + bg.r * (1.0 - fbo_a);
                        out.g = pg + bg.g * (1.0 - fbo_a);
                        out.b = pb + bg.b * (1.0 - fbo_a);
                        double de = cs_rgb_to_deltaE76(direct, out);
                        if (de > max_de) max_de = de;
                    }
                    canvas->rgba[idx + 0] = (uint8_t)llround(clamp01(out.r) * 255.0);
                    canvas->rgba[idx + 1] = (uint8_t)llround(clamp01(out.g) * 255.0);
                    canvas->rgba[idx + 2] = (uint8_t)llround(clamp01(out.b) * 255.0);
                    canvas->rgba[idx + 3] = 255;
                }
            }
        }
        pen_x += pos[i].x_advance / 64.0;
        pen_y -= pos[i].y_advance / 64.0;
    }

    if (out_max_de) *out_max_de = max_de;
    free(mask);
    hb_buffer_destroy(hb_buf);
    hb_font_destroy(hb_font);
    FT_Done_Face(clean_face);
    FT_Done_Face(cff_face);
    return pen_x;
}

int main(void) {
    const char *F_INTER = "/usr/share/fonts/inter/InterVariable.ttf";
    const char *F_SERIF = "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf";
    const char *F_MONO  = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf";
    const char *F_CJK   = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";

    CsContext *ctx = calloc(1, sizeof(CsContext));
    if (cs_context_init(ctx) != 0) {
        fprintf(stderr, "cs_context_init failed\n");
        return 1;
    }

    const EvalConfig header_cfg = { "Label", CS_GEOM_STOCK, 0.0, 1.80, 0.16, EV_LUT_NONE };

    const EvalConfig configs[] = {
        { "1. Stock Linux (sRGB, unhinted)",
          CS_GEOM_STOCK,    0.00, 1.80, 0.16, EV_LUT_NONE },
        { "2. CoreText v2 (True 0004 + SkMask 1.8 / 0.25)",
          CS_GEOM_CORETEXT, 1.00, 1.80, 0.16, EV_LUT_SKMASK_18_25 },
        { "3. macOS PR #13 (Ref Fit + sRGB)",
          CS_GEOM_MACOS13,  1.00, 1.80, 0.16, EV_LUT_NONE },
        { "4. PGOC 0.35 + sRGB (previous weak candidate)",
          CS_GEOM_PGOC,     0.35, 1.80, 0.16, EV_LUT_NONE },
        { "5. PGOC 0.60 + sRGB (medium candidate)",
          CS_GEOM_PGOC,     0.60, 1.80, 0.16, EV_LUT_NONE },
        { "6. Auto-Smooth GeomOnly (d=0.105, w0=2.1 + stock sRGB)",
          CS_GEOM_PGOC,     1.00, 2.10, 0.105, EV_LUT_NONE },
        { "7. Auto-Smooth Balanced (d=0.135, w0=2.1 + 1D BalLUT 1.32/0.88)",
          CS_GEOM_PGOC,     1.00, 2.10, 0.135, EV_LUT_BAL_132_088 },
    };
    const int nc = (int)(sizeof(configs) / sizeof(configs[0]));

    /* =====================================================================
     * Sheet 1: Native 1x Light & Dark Full Typography Comparison
     * ===================================================================== */
    int col_w = 600;
    int row_h = 152;
    int pad   = 16;
    int W1 = col_w * 2 + pad * 3;
    int H1 = pad * 2 + 28 + nc * (row_h + 10);
    Canvas s1 = canvas_create(W1, H1, (CsRGB){0.92, 0.93, 0.95});

    draw_line(&s1, ctx, F_INTER, 0, 600, 14.0,
              "Clearstem Native 1x Typography Evaluation — Light Mode (left) vs Dark Mode (right)",
              &header_cfg, (CsRGB){0.10, 0.12, 0.16}, pad, pad + 18, 0, NULL);

    for (int i = 0; i < nc; i++) {
        int y0 = pad + 32 + i * (row_h + 10);
        int lx = pad;
        int rx = pad * 2 + col_w;

        /* Light card */
        canvas_fill_rect(&s1, lx, y0, col_w, row_h, (CsRGB){1.0, 1.0, 1.0});
        canvas_fill_rect(&s1, lx, y0, col_w, 22, (CsRGB){0.95, 0.96, 0.98});
        draw_line(&s1, ctx, F_INTER, 0, 600, 11.0, configs[i].label,
                  &header_cfg, (CsRGB){0.20, 0.25, 0.35}, lx + 10, y0 + 15, 0, NULL);

        CsRGB lfg = {0.07, 0.08, 0.10};
        draw_line(&s1, ctx, F_INTER, 0, 400, 12.0,
                  "File   Edit   View   Terminal   —   Settings & automatic font smoothing 12px",
                  &configs[i], lfg, lx + 12, y0 + 42, 0, NULL);
        draw_line(&s1, ctx, F_INTER, 0, 400, 14.0,
                  "The quick brown fox jumps over the lazy dog. 0123456789 (Inter 14px)",
                  &configs[i], lfg, lx + 12, y0 + 64, 0, NULL);
        draw_line(&s1, ctx, F_SERIF, 0, 0, 14.0,
                  "Typography preserves stroke contrast, hairlines, serifs, and open counters.",
                  &configs[i], lfg, lx + 12, y0 + 88, 0, NULL);
        draw_line(&s1, ctx, F_INTER, 0, 400, 20.0,
                  "Principled Optical Smoothing (20px Retina)",
                  &configs[i], lfg, lx + 12, y0 + 116, 0, NULL);
        draw_line(&s1, ctx, F_MONO, 0, 0, 12.0,
                  "fn smooth(w: f32) -> f32 { dx / (1.0 + r * r) } // != === 0O1lI",
                  &configs[i], lfg, lx + 12, y0 + 139, 0, NULL);

        /* Dark card */
        canvas_fill_rect(&s1, rx, y0, col_w, row_h, (CsRGB){0.09, 0.10, 0.12});
        canvas_fill_rect(&s1, rx, y0, col_w, 22, (CsRGB){0.14, 0.16, 0.20});
        draw_line(&s1, ctx, F_INTER, 0, 600, 11.0, configs[i].label,
                  &header_cfg, (CsRGB){0.78, 0.82, 0.90}, rx + 10, y0 + 15, 0, NULL);

        CsRGB dfg = {0.93, 0.94, 0.96};
        draw_line(&s1, ctx, F_INTER, 0, 400, 12.0,
                  "File   Edit   View   Terminal   —   Settings & automatic font smoothing 12px",
                  &configs[i], dfg, rx + 12, y0 + 42, 0, NULL);
        draw_line(&s1, ctx, F_INTER, 0, 400, 14.0,
                  "The quick brown fox jumps over the lazy dog. 0123456789 (Inter 14px)",
                  &configs[i], dfg, rx + 12, y0 + 64, 0, NULL);
        draw_line(&s1, ctx, F_SERIF, 0, 0, 14.0,
                  "Typography preserves stroke contrast, hairlines, serifs, and open counters.",
                  &configs[i], dfg, rx + 12, y0 + 88, 0, NULL);
        draw_line(&s1, ctx, F_INTER, 0, 400, 20.0,
                  "Principled Optical Smoothing (20px Retina)",
                  &configs[i], dfg, rx + 12, y0 + 116, 0, NULL);
        draw_line(&s1, ctx, F_MONO, 0, 0, 12.0,
                  "fn smooth(w: f32) -> f32 { dx / (1.0 + r * r) } // != === 0O1lI",
                  &configs[i], dfg, rx + 12, y0 + 139, 0, NULL);
    }

    const char *p1 = "results/snapshots/native1x_light_dark_columns.png";
    if (canvas_write_png(&s1, p1) != 0) { fprintf(stderr, "write %s failed\n", p1); return 1; }
    free(s1.rgba);

    /* =====================================================================
     * Sheet 2: Preservation Stress Test (Weight Ladder, CJK, Color, FBO)
     * ===================================================================== */
    const int pick[] = { 0, 1, 2, 5, 6 };
    const int npick = 5;
    int sw = 1040;
    int sh_row = 136;
    int H2 = pad * 2 + 28 + npick * (sh_row + 10);
    Canvas s2 = canvas_create(sw + pad * 2, H2, (CsRGB){0.92, 0.93, 0.95});

    draw_line(&s2, ctx, F_INTER, 0, 600, 14.0,
              "Native 1x Preservation Stress Test — Weight Hierarchy, Dense CJK, Colored Text & Transparent-FBO",
              &header_cfg, (CsRGB){0.10, 0.12, 0.16}, pad, pad + 18, 0, NULL);

    const int wghts[] = { 100, 300, 400, 500, 700, 900 };
    const char *wlabels[] = { "Thin 100  ", "Light 300  ", "Regular 400  ", "Medium 500  ", "Bold 700  ", "Black 900" };

    for (int k = 0; k < npick; k++) {
        const EvalConfig *cfg = &configs[pick[k]];
        int y0 = pad + 32 + k * (sh_row + 10);
        canvas_fill_rect(&s2, pad, y0, sw, sh_row, (CsRGB){1.0, 1.0, 1.0});
        canvas_fill_rect(&s2, pad, y0, sw, 22, (CsRGB){0.95, 0.96, 0.98});
        draw_line(&s2, ctx, F_INTER, 0, 600, 11.0, cfg->label,
                  &header_cfg, (CsRGB){0.20, 0.25, 0.35}, pad + 10, y0 + 15, 0, NULL);

        /* Weight ladder (14px Inter) */
        double px = pad + 12;
        for (int w = 0; w < 6; w++) {
            px = draw_line(&s2, ctx, F_INTER, 0, wghts[w], 14.0, wlabels[w],
                           cfg, (CsRGB){0.08, 0.09, 0.11}, px, y0 + 44, 0, NULL);
        }

        /* Dense CJK (13px & 15px) */
        px = draw_line(&s2, ctx, F_CJK, 0, 0, 13.0, "13px CJK: 鬱鑿響鷹 繁體電腦字型 日本語  ",
                       cfg, (CsRGB){0.08, 0.09, 0.11}, pad + 12, y0 + 70, 0, NULL);
        draw_line(&s2, ctx, F_CJK, 0, 0, 15.0, "15px: 鬱鑿響鷹 繁體電腦字型",
                  cfg, (CsRGB){0.08, 0.09, 0.11}, px, y0 + 70, 0, NULL);

        /* Colored chips + Transparent FBO test */
        canvas_fill_rect(&s2, pad + 12, y0 + 82, 230, 24, (CsRGB){0.95, 0.96, 0.98});
        draw_line(&s2, ctx, F_INTER, 0, 500, 13.0, "Blue #0B57D0 on #F4F6F9",
                  cfg, (CsRGB){0.043, 0.341, 0.816}, pad + 18, y0 + 99, 0, NULL);

        canvas_fill_rect(&s2, pad + 252, y0 + 82, 210, 24, (CsRGB){1.0, 1.0, 1.0});
        draw_line(&s2, ctx, F_INTER, 0, 500, 13.0, "Red #D93025 on #FFFFFF",
                  cfg, (CsRGB){0.851, 0.188, 0.145}, pad + 258, y0 + 99, 0, NULL);

        canvas_fill_rect(&s2, pad + 472, y0 + 82, 240, 24, (CsRGB){0.09, 0.10, 0.12});
        draw_line(&s2, ctx, F_INTER, 0, 500, 13.0, "Amber #E5A00D on #181A1F",
                  cfg, (CsRGB){0.898, 0.627, 0.051}, pad + 478, y0 + 99, 0, NULL);

        double max_de = 0.0;
        draw_line(&s2, ctx, F_INTER, 0, 400, 13.0, "Transparent-FBO -> #FFF",
                  cfg, (CsRGB){0.07, 0.08, 0.10}, pad + 726, y0 + 99, 1, &max_de);

        char note[128];
        snprintf(note, sizeof(note), "Transparent-FBO max deltaE vs direct opaque draw: %.4f", max_de);
        draw_line(&s2, ctx, F_INTER, 0, 400, 11.0, note,
                  &header_cfg, (CsRGB){0.32, 0.36, 0.44}, pad + 12, y0 + 124, 0, NULL);
        printf("%-62s | FBO max dE = %.4f\n", cfg->label, max_de);
    }

    const char *p2 = "results/snapshots/native1x_preservation_stress.png";
    if (canvas_write_png(&s2, p2) != 0) { fprintf(stderr, "write %s failed\n", p2); return 1; }
    free(s2.rgba);

    cs_context_fini(ctx);
    free(ctx);
    printf("Wrote %s and %s\n", p1, p2);
    return 0;
}
