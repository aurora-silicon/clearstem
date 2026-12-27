/*
 * clearstem_baselines.c — Production-parity baselines + C2 / C2_LUT / Linear / sRGB
 * compositors + split geometric/optical counter metrics + HarfBuzz text renderer.
 */

#include "clearstem_baselines.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_DRIVER_H
#include FT_FONT_FORMATS_H
#include FT_TRUETYPE_TABLES_H
#include FT_MULTIPLE_MASTERS_H
#include FT_OUTLINE_H
#include <hb.h>
#include <hb-ft.h>

static double clamp_d(double v, double lo, double hi) {
    return v < lo ? lo : (v > hi ? hi : v);
}

static uint8_t to_u8(double v) {
    int x = (int)llround(clamp_d(v, 0.0, 1.0) * 255.0);
    return (uint8_t)(x < 0 ? 0 : (x > 255 ? 255 : x));
}

double cs_srgb_to_linear(double c) {
    c = clamp_d(c, 0.0, 1.0);
    return (c <= 0.04045) ? (c / 12.92) : pow((c + 0.055) / 1.055, 2.4);
}

double cs_linear_to_srgb(double y) {
    y = clamp_d(y, 0.0, 1.0);
    return (y <= 0.0031308) ? (y * 12.92) : (1.055 * pow(y, 1.0 / 2.4) - 0.055);
}

double cs_linear_to_Lstar01(double y_lin) {
    double y = clamp_d(y_lin, 0.0, 1.0);
    double f = (y > 0.008856) ? cbrt(y) : (7.787 * y + 16.0 / 116.0);
    return clamp_d((116.0 * f - 16.0) / 100.0, 0.0, 1.0);
}

static void srgb_to_lab(CsRGB c, double *L, double *a, double *b) {
    double r = cs_srgb_to_linear(c.r);
    double g = cs_srgb_to_linear(c.g);
    double bl = cs_srgb_to_linear(c.b);
    double X = (0.4124564 * r + 0.3575761 * g + 0.1804375 * bl) / 0.95047;
    double Y = (0.2126729 * r + 0.7151522 * g + 0.0721750 * bl);
    double Z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * bl) / 1.08883;
    double fx = (X > 0.008856) ? cbrt(X) : (7.787 * X + 16.0 / 116.0);
    double fy = (Y > 0.008856) ? cbrt(Y) : (7.787 * Y + 16.0 / 116.0);
    double fz = (Z > 0.008856) ? cbrt(Z) : (7.787 * Z + 16.0 / 116.0);
    *L = 116.0 * fy - 16.0;
    *a = 500.0 * (fx - fy);
    *b = 200.0 * (fy - fz);
}

double cs_rgb_to_deltaE76(CsRGB c1, CsRGB c2) {
    double L1, a1, b1, L2, a2, b2;
    srgb_to_lab(c1, &L1, &a1, &b1);
    srgb_to_lab(c2, &L2, &a2, &b2);
    return sqrt((L1 - L2) * (L1 - L2) + (a1 - a2) * (a1 - a2) + (b1 - b2) * (b1 - b2));
}

static void build_luts(CsContext *ctx) {
    /* 1. Verbatim main:patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch
     *    SkMaskGamma(gamma=1.8, contrast=0.25), 16 luma buckets. */
    for (int b = 0; b < 16; b++) {
        double src = (double)b / 15.0;
        double dst = 1.0 - src;
        double ls = pow(src, 1.8);
        double ld = pow(dst, 1.8);
        double adj_c = 0.25 * ld;
        for (int i = 0; i < 256; i++) {
            double a = (double)i / 255.0;
            double srca = a + (1.0 - a) * adj_c * a;
            double lo = ld + (ls - ld) * srca;
            double os = pow(clamp_d(lo, 0.0, 1.0), 1.0 / 1.8);
            double res = (fabs(src - dst) > 1e-6) ? ((os - dst) / (src - dst)) : a;
            ctx->skmask_lut[b][i] = to_u8(res);
        }
    }

    /* 2. Cacheable 1D pre-blend coverage LUT approximating C2 (dst = 1 - src).
     *    Same hardware-blend compatibility as SkMaskGamma (Cairo / GTK4 GSK / Skia),
     *    using C2's foreground-dependent gamma(L_fg) and contrast(L_fg). */
    for (int b = 0; b < 16; b++) {
        double src = (double)b / 15.0;
        double dst = 1.0 - src;
        double L_fg = cs_linear_to_Lstar01(cs_srgb_to_linear(src));
        double g = 1.55 - 0.45 * L_fg;
        double ctr = 0.20 * (1.0 - L_fg);
        double ls = pow(src, g);
        double ld = pow(dst, g);
        for (int i = 0; i < 256; i++) {
            double a = (double)i / 255.0;
            double ap = (a * (1.0 + ctr)) / (1.0 + ctr * a);
            double lo = ld + (ls - ld) * ap;
            double os = pow(clamp_d(lo, 0.0, 1.0), 1.0 / g);
            double res = (fabs(src - dst) > 1e-6) ? ((os - dst) / (src - dst)) : ap;
            ctx->c2_lut[b][i] = to_u8(res);
        }
    }
}

int cs_context_init(CsContext *ctx) {
    memset(ctx, 0, sizeof(*ctx));
    if (FT_Init_FreeType(&ctx->lib_clean) != 0) return -1;
    if (FT_Init_FreeType(&ctx->lib_cff_coretext) != 0) {
        FT_Done_FreeType(ctx->lib_clean);
        return -1;
    }

    /* Clean library: disable ALL module stem darkening so outlines are pure */
    FT_Bool no_dark = 1;
    FT_Property_Set(ctx->lib_clean, "autofitter", "no-stem-darkening", &no_dark);
    FT_Property_Set(ctx->lib_clean, "cff",        "no-stem-darkening", &no_dark);
    FT_Property_Set(ctx->lib_clean, "type1",      "no-stem-darkening", &no_dark);
    FT_Property_Set(ctx->lib_clean, "t1cid",      "no-stem-darkening", &no_dark);
    FT_Property_Set(ctx->lib_clean, "truetype",   "no-stem-darkening", &no_dark);

    /* CoreText CFF parity library: exact main bin/clearstem FT_DARKEN_DEFAULT */
    FT_Bool dark_on = 0;
    FT_Int params[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };
    FT_Property_Set(ctx->lib_cff_coretext, "cff",        "no-stem-darkening", &dark_on);
    FT_Property_Set(ctx->lib_cff_coretext, "type1",      "no-stem-darkening", &dark_on);
    FT_Property_Set(ctx->lib_cff_coretext, "t1cid",      "no-stem-darkening", &dark_on);
    FT_Property_Set(ctx->lib_cff_coretext, "autofitter", "no-stem-darkening", &dark_on);
    FT_Property_Set(ctx->lib_cff_coretext, "cff",        "darkening-parameters", params);
    FT_Property_Set(ctx->lib_cff_coretext, "autofitter", "darkening-parameters", params);

    build_luts(ctx);
    return 0;
}

void cs_context_fini(CsContext *ctx) {
    if (ctx->lib_clean)        FT_Done_FreeType(ctx->lib_clean);
    if (ctx->lib_cff_coretext) FT_Done_FreeType(ctx->lib_cff_coretext);
    memset(ctx, 0, sizeof(*ctx));
}

/* ---- Compositors ---- */

static int fg_srgb_bucket16(CsRGB fg) {
    double y_lin = 0.2126 * cs_srgb_to_linear(fg.r)
                 + 0.7152 * cs_srgb_to_linear(fg.g)
                 + 0.0722 * cs_srgb_to_linear(fg.b);
    double y_srgb = cs_linear_to_srgb(y_lin);
    int b = (int)llround(y_srgb * 15.0);
    return b < 0 ? 0 : (b > 15 ? 15 : b);
}

static double blend_pow_ch(double a, double f, double b, double g) {
    double lf = pow(clamp_d(f, 0.0, 1.0), g);
    double lb = pow(clamp_d(b, 0.0, 1.0), g);
    return pow(clamp_d(a * lf + (1.0 - a) * lb, 0.0, 1.0), 1.0 / g);
}

CsRGB cs_composite_opaque(const CsContext *ctx, CsCompMode comp, uint8_t cov_u8,
                          CsRGB fg, double fg_a, CsRGB bg, int bypass_lut) {
    double a_cov = (double)cov_u8 / 255.0;
    double a = a_cov * clamp_d(fg_a, 0.0, 1.0);
    if (a <= 0.0) return bg;
    if (a >= 1.0) return fg;

    if (bypass_lut && comp != CS_COMP_LINEAR) {
        return (CsRGB){ a * fg.r + (1.0 - a) * bg.r,
                        a * fg.g + (1.0 - a) * bg.g,
                        a * fg.b + (1.0 - a) * bg.b };
    }

    switch (comp) {
        case CS_COMP_SRGB:
            return (CsRGB){ a * fg.r + (1.0 - a) * bg.r,
                            a * fg.g + (1.0 - a) * bg.g,
                            a * fg.b + (1.0 - a) * bg.b };

        case CS_COMP_LINEAR: {
            double lr = a * cs_srgb_to_linear(fg.r) + (1.0 - a) * cs_srgb_to_linear(bg.r);
            double lg = a * cs_srgb_to_linear(fg.g) + (1.0 - a) * cs_srgb_to_linear(bg.g);
            double lb = a * cs_srgb_to_linear(fg.b) + (1.0 - a) * cs_srgb_to_linear(bg.b);
            return (CsRGB){ cs_linear_to_srgb(lr), cs_linear_to_srgb(lg), cs_linear_to_srgb(lb) };
        }

        case CS_COMP_SKMASKGAMMA: {
            int b = fg_srgb_bucket16(fg);
            double a_lut = (double)ctx->skmask_lut[b][cov_u8] / 255.0;
            double ae = a_lut * clamp_d(fg_a, 0.0, 1.0);
            return (CsRGB){ ae * fg.r + (1.0 - ae) * bg.r,
                            ae * fg.g + (1.0 - ae) * bg.g,
                            ae * fg.b + (1.0 - ae) * bg.b };
        }

        case CS_COMP_C2_LUT: {
            int b = fg_srgb_bucket16(fg);
            double a_lut = (double)ctx->c2_lut[b][cov_u8] / 255.0;
            double ae = a_lut * clamp_d(fg_a, 0.0, 1.0);
            return (CsRGB){ ae * fg.r + (1.0 - ae) * bg.r,
                            ae * fg.g + (1.0 - ae) * bg.g,
                            ae * fg.b + (1.0 - ae) * bg.b };
        }

        case CS_COMP_C2_TRUE: {
            double y_fg = 0.2126 * cs_srgb_to_linear(fg.r)
                        + 0.7152 * cs_srgb_to_linear(fg.g)
                        + 0.0722 * cs_srgb_to_linear(fg.b);
            double L_fg = cs_linear_to_Lstar01(y_fg);
            double g = 1.55 - 0.45 * L_fg;
            double ctr = 0.20 * (1.0 - L_fg);
            double ap = (a * (1.0 + ctr)) / (1.0 + ctr * a);
            return (CsRGB){ blend_pow_ch(ap, fg.r, bg.r, g),
                            blend_pow_ch(ap, fg.g, bg.g, g),
                            blend_pow_ch(ap, fg.b, bg.b, g) };
        }
    }
    return bg;
}

/* Transparent offscreen surface -> later composited over opaque backdrop!
 * Models real Wayland subsurface / GTK GtkSnapshot opacity/clip FBO / Cairo push_group():
 *   Pass 1: Draw glyph onto cleared transparent buffer (0,0,0,0) -> premultiplied (pr,pg,pb,pa).
 *   Pass 2: Standard compositor layer blend over opaque backdrop:
 *           out = (pr,pg,pb) + (1 - pa) * backdrop (in linear light for CS_COMP_LINEAR, else sRGB). */
CsRGB cs_composite_via_transparent(const CsContext *ctx, CsCompMode comp, uint8_t cov_u8,
                                   CsRGB fg, double fg_a, CsRGB backdrop, int bypass_lut) {
    double a_cov = (double)cov_u8 / 255.0;
    double a = a_cov * clamp_d(fg_a, 0.0, 1.0);
    if (a <= 0.0) return backdrop;

    switch (comp) {
        case CS_COMP_SRGB:
            /* Premul sRGB: pr = fg*a, pa = a -> over backdrop: fg*a + (1-a)*backdrop (associative!) */
            return cs_composite_opaque(ctx, CS_COMP_SRGB, cov_u8, fg, fg_a, backdrop, bypass_lut);

        case CS_COMP_LINEAR: {
            /* Premul linear FBO: pr_lin = to_lin(fg)*a, pa = a -> over backdrop in linear light (EXACT!) */
            return cs_composite_opaque(ctx, CS_COMP_LINEAR, cov_u8, fg, fg_a, backdrop, bypass_lut);
        }

        case CS_COMP_SKMASKGAMMA: {
            /* Cairo / GTK4 GSK premul sRGB offscreen FBO: LUT warps alpha BEFORE Porter-Duff over (0,0,0,0),
             * so surface stores (fg * ae, ae), then layer composites in sRGB over backdrop! */
            int b = fg_srgb_bucket16(fg);
            double ae = bypass_lut ? a : ((double)ctx->skmask_lut[b][cov_u8] / 255.0) * clamp_d(fg_a, 0.0, 1.0);
            return (CsRGB){ ae * fg.r + (1.0 - ae) * backdrop.r,
                            ae * fg.g + (1.0 - ae) * backdrop.g,
                            ae * fg.b + (1.0 - ae) * backdrop.b };
        }

        case CS_COMP_C2_LUT: {
            int b = fg_srgb_bucket16(fg);
            double ae = bypass_lut ? a : ((double)ctx->c2_lut[b][cov_u8] / 255.0) * clamp_d(fg_a, 0.0, 1.0);
            return (CsRGB){ ae * fg.r + (1.0 - ae) * backdrop.r,
                            ae * fg.g + (1.0 - ae) * backdrop.g,
                            ae * fg.b + (1.0 - ae) * backdrop.b };
        }

        case CS_COMP_C2_TRUE: {
            /* What happens if an engine runs actual-background C2 into a transparent surface (0,0,0,0)?
             * In Pass 1, dst is (0,0,0,0) -> C2 computes c_buf = (ap * fg^g + (1-ap)*0)^(1/g) = fg * ap^(1/g)
             * with alpha pa = ap! Wait: when premultiplied color (fg * ap^(1/g)) is later composited over
             * an opaque backdrop in sRGB (c_buf + (1 - ap) * backdrop), bright backgrounds get DARK HALOS
             * because Pass 1 baked bg=0 into the exponent! */
            double y_fg = 0.2126 * cs_srgb_to_linear(fg.r)
                        + 0.7152 * cs_srgb_to_linear(fg.g)
                        + 0.0722 * cs_srgb_to_linear(fg.b);
            double L_fg = cs_linear_to_Lstar01(y_fg);
            double g = 1.55 - 0.45 * L_fg;
            double ctr = 0.20 * (1.0 - L_fg);
            double ap = bypass_lut ? a : (a * (1.0 + ctr)) / (1.0 + ctr * a);
            double pr = blend_pow_ch(ap, fg.r, 0.0, g);
            double pg = blend_pow_ch(ap, fg.g, 0.0, g);
            double pb = blend_pow_ch(ap, fg.b, 0.0, g);
            return (CsRGB){ clamp_d(pr + (1.0 - ap) * backdrop.r, 0.0, 1.0),
                            clamp_d(pg + (1.0 - ap) * backdrop.g, 0.0, 1.0),
                            clamp_d(pb + (1.0 - ap) * backdrop.b, 0.0, 1.0) };
        }
    }
    return backdrop;
}

CsRGB cs_composite_overlap2(const CsContext *ctx, CsCompMode comp,
                            uint8_t cov1, uint8_t cov2,
                            CsRGB fg, double fg_a, CsRGB bg, int bypass_lut) {
    CsRGB mid = cs_composite_opaque(ctx, comp, cov1, fg, fg_a, bg, bypass_lut);
    return cs_composite_opaque(ctx, comp, cov2, fg, fg_a, mid, bypass_lut);
}

/* ---- Exact baseline geometry operators ---- */

/* Exact shipping main:patches/freetype2/0004 TrueType darkening */
static void apply_coretext_tt_embolden(FT_Face face, int wght_override, double ppem,
                                       FT_Outline *outline, double *out_dx, double *out_dy) {
    if (out_dx) *out_dx = 0.0;
    if (out_dy) *out_dy = 0.0;
    int ppem_i = (int)llround(ppem);
    if (ppem_i < 4 || outline->n_contours <= 0) return;

    int weight = 400;
    if (face) {
        TT_OS2 *os2 = (TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
        if (os2 && os2->version != 0xFFFFU && os2->usWeightClass >= 100 && os2->usWeightClass <= 1000)
            weight = os2->usWeightClass;
        if (wght_override >= 100 && wght_override <= 1000) weight = wght_override;
    }
    if (weight < 100) weight = 100;
    if (weight > 900) weight = 900;

    int stem_per_1000 = 40 + (weight * 35) / 400;
    long scaled_stem = (long)stem_per_1000 * (long)ppem_i;
    const int x1 = 500, y1 = 325, x2 = 1000, y2 = 250, x3 = 1667, y3 = 200, x4 = 2333, y4 = 0;
    long y_mpx = 0;
    if (scaled_stem < x1) y_mpx = y1;
    else if (scaled_stem < x2) y_mpx = y1 + ((scaled_stem - x1) * (y2 - y1)) / (x2 - x1);
    else if (scaled_stem < x3) y_mpx = y2 + ((scaled_stem - x2) * (y3 - y2)) / (x3 - x2);
    else if (scaled_stem < x4) y_mpx = y3 + ((scaled_stem - x3) * (y4 - y3)) / (x4 - x3);
    else y_mpx = y4;

    if (y_mpx <= 0) return;
    if (outline->n_contours > 6) y_mpx = (y_mpx * 6) / outline->n_contours;

    FT_Pos sx = (FT_Pos)((y_mpx * 64 + 500) / 1000);
    if (sx > 64) sx = 64;
    FT_Pos sy = (sx * 2 + 1) / 3;
    if (sx > 0 || sy > 0) {
        /* Verbatim main ttgload.c: non-centered FT_Outline_EmboldenXY */
        FT_Outline_EmboldenXY(outline, sx, sy);
    }
    if (out_dx) *out_dx = sx / 64.0;
    if (out_dy) *out_dy = sy / 64.0;
}

/* Exact PR #13: 5 linear Rec.709 luminance buckets + multiplicative span/160 guard */
static void apply_pr13_macos_embolden(FT_Outline *o, double ppem, CsRGB fg, double strength,
                                      double *out_dx, double *out_dy) {
    if (out_dx) *out_dx = 0.0;
    if (out_dy) *out_dy = 0.0;
    if (strength <= 0.0 || o->n_contours <= 0) return;

    double y_lin = 0.2126 * cs_srgb_to_linear(fg.r)
                 + 0.7152 * cs_srgb_to_linear(fg.g)
                 + 0.0722 * cs_srgb_to_linear(fg.b);
    int bucket = (int)(4.0 * y_lin + 0.5);
    if (bucket < 0) bucket = 0;
    if (bucket > 4) bucket = 4;

    double slope = 0.01176 + 0.02084 * ((double)bucket / 4.0);
    double x = fmin(0.603, ppem * slope) * strength;
    double y = x;

    if (o->n_contours > 1) {
        double limit = (o->n_contours >= 8) ? 0.5 : 1.0;
        int first = 0;
        for (int i = 0; i < o->n_contours; i++) {
            int end = o->contours[i];
            FT_Pos xmin = o->points[first].x, xmax = xmin;
            FT_Pos ymin = o->points[first].y, ymax = ymin;
            for (int j = first + 1; j <= end; j++) {
                if (o->points[j].x < xmin) xmin = o->points[j].x;
                if (o->points[j].x > xmax) xmax = o->points[j].x;
                if (o->points[j].y < ymin) ymin = o->points[j].y;
                if (o->points[j].y > ymax) ymax = o->points[j].y;
            }
            FT_Pos span = (xmax - xmin) < (ymax - ymin) ? (xmax - xmin) : (ymax - ymin);
            if (span < 160) {
                double f = (double)span / 160.0;
                if (f < limit) limit = f;
            }
            first = end + 1;
        }
        x *= limit;
        y *= limit;
    }

    /* Verbatim PR #13: dx = (FT_Pos)(x * 32 + 0.5) is per-edge (half of total);
     * FT_Outline_EmboldenXY(o, 2*dx, 2*dy) then expands total width by ~x px. */
    FT_Pos dx = (FT_Pos)(x * 32.0 + 0.5);
    FT_Pos dy = (FT_Pos)(y * 32.0 + 0.5);
    if (dx > 0 || dy > 0) {
        FT_Outline_EmboldenXY(o, 2 * dx, 2 * dy);
        FT_Outline_Translate(o, -dx, -dy);
    }
    if (out_dx) *out_dx = (2.0 * dx) / 64.0;
    if (out_dy) *out_dy = (2.0 * dy) / 64.0;
}

static void apply_var_wght(FT_Face face, int wght) {
    if (!face || wght <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed coords[16];
    FT_UInt n = mm->num_axis < 16 ? mm->num_axis : 16;
    for (FT_UInt i = 0; i < n; i++) {
        coords[i] = mm->axis[i].def;
        if (mm->axis[i].tag == FT_MAKE_TAG('w','g','h','t')) {
            FT_Fixed v = (FT_Fixed)wght << 16;
            if (v < mm->axis[i].minimum) v = mm->axis[i].minimum;
            if (v > mm->axis[i].maximum) v = mm->axis[i].maximum;
            coords[i] = v;
        }
    }
    FT_Set_Var_Design_Coordinates(face, n, coords);
    FT_Done_MM_Var(face->glyph->library, mm);
}

static int is_cff_format(FT_Face face) {
    const char *fmt = FT_Get_Font_Format(face);
    if (!fmt) return 0;
    return (strcmp(fmt, "CFF") == 0 || strcmp(fmt, "Type 1") == 0 || strcmp(fmt, "CID Type 1") == 0);
}

int cs_rasterize_glyph(CsContext *ctx, const char *font_path, int face_index, int wght_override,
                       FT_Face clean_face, FT_Face cff_ct_face, FT_UInt gid,
                       double ppem, double subpx_x, const CsPipeline *pipe,
                       CsRGB fg, int face_pixel_bypass,
                       CsGlyphMask *out_mask, PgocResult *out_pgoc) {
    (void)font_path; (void)face_index;
    if (out_pgoc) memset(out_pgoc, 0, sizeof(*out_pgoc));
    if (!ctx || !clean_face || !pipe || !out_mask) return -1;

    static FT_Vector      work_pts[PGOC_MAX_FLAT_PTS];
    static unsigned char  work_tags[PGOC_MAX_FLAT_PTS];
    static unsigned short work_cont[PGOC_MAX_CONTOURS];

    int cff_native_ct = (pipe->geom == CS_GEOM_CORETEXT && cff_ct_face != NULL && is_cff_format(clean_face));
    FT_Outline outline = {0};
    double cff_delta_x = 0.0;

    if (cff_native_ct) {
        /* TRUE production parity for CFF: run FreeType's native CFF stem darkening directly! */
        FT_Size_RequestRec req = {0};
        req.type = FT_SIZE_REQUEST_TYPE_NOMINAL;
        req.height = (FT_Long)llround(ppem * 64.0);
        FT_Request_Size(cff_ct_face, &req);

        FT_Int32 lflags = FT_LOAD_NO_BITMAP;
        if (pipe->hint == CS_HINT_SLIGHT) lflags |= FT_LOAD_TARGET_LIGHT;
        else                              lflags |= FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT;

        if (FT_Load_Glyph(cff_ct_face, gid, lflags) != 0) return -1;
        if (cff_ct_face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return -1;
        const FT_Outline *src = &cff_ct_face->glyph->outline;
        if (src->n_points <= 0 || src->n_points > PGOC_MAX_FLAT_PTS || src->n_contours > PGOC_MAX_CONTOURS)
            return -1;

        outline.n_points = src->n_points;
        outline.n_contours = src->n_contours;
        outline.flags = src->flags;
        outline.points = work_pts;
        outline.tags = work_tags;
        outline.contours = work_cont;
        memcpy(work_pts, src->points, (size_t)src->n_points * sizeof(FT_Vector));
        memcpy(work_tags, src->tags, (size_t)src->n_points);
        memcpy(work_cont, src->contours, (size_t)src->n_contours * sizeof(short));

        /* Measure approximate CFF native darkening delta against clean outline for telemetry */
        FT_BBox b_ct, b_cl;
        FT_Outline_Get_CBox(&outline, &b_ct);
        FT_Request_Size(clean_face, &req);
        if (FT_Load_Glyph(clean_face, gid, lflags) == 0) {
            FT_Outline_Get_CBox(&clean_face->glyph->outline, &b_cl);
            cff_delta_x = ((b_ct.xMax - b_ct.xMin) - (b_cl.xMax - b_cl.xMin)) / 64.0;
        }
        if (out_pgoc) {
            out_pgoc->dx_px = cff_delta_x;
            out_pgoc->dy_px = cff_delta_x;
        }
    } else {
        /* Load clean outline (orthogonal hinting: H0 unhinted via FT_LOAD_NO_SCALE or H1 FT_LOAD_TARGET_LIGHT) */
        if (pipe->hint == CS_HINT_SLIGHT && !face_pixel_bypass) {
            FT_Size_RequestRec req = {0};
            req.type = FT_SIZE_REQUEST_TYPE_NOMINAL;
            req.height = (FT_Long)llround(ppem * 64.0);
            FT_Request_Size(clean_face, &req);
            if (FT_Load_Glyph(clean_face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_TARGET_LIGHT) != 0)
                return -1;
            if (clean_face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return -1;
            const FT_Outline *src = &clean_face->glyph->outline;
            if (src->n_points <= 0 || src->n_points > PGOC_MAX_FLAT_PTS || src->n_contours > PGOC_MAX_CONTOURS)
                return -1;
            outline.n_points = src->n_points;
            outline.n_contours = src->n_contours;
            outline.flags = src->flags;
            outline.points = work_pts;
            outline.tags = work_tags;
            outline.contours = work_cont;
            memcpy(work_pts, src->points, (size_t)src->n_points * sizeof(FT_Vector));
            memcpy(work_tags, src->tags, (size_t)src->n_points);
            memcpy(work_cont, src->contours, (size_t)src->n_contours * sizeof(short));
        } else {
            if (FT_Load_Glyph(clean_face, gid,
                              FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING |
                              FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) != 0)
                return -1;
            if (clean_face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return -1;
            const FT_Outline *src = &clean_face->glyph->outline;
            if (src->n_points <= 0 || src->n_points > PGOC_MAX_FLAT_PTS || src->n_contours > PGOC_MAX_CONTOURS)
                return -1;
            double scale = (ppem * 64.0) / (double)clean_face->units_per_EM;
            outline.n_points = src->n_points;
            outline.n_contours = src->n_contours;
            outline.flags = src->flags;
            outline.points = work_pts;
            outline.tags = work_tags;
            outline.contours = work_cont;
            for (int k = 0; k < src->n_points; k++) {
                work_pts[k].x = (FT_Pos)llround((double)src->points[k].x * scale);
                work_pts[k].y = (FT_Pos)llround((double)src->points[k].y * scale);
                work_tags[k]  = src->tags[k];
            }
            memcpy(work_cont, src->contours, (size_t)src->n_contours * sizeof(short));
        }

        /* Apply Stage-2 geometry operator */
        double dx = 0.0, dy = 0.0;
        switch (pipe->geom) {
            case CS_GEOM_STOCK:
                break;
            case CS_GEOM_CORETEXT:
                apply_coretext_tt_embolden(clean_face, wght_override, ppem, &outline, &dx, &dy);
                if (out_pgoc) { out_pgoc->dx_px = dx; out_pgoc->dy_px = dy; }
                break;
            case CS_GEOM_MACOS13:
                apply_pr13_macos_embolden(&outline, ppem, fg, pipe->strength > 0 ? pipe->strength : 1.0, &dx, &dy);
                if (out_pgoc) { out_pgoc->dx_px = dx; out_pgoc->dy_px = dy; }
                break;
            case CS_GEOM_PGOC:
            case CS_GEOM_HYDRAULIC: {
                PgocParams pp = pgoc_default_params(
                    pipe->geom == CS_GEOM_PGOC ? PGOC_MODE_PGOC : PGOC_MODE_HYDRAULIC,
                    pipe->strength);
                if (pipe->w0_px > 0.0)        pp.w0_px        = pipe->w0_px;
                if (pipe->delta_max_px > 0.0) pp.delta_max_px = pipe->delta_max_px;
                pp.force_bypass      = pipe->force_bypass;
                pp.pixel_grid_bypass = face_pixel_bypass;
                pgoc_compensate_outline(&outline, &pp, &ctx->pgoc_sc, out_pgoc);
                break;
            }
        }
    }

    /* Rasterize outline with exact fractional subpixel shift */
    if (fabs(subpx_x) > 1e-6) {
        FT_Outline_Translate(&outline, (FT_Pos)llround(subpx_x * 64.0), 0);
    }

    FT_BBox cbox;
    FT_Outline_Get_CBox(&outline, &cbox);
    int x0 = (int)floor(cbox.xMin / 64.0) - 2;
    int y0 = (int)floor(cbox.yMin / 64.0) - 2;
    int x1 = (int)ceil(cbox.xMax / 64.0) + 2;
    int y1 = (int)ceil(cbox.yMax / 64.0) + 2;
    int w = x1 - x0, h = y1 - y0;
    if (w <= 0 || h <= 0 || w > 240 || h > 240) return -1;

    FT_Outline_Translate(&outline, -(FT_Pos)x0 * 64, -(FT_Pos)y0 * 64);
    memset(out_mask->cov, 0, (size_t)(w * h));

    FT_Bitmap bmp = {0};
    bmp.rows = (unsigned int)h;
    bmp.width = (unsigned int)w;
    bmp.pitch = w;
    bmp.buffer = out_mask->cov;
    bmp.num_grays = 256;
    bmp.pixel_mode = FT_PIXEL_MODE_GRAY;

    FT_Raster_Params rp = {0};
    rp.target = &bmp;
    rp.flags  = FT_RASTER_FLAG_AA;

    if (FT_Outline_Render(ctx->lib_clean, &outline, &rp) != 0) return -1;
    out_mask->width  = w;
    out_mask->height = h;
    out_mask->left   = x0;
    out_mask->top    = y1;
    return 0;
}

/* ---- Split geometric (cov>=128) vs optical (composited BoW ink>=128) counter topology ---- */

static void flood_count_holes(const uint8_t *buf, int w, int h,
                              int *out_holes, int *out_area, int *out_aperture) {
    *out_holes = 0; *out_area = 0; *out_aperture = 0;
    if (w <= 2 || h <= 2) return;

    static uint8_t  vis[260 * 260];
    static uint32_t q[260 * 260];
    int pw = w + 2, ph = h + 2;
    memset(vis, 0, (size_t)(pw * ph));

    int b_min_x = w, b_max_x = -1, b_min_y = h, b_max_y = -1;
    for (int r = 0; r < h; r++) {
        for (int c = 0; c < w; c++) {
            if (buf[r * w + c] >= 128) {
                if (c < b_min_x) b_min_x = c;
                if (c > b_max_x) b_max_x = c;
                if (r < b_min_y) b_min_y = r;
                if (r > b_max_y) b_max_y = r;
            }
        }
    }

    const int dx4[4] = { 1, -1, 0, 0 }, dy4[4] = { 0, 0, 1, -1 };
    int qh = 0, qt = 0;
    vis[0] = 1; q[qt++] = 0;
    while (qh < qt) {
        uint32_t cur = q[qh++];
        int x = (int)(cur % (uint32_t)pw), y = (int)(cur / (uint32_t)pw);
        for (int d = 0; d < 4; d++) {
            int nx = x + dx4[d], ny = y + dy4[d];
            if (nx < 0 || ny < 0 || nx >= pw || ny >= ph) continue;
            int idx = ny * pw + nx;
            if (vis[idx]) continue;
            uint8_t v = (nx >= 1 && nx <= w && ny >= 1 && ny <= h) ? buf[(ny - 1) * w + (nx - 1)] : 0;
            if (v < 128) { vis[idx] = 1; q[qt++] = (uint32_t)idx; }
        }
    }

    int holes = 0, area = 0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int pidx = (y + 1) * pw + (x + 1);
            if (buf[y * w + x] < 128 && vis[pidx] == 0) {
                holes++;
                vis[pidx] = 2;
                qh = 0; qt = 0; q[qt++] = (uint32_t)(y * w + x);
                while (qh < qt) {
                    uint32_t cur = q[qh++];
                    int cx = (int)(cur % (uint32_t)w), cy = (int)(cur / (uint32_t)w);
                    area++;
                    for (int d = 0; d < 4; d++) {
                        int nx = cx + dx4[d], ny = cy + dy4[d];
                        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                        int npidx = (ny + 1) * pw + (nx + 1);
                        if (vis[npidx]) continue;
                        if (buf[ny * w + nx] < 128) {
                            vis[npidx] = 2;
                            q[qt++] = (uint32_t)(ny * w + nx);
                        }
                    }
                }
            }
        }
    }

    int aper = 0;
    if (b_max_x > b_min_x && b_max_y > b_min_y) {
        for (int y = b_min_y; y <= b_max_y; y++)
            for (int x = b_min_x; x <= b_max_x; x++)
                if (buf[y * w + x] < 128 && vis[(y + 1) * pw + (x + 1)] == 1)
                    aper++;
    }
    *out_holes = holes; *out_area = area; *out_aperture = aper;
}

void cs_measure_counters_split(const CsContext *ctx, const CsGlyphMask *mask,
                               CsCompMode comp, int bypass_lut,
                               CsCounterSplit *out) {
    memset(out, 0, sizeof(*out));
    int w = mask->width, h = mask->height;
    if (w <= 2 || h <= 2) return;

    /* 1. Pure geometric counters on raw pre-composited analytic coverage (cov >= 128) */
    int dummy_ap = 0;
    flood_count_holes(mask->cov, w, h, &out->geom_holes, &out->geom_area_px, &dummy_ap);

    /* 2. Composited BoW optical counters on ink = round((1 - Y_srgb) * 255) >= 128 */
    static uint8_t ink[256 * 256];
    for (int i = 0; i < w * h; i++) {
        CsRGB y = cs_composite_opaque(ctx, comp, mask->cov[i], (CsRGB){0,0,0}, 1.0, (CsRGB){1,1,1}, bypass_lut);
        ink[i] = to_u8(1.0 - y.r);
    }
    flood_count_holes(ink, w, h, &out->opt_holes, &out->opt_area_px, &out->opt_aperture_px);
    out->opt_wall_broken = (out->geom_holes > out->opt_holes) ? (out->geom_holes - out->opt_holes) : 0;
}

/* ---- Interactive UTF-8 HarfBuzz Text Renderer ---- */

int cs_render_text_rgba(CsContext *ctx, const char *font_path, int face_index, int wght_override,
                        double ppem, const char *utf8_text, const CsPipeline *pipe,
                        CsRGB fg, double fg_alpha, CsRGB bg, int bg_checkerboard,
                        uint8_t *out_rgba, int max_w, int max_h,
                        CsTextRenderStats *out_stats) {
    if (out_stats) memset(out_stats, 0, sizeof(*out_stats));
    if (!ctx || !font_path || !utf8_text || !pipe || !out_rgba || max_w <= 0 || max_h <= 0)
        return -1;

    FT_Face clean_face = NULL, cff_face = NULL;
    if (FT_New_Face(ctx->lib_clean, font_path, face_index, &clean_face) != 0) return -1;
    apply_var_wght(clean_face, wght_override);

    int cff = is_cff_format(clean_face);
    if (cff && pipe->geom == CS_GEOM_CORETEXT) {
        if (FT_New_Face(ctx->lib_cff_coretext, font_path, face_index, &cff_face) == 0) {
            apply_var_wght(cff_face, wght_override);
        }
    }

    double mean_fgrid = 0.0;
    int pixel_bypass = pgoc_detect_face_pixel_grid(clean_face, ppem, &ctx->pgoc_sc, &mean_fgrid);
    int bypass_lut = (pipe->force_bypass || pixel_bypass) ? 1 : 0;

    /* Shape with HarfBuzz using exact fractional design advances (FT_LOAD_NO_SCALE) */
    FT_Size_RequestRec req = {0};
    req.type = FT_SIZE_REQUEST_TYPE_NOMINAL;
    req.height = (FT_Long)llround(ppem * 64.0);
    FT_Request_Size(clean_face, &req);

    hb_font_t *hbf = hb_ft_font_create_referenced(clean_face);
    hb_ft_font_set_load_flags(hbf, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_BITMAP);

    /* Split text into lines on '\n' */
    const int pad_x = 12, pad_y = 10;
    int line_h = (int)ceil(ppem * 1.42);
    if (line_h < 14) line_h = 14;
    int asc = (int)ceil((double)clean_face->ascender * ppem / (double)clean_face->units_per_EM);
    if (asc < (int)(ppem * 0.75)) asc = (int)ceil(ppem * 0.85);

    /* Fill background canvas (solid or checkerboard for semi-transparent alpha checks) */
    for (int y = 0; y < max_h; y++) {
        for (int x = 0; x < max_w; x++) {
            CsRGB b = bg;
            if (bg_checkerboard) {
                int cell = ((x / 8) + (y / 8)) & 1;
                b = cell ? (CsRGB){0.84, 0.84, 0.84} : (CsRGB){0.62, 0.62, 0.62};
            }
            size_t idx = (size_t)(y * max_w + x) * 4;
            out_rgba[idx + 0] = to_u8(b.r);
            out_rgba[idx + 1] = to_u8(b.g);
            out_rgba[idx + 2] = to_u8(b.b);
            out_rgba[idx + 3] = 255;
        }
    }

    int cur_y = pad_y + asc;
    int max_used_x = pad_x;
    int total_glyphs = 0;
    double sum_dx = 0.0, sum_dy = 0.0;

    static CsGlyphMask gmask;
    const char *p = utf8_text;
    while (*p && cur_y - asc < max_h) {
        const char *nl = strchr(p, '\n');
        int len = nl ? (int)(nl - p) : (int)strlen(p);

        hb_buffer_t *buf = hb_buffer_create();
        hb_buffer_add_utf8(buf, p, len, 0, len);
        hb_buffer_guess_segment_properties(buf);
        hb_shape(hbf, buf, NULL, 0);

        unsigned int ng = 0;
        hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &ng);
        hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &ng);

        double pen_x = (double)pad_x;
        for (unsigned int i = 0; i < ng; i++) {
            double gx = pen_x + pos[i].x_offset / 64.0;
            double gy = (double)cur_y - pos[i].y_offset / 64.0;
            int ix = (int)floor(gx);
            double frac_x = gx - (double)ix;

            PgocResult pr = {0};
            if (cs_rasterize_glyph(ctx, font_path, face_index, wght_override,
                                   clean_face, cff_face, infos[i].codepoint,
                                   ppem, frac_x, pipe, fg, pixel_bypass,
                                   &gmask, &pr) == 0) {
                total_glyphs++;
                sum_dx += pr.dx_px;
                sum_dy += pr.dy_px;

                int dst_x0 = ix + gmask.left;
                int dst_y0 = (int)llround(gy) - gmask.top;
                for (int r = 0; r < gmask.height; r++) {
                    int dy = dst_y0 + r;
                    if (dy < 0 || dy >= max_h) continue;
                    for (int c = 0; c < gmask.width; c++) {
                        uint8_t cov = gmask.cov[r * gmask.width + c];
                        if (cov == 0) continue;
                        int dx = dst_x0 + c;
                        if (dx < 0 || dx >= max_w) continue;
                        size_t idx = (size_t)(dy * max_w + dx) * 4;
                        CsRGB cur_bg = {
                            out_rgba[idx + 0] / 255.0,
                            out_rgba[idx + 1] / 255.0,
                            out_rgba[idx + 2] / 255.0
                        };
                        CsRGB out_c = cs_composite_opaque(ctx, pipe->comp, cov, fg, fg_alpha, cur_bg, bypass_lut);
                        out_rgba[idx + 0] = to_u8(out_c.r);
                        out_rgba[idx + 1] = to_u8(out_c.g);
                        out_rgba[idx + 2] = to_u8(out_c.b);
                        out_rgba[idx + 3] = 255;
                    }
                }
            }
            pen_x += pos[i].x_advance / 64.0;
        }
        if ((int)ceil(pen_x) + pad_x > max_used_x) max_used_x = (int)ceil(pen_x) + pad_x;
        hb_buffer_destroy(buf);

        cur_y += line_h;
        if (!nl) break;
        p = nl + 1;
    }

    hb_font_destroy(hbf);
    if (cff_face) FT_Done_Face(cff_face);
    FT_Done_Face(clean_face);

    if (out_stats) {
        out_stats->width        = max_used_x < max_w ? max_used_x : max_w;
        out_stats->height       = (cur_y - asc + pad_y) < max_h ? (cur_y - asc + pad_y) : max_h;
        out_stats->n_glyphs     = total_glyphs;
        out_stats->mean_dx_px   = total_glyphs ? (sum_dx / total_glyphs) : 0.0;
        out_stats->mean_dy_px   = total_glyphs ? (sum_dy / total_glyphs) : 0.0;
        out_stats->mean_fgrid   = mean_fgrid;
        out_stats->pixel_bypass = pixel_bypass;
        out_stats->is_cff       = cff;
    }
    return 0;
}
