/*
 * curved_glyph_coverage_audit.c
 *
 * Empirical 2x2 (+ antialias=OFF) audit on Erik's Unbroken-Regular.ttf across:
 *   - Straight-stem glyphs: H, I, L, T, E, F, n, l, i
 *   - Curved antialiased glyphs: o, e, c, s, a, g, d, b, p, q, 0, 8, O, C, S, Q
 *   - Target integer-grid sizes: 10, 20, 30 ppem
 *   - Polarities: BoW (#000 on #FFF) and WoB (#FFF on #000)
 *   - Modes:
 *       1. ref_off_off                      (outline_darkening=OFF, coverage_correction=OFF) [Reference]
 *       2. darken_only                      (outline_darkening=ON,  coverage_correction=OFF)
 *       3. cov_only_srgb_linear             (outline_darkening=OFF, IEC sRGB linear-light / ~2.2)
 *       4. cov_only_coretext_g18_c25        (outline_darkening=OFF, SkMaskGamma gamma=1.8, contrast=0.25)
 *       5. cov_only_clearstem_oled_145_090  (outline_darkening=OFF, Clearstem Cairo/GTK4 perceptual 1.45/0.90)
 *       6. cov_only_qt6_g17                 (outline_darkening=OFF, Qt6 FontSmoothingGamma=1.7 LUT)
 *       7. cov_only_skia_fontations_g12_c20 (outline_darkening=OFF, Chromium/Skia Linux A8 gamma=1.2, contrast=0.2)
 *       8. full_on_on_srgb_linear           (outline_darkening=ON,  IEC sRGB linear-light)
 *       9. full_on_on_coretext_g18_c25      (outline_darkening=ON,  gamma=1.8, contrast=0.25)
 *      10. full_on_on_clearstem_oled_145_090(outline_darkening=ON,  Clearstem perceptual 1.45/0.90)
 *      11. full_on_on_qt6_g17               (outline_darkening=ON,  Qt6 gamma=1.7)
 *      12. mono_aa_off                      (antialias=OFF: FT_LOAD_TARGET_MONO / FT_RENDER_MODE_MONO)
 *
 * Outputs:
 *   - results/curved_glyph_coverage_audit.csv
 *   - results/curved_audit_buffers.json  (selected glyphs for PNG visualization)
 */

#include <ft2build.h>
#include FT_DRIVER_H
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_OUTLINE_H

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *FONT_PATH = ".fonts/UnbrokenFont/Unbroken-Regular.ttf";
static const char *STRAIGHT_GLYPHS = "HILTEFnli";
static const char *CURVED_GLYPHS   = "oecsagdbpq08OCSQ";
static const int   PPEMS[3] = { 10, 20, 30 };

typedef enum {
    COV_NONE = 0,
    COV_SRGB_LINEAR,
    COV_CORETEXT_G18_C25,
    COV_CLEARSTEM_OLED,
    COV_QT6_G17,
    COV_SKIA_FONTATIONS_G12_C20
} CovModel;

typedef struct {
    const char *id;
    int         outline_darken;
    CovModel    cov_model;
    int         mono_aa_off;
} TestMode;

static const TestMode MODES[] = {
    { "ref_off_off",                       0, COV_NONE,                    0 },
    { "darken_only",                       1, COV_NONE,                    0 },
    { "cov_only_srgb_linear",              0, COV_SRGB_LINEAR,             0 },
    { "cov_only_coretext_g18_c25",         0, COV_CORETEXT_G18_C25,        0 },
    { "cov_only_clearstem_oled_145_090",   0, COV_CLEARSTEM_OLED,          0 },
    { "cov_only_qt6_g17",                  0, COV_QT6_G17,                 0 },
    { "cov_only_skia_fontations_g12_c20",  0, COV_SKIA_FONTATIONS_G12_C20, 0 },
    { "full_on_on_srgb_linear",            1, COV_SRGB_LINEAR,             0 },
    { "full_on_on_coretext_g18_c25",       1, COV_CORETEXT_G18_C25,        0 },
    { "full_on_on_clearstem_oled_145_090", 1, COV_CLEARSTEM_OLED,          0 },
    { "full_on_on_qt6_g17",                1, COV_QT6_G17,                 0 },
    { "mono_aa_off",                       0, COV_NONE,                    1 },
};
static const int NUM_MODES = (int)(sizeof(MODES) / sizeof(MODES[0]));

static double
clamp_d(double v, double lo, double hi)
{
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

static double
to_linear(double gamma, double c)
{
    c = clamp_d(c, 0.0, 1.0);
    if (gamma <= 0.0) {
        return (c <= 0.04045) ? (c / 12.92) : pow((c + 0.055) / 1.055, 2.4);
    }
    return pow(c, gamma);
}

static double
from_linear(double gamma, double y)
{
    y = clamp_d(y, 0.0, 1.0);
    if (gamma <= 0.0) {
        return (y <= 0.0031308) ? (y * 12.92) : (1.055 * pow(y, 1.0 / 2.4) - 0.055);
    }
    return pow(y, 1.0 / gamma);
}

/*
 * Map raw FreeType linear coverage byte a_byte (0..255) to effective composited
 * 8-bit sRGB luma (0..255) on BoW (fg=0, bg=255) or WoB (fg=255, bg=0).
 *
 * Notice all curves strictly preserve endpoints:
 *   a_byte == 0   -> bg (255 for BoW, 0 for WoB)
 *   a_byte == 255 -> fg (0 for BoW, 255 for WoB)
 * while modifying every intermediate antialiased coverage byte (1..254).
 */
static uint8_t
composite_luma(uint8_t a_byte, CovModel model, int is_wob)
{
    if (a_byte == 0)
        return is_wob ? 0 : 255;
    if (a_byte == 255)
        return is_wob ? 255 : 0;

    double a = (double)a_byte / 255.0;
    double src = is_wob ? 1.0 : 0.0;
    double dst = 1.0 - src;
    double out_srgb = 0.0;

    switch (model) {
    case COV_NONE:
        /* Naive sRGB alpha compositing: src * a + dst * (1 - a) */
        out_srgb = src * a + dst * (1.0 - a);
        break;

    case COV_SRGB_LINEAR: {
        /* IEC 61966-2-1 sRGB linear-light compositing (Clearstem "accurate") */
        double lin_src = to_linear(0.0, src);
        double lin_dst = to_linear(0.0, dst);
        double lin_out = lin_src * a + (1.0 - a) * lin_dst;
        out_srgb = from_linear(0.0, lin_out);
        break;
    }

    case COV_CORETEXT_G18_C25:
    case COV_SKIA_FONTATIONS_G12_C20: {
        /* Skia SkTMaskGamma_build_correcting_lut equation (matches Clearstem Cairo/GTK4 & Skia) */
        double gamma = (model == COV_CORETEXT_G18_C25) ? 1.8 : 1.2;
        double contrast = (model == COV_CORETEXT_G18_C25) ? 0.25 : 0.20;
        double lin_src = to_linear(gamma, src);
        double lin_dst = to_linear(gamma, dst);
        double adj_contrast = contrast * lin_dst;
        double srca = a + ((1.0 - a) * adj_contrast * a);
        double lin_out = lin_src * srca + (1.0 - srca) * lin_dst;
        out_srgb = from_linear(gamma, lin_out);
        break;
    }

    case COV_CLEARSTEM_OLED: {
        /* Clearstem Cairo/GTK4 perceptual curve: alpha_eff = alpha^(1/g(src)), g_dark=1.45, g_light=0.90 */
        double g = is_wob ? 0.90 : 1.45;
        double alpha_eff = pow(a, 1.0 / g);
        out_srgb = src * alpha_eff + dst * (1.0 - alpha_eff);
        break;
    }

    case COV_QT6_G17: {
        /* Qt6 QColorTrcLut FontSmoothingGamma = 1.7 linear-light alpha blending */
        double lin_src = to_linear(1.7, src);
        double lin_dst = to_linear(1.7, dst);
        double lin_out = lin_src * a + (1.0 - a) * lin_dst;
        out_srgb = from_linear(1.7, lin_out);
        break;
    }
    }

    int v = (int)floor(clamp_d(out_srgb, 0.0, 1.0) * 255.0 + 0.5);
    if (v < 0) v = 0;
    if (v > 255) v = 255;
    return (uint8_t)v;
}

typedef struct {
    int      width;
    int      rows;
    int      left;
    int      top;
    uint8_t *alpha; /* 0..255 unpacked alpha, row-major */
} GlyphAlpha;

static void
glyph_alpha_free(GlyphAlpha *g)
{
    free(g->alpha);
    memset(g, 0, sizeof(*g));
}

static int
render_glyph_alpha(FT_Face face, FT_UInt gid, int mono, GlyphAlpha *out)
{
    memset(out, 0, sizeof(*out));
    FT_Int32 load_flags = FT_LOAD_NO_HINTING;
    FT_Render_Mode rmode = FT_RENDER_MODE_NORMAL;
    if (mono) {
        load_flags |= FT_LOAD_TARGET_MONO | FT_LOAD_MONOCHROME;
        rmode = FT_RENDER_MODE_MONO;
    }
    if (FT_Load_Glyph(face, gid, load_flags) != 0)
        return -1;
    if (face->glyph->format != FT_GLYPH_FORMAT_BITMAP) {
        if (FT_Render_Glyph(face->glyph, rmode) != 0)
            return -1;
    }
    FT_Bitmap *bm = &face->glyph->bitmap;
    out->width = (int)bm->width;
    out->rows  = (int)bm->rows;
    out->left  = face->glyph->bitmap_left;
    out->top   = face->glyph->bitmap_top;

    if (out->width <= 0 || out->rows <= 0 || !bm->buffer)
        return 0;

    out->alpha = (uint8_t *)calloc((size_t)out->width * (size_t)out->rows, 1);
    if (!out->alpha)
        return -1;

    int pitch = bm->pitch < 0 ? -bm->pitch : bm->pitch;
    for (int y = 0; y < out->rows; y++) {
        const uint8_t *src = (bm->pitch >= 0)
            ? bm->buffer + (size_t)y * (size_t)pitch
            : bm->buffer + (size_t)(out->rows - 1 - y) * (size_t)pitch;
        uint8_t *dst = out->alpha + (size_t)y * (size_t)out->width;
        if (bm->pixel_mode == FT_PIXEL_MODE_MONO) {
            for (int x = 0; x < out->width; x++) {
                uint8_t bit = (src[x >> 3] >> (7 - (x & 7))) & 1;
                dst[x] = bit ? 255 : 0;
            }
        } else {
            memcpy(dst, src, (size_t)out->width);
        }
    }
    return 0;
}

static uint8_t
sample_alpha(const GlyphAlpha *g, int gx, int gy)
{
    int lx = gx - g->left;
    int ly = g->top - 1 - gy; /* gy is Y-up */
    if (lx < 0 || lx >= g->width || ly < 0 || ly >= g->rows || !g->alpha)
        return 0;
    return g->alpha[(size_t)ly * (size_t)g->width + (size_t)lx];
}

static int
count_off_curve_points(FT_Face face, FT_UInt gid)
{
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_SCALE | FT_LOAD_NO_BITMAP) != 0)
        return -1;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE)
        return 0;
    FT_Outline *o = &face->glyph->outline;
    int off = 0;
    for (int i = 0; i < o->n_points; i++) {
        if ((o->tags[i] & 1) == 0)
            off++;
    }
    return off;
}

static int
setup_ft_library(FT_Library *lib_out, int enable_darkening)
{
    if (FT_Init_FreeType(lib_out) != 0)
        return -1;
    FT_Bool no_darken = enable_darkening ? 0 : 1;
    FT_Error err = FT_Property_Set(*lib_out, "truetype", "no-stem-darkening", &no_darken);
    if (err != 0) {
        fprintf(stderr, "ERROR: FT_Property_Set(truetype:no-stem-darkening) failed (%d). "
                        "Run with LD_LIBRARY_PATH=../../../clearstem-v2-work/ft-build!\n", (int)err);
        return -1;
    }
    if (enable_darkening) {
        FT_Int params[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };
        FT_Property_Set(*lib_out, "truetype", "darken-params", params);
    }
    return 0;
}

typedef struct {
    int    ref_gray_px;
    int    changed_px;
    int    bleed_px;
    int    max_delta;
    double ref_mass;
    double test_mass;
    double mass_delta_pct;
    int    bit_exact;
} GlyphDiff;

static GlyphDiff
compare_glyph(const GlyphAlpha *ref, const GlyphAlpha *test, CovModel model, int is_wob)
{
    GlyphDiff d;
    memset(&d, 0, sizeof(d));

    int min_x = ref->left < test->left ? ref->left : test->left;
    int max_x = (ref->left + ref->width) > (test->left + test->width)
                    ? (ref->left + ref->width)
                    : (test->left + test->width);
    int min_y = (ref->top - ref->rows) < (test->top - test->rows)
                    ? (ref->top - ref->rows)
                    : (test->top - test->rows);
    int max_y = ref->top > test->top ? ref->top : test->top;

    uint8_t bg = is_wob ? 0 : 255;

    for (int gy = max_y - 1; gy >= min_y; gy--) {
        for (int gx = min_x; gx < max_x; gx++) {
            uint8_t ra = sample_alpha(ref, gx, gy);
            uint8_t ta = sample_alpha(test, gx, gy);
            if (ra > 0 && ra < 255)
                d.ref_gray_px++;

            uint8_t rl = composite_luma(ra, COV_NONE, is_wob);
            uint8_t tl = composite_luma(ta, model, is_wob);

            int diff = abs((int)tl - (int)rl);
            if (diff > 0) {
                d.changed_px++;
                if (diff > d.max_delta)
                    d.max_delta = diff;
                if (rl == bg && tl != bg)
                    d.bleed_px++;
            }
            d.ref_mass  += (double)abs((int)rl - (int)bg) / 255.0;
            d.test_mass += (double)abs((int)tl - (int)bg) / 255.0;
        }
    }
    d.mass_delta_pct = (d.ref_mass > 0.0) ? ((d.test_mass - d.ref_mass) / d.ref_mass * 100.0) : 0.0;
    d.bit_exact = (d.changed_px == 0) ? 1 : 0;
    return d;
}

static int
is_viz_glyph(char ch)
{
    return (ch == 'H' || ch == 'o' || ch == 'e' || ch == 's' || ch == 'g' || ch == '0');
}

static void
dump_json_glyph(FILE *jf, int *first_entry, char ch, int ppem, const char *mode_id,
                const char *pol_id, int is_wob, CovModel model,
                const GlyphAlpha *ref, const GlyphAlpha *test, const GlyphDiff *diff)
{
    /* Compute a consistent bounding box covering ref + darkened + 1px padding */
    int min_x = (ref->left < test->left ? ref->left : test->left) - 1;
    int max_x = ((ref->left + ref->width) > (test->left + test->width)
                     ? (ref->left + ref->width)
                     : (test->left + test->width)) + 1;
    int min_y = ((ref->top - ref->rows) < (test->top - test->rows)
                     ? (ref->top - ref->rows)
                     : (test->top - test->rows)) - 1;
    int max_y = (ref->top > test->top ? ref->top : test->top) + 1;
    int w = max_x - min_x;
    int h = max_y - min_y;

    if (!*first_entry)
        fprintf(jf, ",\n");
    *first_entry = 0;

    fprintf(jf,
            "  {\"glyph\":\"%c\",\"ppem\":%d,\"mode\":\"%s\",\"polarity\":\"%s\","
            "\"w\":%d,\"h\":%d,\"min_x\":%d,\"max_y\":%d,"
            "\"changed_px\":%d,\"bleed_px\":%d,\"max_delta\":%d,\"mass_delta_pct\":%.2f,\"luma\":[",
            ch, ppem, mode_id, pol_id, w, h, min_x, max_y,
            diff->changed_px, diff->bleed_px, diff->max_delta, diff->mass_delta_pct);

    int first_px = 1;
    for (int gy = max_y - 1; gy >= min_y; gy--) {
        for (int gx = min_x; gx < max_x; gx++) {
            uint8_t ta = sample_alpha(test, gx, gy);
            uint8_t tl = composite_luma(ta, model, is_wob);
            if (!first_px) fputc(',', jf);
            first_px = 0;
            fprintf(jf, "%u", (unsigned)tl);
        }
    }
    fprintf(jf, "]}");
}

int
main(void)
{
    FT_Library lib_off = NULL, lib_on = NULL;
    FT_Face face_off = NULL, face_on = NULL;

    if (setup_ft_library(&lib_off, 0) != 0) return 1;
    if (setup_ft_library(&lib_on,  1) != 0) return 1;

    if (FT_New_Face(lib_off, FONT_PATH, 0, &face_off) != 0 ||
        FT_New_Face(lib_on,  FONT_PATH, 0, &face_on)  != 0) {
        fprintf(stderr, "ERROR: Failed to load %s\n", FONT_PATH);
        return 1;
    }

    FILE *csv = fopen("results/curved_glyph_coverage_audit.csv", "w");
    FILE *jf  = fopen("results/curved_audit_buffers.json", "w");
    if (!csv || !jf) {
        fprintf(stderr, "ERROR: Failed to open output files in results/\n");
        return 1;
    }

    fprintf(csv,
            "glyph,group,off_curve_pts,ppem,polarity,mode,outline_darkening,coverage_model,antialias,"
            "ref_gray_px,changed_px,bleed_px,max_delta,ref_mass,test_mass,mass_delta_pct,bit_exact\n");
    fprintf(jf, "[\n");
    int first_json = 1;

    struct { const char *group; const char *chars; } groups[2] = {
        { "straight", STRAIGHT_GLYPHS },
        { "curved",   CURVED_GLYPHS }
    };

    /* Summary accumulators per (group, ppem, polarity, mode) */
    typedef struct {
        int    n_glyphs;
        int    n_bit_exact;
        int    sum_ref_gray;
        int    sum_changed;
        int    sum_bleed;
        int    max_delta;
        double sum_ref_mass;
        double sum_test_mass;
    } Summary;

    Summary sum[2][3][2][16];
    memset(sum, 0, sizeof(sum));

    for (int pi = 0; pi < 3; pi++) {
        int ppem = PPEMS[pi];
        FT_Set_Pixel_Sizes(face_off, 0, (FT_UInt)ppem);
        FT_Set_Pixel_Sizes(face_on,  0, (FT_UInt)ppem);

        for (int gi = 0; gi < 2; gi++) {
            const char *gname = groups[gi].group;
            const char *chars = groups[gi].chars;
            for (size_t ci = 0; chars[ci]; ci++) {
                char ch = chars[ci];
                FT_UInt gid = FT_Get_Char_Index(face_off, (FT_ULong)(unsigned char)ch);
                int off_pts = count_off_curve_points(face_off, gid);

                GlyphAlpha ref_a, dark_a, mono_a;
                if (render_glyph_alpha(face_off, gid, 0, &ref_a) != 0 ||
                    render_glyph_alpha(face_on,  gid, 0, &dark_a) != 0 ||
                    render_glyph_alpha(face_off, gid, 1, &mono_a) != 0) {
                    fprintf(stderr, "Render failed for '%c' @ %d\n", ch, ppem);
                    return 1;
                }

                for (int pol = 0; pol < 2; pol++) {
                    const char *pol_id = (pol == 0) ? "BoW" : "WoB";
                    for (int mi = 0; mi < NUM_MODES; mi++) {
                        const TestMode *m = &MODES[mi];
                        const GlyphAlpha *src_a = m->mono_aa_off ? &mono_a : (m->outline_darken ? &dark_a : &ref_a);
                        GlyphDiff d = compare_glyph(&ref_a, src_a, m->cov_model, pol);

                        fprintf(csv,
                                "%c,%s,%d,%d,%s,%s,%d,%d,%d,%d,%d,%d,%d,%.4f,%.4f,%+.2f,%d\n",
                                ch, gname, off_pts, ppem, pol_id, m->id,
                                m->outline_darken, (int)m->cov_model, m->mono_aa_off ? 0 : 1,
                                d.ref_gray_px, d.changed_px, d.bleed_px, d.max_delta,
                                d.ref_mass, d.test_mass, d.mass_delta_pct, d.bit_exact);

                        Summary *s = &sum[gi][pi][pol][mi];
                        s->n_glyphs++;
                        s->n_bit_exact  += d.bit_exact;
                        s->sum_ref_gray += d.ref_gray_px;
                        s->sum_changed  += d.changed_px;
                        s->sum_bleed    += d.bleed_px;
                        if (d.max_delta > s->max_delta) s->max_delta = d.max_delta;
                        s->sum_ref_mass  += d.ref_mass;
                        s->sum_test_mass += d.test_mass;

                        if (is_viz_glyph(ch) && (ppem == 10 || ppem == 20)) {
                            dump_json_glyph(jf, &first_json, ch, ppem, m->id, pol_id, pol,
                                            m->cov_model, &ref_a, src_a, &d);
                        }
                    }
                }

                glyph_alpha_free(&ref_a);
                glyph_alpha_free(&dark_a);
                glyph_alpha_free(&mono_a);
            }
        }
    }

    fprintf(jf, "\n]\n");
    fclose(csv);
    fclose(jf);

    /* Print crisp aggregate table to stdout */
    printf("=== Unbroken-Regular.ttf Curved vs Straight-Stem Coverage Audit Summary ===\n\n");
    for (int pi = 0; pi < 3; pi++) {
        int ppem = PPEMS[pi];
        printf("--- %d ppem ---\n", ppem);
        for (int pol = 0; pol < 2; pol++) {
            const char *pol_id = (pol == 0) ? "BoW" : "WoB";
            printf("  [%s]\n", pol_id);
            printf("  %-34s | %-28s | %-28s\n", "Mode", "Straight (9 glyphs)", "Curved (16 glyphs)");
            for (int mi = 0; mi < NUM_MODES; mi++) {
                Summary *ss = &sum[0][pi][pol][mi];
                Summary *sc = &sum[1][pi][pol][mi];
                double mp_s = (ss->sum_ref_mass > 0) ? ((ss->sum_test_mass - ss->sum_ref_mass) / ss->sum_ref_mass * 100.0) : 0.0;
                double mp_c = (sc->sum_ref_mass > 0) ? ((sc->sum_test_mass - sc->sum_ref_mass) / sc->sum_ref_mass * 100.0) : 0.0;
                printf("  %-34s | chg=%4d bld=%4d max=%3d %+6.2f%% | chg=%4d bld=%4d max=%3d %+6.2f%%\n",
                       MODES[mi].id,
                       ss->sum_changed, ss->sum_bleed, ss->max_delta, mp_s,
                       sc->sum_changed, sc->sum_bleed, sc->max_delta, mp_c);
            }
        }
        printf("\n");
    }

    FT_Done_Face(face_off);
    FT_Done_Face(face_on);
    FT_Done_FreeType(lib_off);
    FT_Done_FreeType(lib_on);
    return 0;
}
