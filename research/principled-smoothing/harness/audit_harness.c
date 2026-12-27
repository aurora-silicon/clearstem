/*
 * Clearstem Principled Font Smoothing — Audited Reference Renderer & Baseline Verification Harness (v2)
 *
 * Addresses all 12 methodological & source-review audit requirements:
 *  1. Exact PR #13 reproduction:
 *       - A5a_pr13_encoded : PR #13 outline dilation (5 linear-luma buckets, exact span/160 guard,
 *                            n_contours>=8 0.5x guard, exact 26.6 rounding) + encoded sRGB blending
 *                            (the ACTUAL shipping PR #13 behavior: clearstem_cairo_state == 4).
 *       - A5b_pr13_linear  : PR #13 outline dilation + IEC linear-light blending (isolated control).
 *  2. Exact shipping Clearstem coretext reproduction (A4_shipping_coretext):
 *       - Exact FreeType tt_compute_darkening_26_6 (OS/2 + variable wght, 500,325..2333,0,
 *         n_contours>6, sy=(sy*2+1)/3, 26.6 rounding, non-centered FT_Outline_EmboldenXY)
 *       - Exact Cairo/GTK4 SkTMaskGamma_build_correcting_lut (16 buckets, p1=1.8, p2=0.25,
 *         srca = a + (1-a)*adj_contrast*a, res=(from_lin(lin_out)-dst)/(src-dst), uint8 LUT)
 *         followed by standard encoded Porter-Duff over compositing!
 *       - Plus cross-verification helper against exact LUT byte outputs.
 *  3. Complete factorial controls:
 *       - B1_stock_srgb       : H0 + G0 + C0 (encoded sRGB)
 *       - B2_stock_slight_srgb: H1 (hintslight) + G0 + C0
 *       - B3_cont_y_only_srgb : H2 (continuous Y) + G0 + C0 (NO geometry compensation!)
 *       - B4_stock_linear     : H0 + G0 + C1 (exact IEC linear-light)
 *       - B5_g0_c2_only       : H0 + G0 + C2_fg_gamma (compositor C2 WITHOUT PGOC geometry!)
 *       - B6_pgoc_srgb        : H0 + G4_PGOC + C0 (PGOC geometry WITH plain sRGB!)
 *       - B7_pgoc_linear      : H0 + G4_PGOC + C1 (PGOC geometry WITH exact linear-light!)
 *       - B8_pgoc_ship_lut    : H0 + G4_PGOC + C_SHIP_LUT (PGOC geometry WITH shipping SkMaskGamma LUT!)
 *       - A3_coverage_only    : H0 + G0 + C3_cov_only
 *       - A4_shipping_coretext: H0 + G1_SHIP_CT + C_SHIP_LUT (exact shipping Clearstem coretext!)
 *       - A5a_pr13_encoded    : H0 + G2_PR13 + C0 (ACTUAL PR #13!)
 *       - A5b_pr13_linear     : H0 + G2_PR13 + C1 (PR #13 + linear light control)
 *       - A6_pgoc_c2          : H0 + G4_PGOC + C2_fg_gamma
 *       - A7_pgoc_cont_y_c2   : H2 + G4_PGOC + C2_fg_gamma
 *       - A8_g3_ref_opt_c2    : H0 + G3_REF_LFS + C2_fg_gamma
 *  4. Controlled RGB foreground/background, semi-transparency & layered compositing suite
 *     quantifying exact chromatic error (deltaE / CIE Lab & linear luminance error) of sRGB vs
 *     linear-light vs shipping SkMaskGamma LUT vs C2!
 *  5. Genuine independent layout/metrics audit: compares HarfBuzz advances, FT_Load_Glyph
 *     linearHoriAdvance vs hinted horiAdvance, and exact post-transform CBox vs rasterized pixels
 *     (never hardcoding advance_err = 0!).
 *  6. Connected-component 4-connected topology, counter-hole count, interior open pixel area,
 *     and aperture-preservation metrics ported 1:1 from Clearstem's hardened corpus_bench / metrics.rs.
 *  7. Exact byte-level (0 tolerance, exact uint8 RGB comparison) pixel-font audit over the UNION
 *     of original and modified bounding boxes, BOTH BoW & WoB polarities, and multiple fractional
 *     origins (0.0, 0.25, 0.5, 0.75 px).
 *  8. Exhaustive pixel-grid detector false-positive audit across ALL ordinary dev + held-out +
 *     unseen faces (117 non-pixel faces × 8 sizes × every glyph) reporting glyph-level & face-level FP rates.
 *  9. H2 Continuous-Y safety & smoothness audit: contour/point/tag correspondence, composite glyphs,
 *     tricky fonts, fractional ppem sweep (10.0..24.0 in 0.25 ppem steps) measuring max per-step
 *     vertex jump and outline Hausdorff discontinuity!
 * 10. Real allocation accounting (tracking FT_Outline_New vs true zero-alloc in-place scratch) and
 *     isolated timing breakdown (Stage 1 hint µs, Stage 2 geom µs, Stage 3 raster µs, comp µs).
 * 11. Sensitivity & simpler-alternative ablation on dev corpus (varying w0, delta_max, C2 gamma,
 *     and testing simpler alternatives like 1-param geometric curve G4_SIMPLE & plain C1/C_SHIP_LUT).
 * 12. Glyph-level distribution & worst-case reporting (p50, p90, p99, worst-case glyph ID + face
 *     for G4 vs G3 discrepancy, stem/hairline contrast, weight progression, diacritics, counter loss).
 */

#define _POSIX_C_SOURCE 200809L

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_OUTLINE_H
#include FT_TRUETYPE_TABLES_H
#include FT_MULTIPLE_MASTERS_H
#include FT_BBOX_H
#include FT_MODULE_H

#include <hb.h>
#include <hb-ft.h>

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

/* ============================================================================
 * Utilities & Color Science (IEC 61966-2-1 sRGB, Rec.709 Y, CIE Lab deltaE76)
 * ============================================================================ */

static inline double clampd(double x, double lo, double hi) {
    return x < lo ? lo : (x > hi ? hi : x);
}

static inline double smoothstep(double edge0, double edge1, double x) {
    if (fabs(edge1 - edge0) < 1e-12) return x >= edge1 ? 1.0 : 0.0;
    double t = clampd((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

static inline double srgb_to_linear(double c) {
    c = clampd(c, 0.0, 1.0);
    if (c <= 0.04045) return c / 12.92;
    return pow((c + 0.055) / 1.055, 2.4);
}

static inline double linear_to_srgb(double l) {
    l = clampd(l, 0.0, 1.0);
    if (l <= 0.0031308) return 12.92 * l;
    return 1.055 * pow(l, 1.0 / 2.4) - 0.055;
}

static inline double gamma_to_linear(double g, double c) {
    c = clampd(c, 0.0, 1.0);
    if (g <= 0.0) return srgb_to_linear(c);
    return pow(c, g);
}

static inline double linear_to_gamma(double g, double y) {
    y = clampd(y, 0.0, 1.0);
    if (g <= 0.0) return linear_to_srgb(y);
    return pow(y, 1.0 / g);
}

static inline double linear_to_Lstar01(double Y) {
    Y = clampd(Y, 0.0, 1.0);
    const double eps = 216.0 / 24389.0;
    const double kappa = 24389.0 / 27.0;
    double L = (Y > eps) ? (116.0 * cbrt(Y) - 16.0) : (kappa * Y);
    return clampd(L / 100.0, 0.0, 1.0);
}

typedef struct { double r, g, b; } RGB;

static void srgb_to_lab(RGB c, double *L, double *a, double *b_out) {
    double rl = srgb_to_linear(c.r);
    double gl = srgb_to_linear(c.g);
    double bl = srgb_to_linear(c.b);
    /* sRGB D65 -> XYZ */
    double X = 0.4124564 * rl + 0.3575761 * gl + 0.1804375 * bl;
    double Y = 0.2126729 * rl + 0.7151522 * gl + 0.0721750 * bl;
    double Z = 0.0193339 * rl + 0.1191920 * gl + 0.9503041 * bl;
    double xr = X / 0.95047, yr = Y / 1.00000, zr = Z / 1.08883;
    const double eps = 216.0 / 24389.0;
    const double kap = 24389.0 / 27.0;
    double fx = (xr > eps) ? cbrt(xr) : (kap * xr + 16.0) / 116.0;
    double fy = (yr > eps) ? cbrt(yr) : (kap * yr + 16.0) / 116.0;
    double fz = (zr > eps) ? cbrt(zr) : (kap * zr + 16.0) / 116.0;
    *L = 116.0 * fy - 16.0;
    *a = 500.0 * (fx - fy);
    *b_out = 200.0 * (fy - fz);
}

static double deltaE76(RGB c1, RGB c2) {
    double L1, a1, b1, L2, a2, b2;
    srgb_to_lab(c1, &L1, &a1, &b1);
    srgb_to_lab(c2, &L2, &a2, &b2);
    return sqrt((L1 - L2) * (L1 - L2) + (a1 - a2) * (a1 - a2) + (b1 - b2) * (b1 - b2));
}

static inline double now_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1e6 + (double)ts.tv_nsec * 1e-3;
}

static int cmp_double(const void *a, const void *b) {
    double da = *(const double *)a, db = *(const double *)b;
    return (da < db) ? -1 : (da > db ? 1 : 0);
}

/* ============================================================================
 * Exact Shipping Clearstem Cairo/GTK4 SkTMaskGamma 16-Bucket LUT (Audit Item 2)
 * Copied verbatim from main:patches/cairo/0001-clearstem-polarity-linear-glyph-gamma.patch
 * ============================================================================ */

#define SHIP_LUMA_BUCKETS 16
static uint8_t ship_coretext_lut[SHIP_LUMA_BUCKETS][256];
static uint8_t ship_lin_to_bucket[4097];
static int ship_lut_inited = 0;

static void init_shipping_coretext_lut(void) {
    if (ship_lut_inited) return;
    const double p1 = 1.8, p2 = 0.25;
    for (int i = 0; i <= 4096; i++) {
        double luma = linear_to_srgb((double)i / 4096.0);
        int bkt = (int)(luma * (double)(SHIP_LUMA_BUCKETS - 1) + 0.5);
        if (bkt < 0) bkt = 0;
        if (bkt >= SHIP_LUMA_BUCKETS) bkt = SHIP_LUMA_BUCKETS - 1;
        ship_lin_to_bucket[i] = (uint8_t)bkt;
    }
    for (int b = 0; b < SHIP_LUMA_BUCKETS; b++) {
        double src = (double)b / (double)(SHIP_LUMA_BUCKETS - 1);
        ship_coretext_lut[b][0] = 0;
        ship_coretext_lut[b][255] = 255;
        double lin_src = gamma_to_linear(p1, src);
        double dst = 1.0 - src;
        double lin_dst = gamma_to_linear(p1, dst);
        double adj_contrast = p2 * lin_dst;
        int near_mid = (fabs(src - dst) < (1.0 / 256.0));
        for (int i = 1; i < 255; i++) {
            double raw_a = (double)i / 255.0;
            double srca = raw_a + ((1.0 - raw_a) * adj_contrast * raw_a);
            double res;
            if (near_mid) {
                res = srca;
            } else {
                double lin_out = lin_src * srca + (1.0 - srca) * lin_dst;
                double srgb_out = linear_to_gamma(p1, lin_out);
                res = (srgb_out - dst) / (src - dst);
            }
            int out = (int)(clampd(res, 0.0, 1.0) * 255.0 + 0.5);
            if (out < 1) out = 1;
            if (out > 255) out = 255;
            ship_coretext_lut[b][i] = (uint8_t)out;
        }
    }
    ship_lut_inited = 1;
}

static inline int shipping_luma_bucket_rgb(RGB fg) {
    double y_lin = 0.2126 * srgb_to_linear(fg.r)
                 + 0.7152 * srgb_to_linear(fg.g)
                 + 0.0722 * srgb_to_linear(fg.b);
    int idx = (int)(y_lin * 4096.0 + 0.5);
    if (idx < 0) idx = 0;
    if (idx > 4096) idx = 4096;
    return ship_lin_to_bucket[idx];
}

/* ============================================================================
 * Pipeline Configuration Types (Full Factorial Controls + Exact Baselines)
 * ============================================================================ */

typedef enum {
    HINT_NONE = 0,
    HINT_SLIGHT = 1,
    HINT_CONTINUOUS_Y = 2
} HintMode;

typedef enum {
    GEOM_G0_IDENTITY = 0,
    GEOM_G1_SHIP_CORETEXT = 1,   /* Exact shipping Clearstem ttgload.c */
    GEOM_G2_PR13_EXACT = 2,      /* Exact PR #13 ftobjs.c */
    GEOM_G3_REF_LFS_OPT = 3,     /* Per-vertex ray-cast reference oracle */
    GEOM_G4_PGOC_FAST = 4,       /* Fast O(N) PGOC */
    GEOM_G4S_SIMPLE_1PARAM = 5   /* Simpler upstream alternative: pure hydraulic 1/(1+(w/w0)^2) + hole cap, no H/V seg scan */
} GeomMode;

typedef enum {
    COMP_C0_SRGB = 0,            /* Unmodified encoded sRGB Porter-Duff over */
    COMP_C1_LINEAR = 1,          /* Exact IEC 61966-2-1 linear-light compositing */
    COMP_C_SHIP_LUT = 2,         /* Exact shipping Cairo/GTK4 SkTMaskGamma(1.8, 0.25) 16-bucket LUT + encoded over */
    COMP_C2_FG_GAMMA = 3,        /* PGOC foreground-coupled perceptual gamma + contrast (1x cache) */
    COMP_C3_COVERAGE_ONLY = 4    /* Coverage-only hypothesis (power curve in linear light) */
} CompMode;

typedef struct {
    const char *name;
    HintMode hint;
    GeomMode geom;
    CompMode comp;
    double strength;
    double w0_override;        /* 0 -> default 1.80 */
    double dmax_override;      /* 0 -> default 0.16 */
    double c2_g_bow;           /* default 1.55 */
    double c2_g_wob;           /* default 1.10 */
    double c2_contrast;        /* default 0.20 */
    int cache_multiplier;
    int bypass_pixel_opt;      /* 1 = allow automatic pixel-grid bypass */
} PipelineConfig;

/* 15 Core Factorial + Exact Baseline Configurations */
static const PipelineConfig CONFIGS_ALL[] = {
    /* Stock & Hinting Controls (Item 3) */
    { "B1_stock_srgb",        HINT_NONE,         GEOM_G0_IDENTITY,       COMP_C0_SRGB,         1.0, 0, 0, 1.55, 1.10, 0.20, 1, 0 },
    { "B2_stock_slight_srgb", HINT_SLIGHT,       GEOM_G0_IDENTITY,       COMP_C0_SRGB,         1.0, 0, 0, 1.55, 1.10, 0.20, 1, 0 },
    { "B3_cont_y_only_srgb",  HINT_CONTINUOUS_Y, GEOM_G0_IDENTITY,       COMP_C0_SRGB,         1.0, 0, 0, 1.55, 1.10, 0.20, 1, 0 },
    { "B4_stock_linear",      HINT_NONE,         GEOM_G0_IDENTITY,       COMP_C1_LINEAR,       1.0, 0, 0, 1.55, 1.10, 0.20, 1, 0 },
    { "A3_coverage_only",     HINT_NONE,         GEOM_G0_IDENTITY,       COMP_C3_COVERAGE_ONLY,1.0, 0, 0, 1.55, 1.10, 0.20, 1, 0 },
    /* Compositor-only & Geometry-only Factorial Separation (Item 3) */
    { "B5_g0_c2_only",        HINT_NONE,         GEOM_G0_IDENTITY,       COMP_C2_FG_GAMMA,     1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    { "B6_pgoc_srgb",         HINT_NONE,         GEOM_G4_PGOC_FAST,      COMP_C0_SRGB,         1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    { "B7_pgoc_linear",       HINT_NONE,         GEOM_G4_PGOC_FAST,      COMP_C1_LINEAR,       1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    { "B8_pgoc_ship_lut",     HINT_NONE,         GEOM_G4_PGOC_FAST,      COMP_C_SHIP_LUT,      1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    /* Exact Shipping & PR #13 Baselines (Items 1 & 2) */
    { "A4_shipping_coretext", HINT_NONE,         GEOM_G1_SHIP_CORETEXT,  COMP_C_SHIP_LUT,      1.0, 0, 0, 1.55, 1.10, 0.25, 1, 0 },
    { "A5a_pr13_encoded",     HINT_NONE,         GEOM_G2_PR13_EXACT,     COMP_C0_SRGB,         1.0, 0, 0, 1.55, 1.10, 0.00, 5, 0 },
    { "A5b_pr13_linear",      HINT_NONE,         GEOM_G2_PR13_EXACT,     COMP_C1_LINEAR,       1.0, 0, 0, 1.55, 1.10, 0.00, 5, 0 },
    /* PGOC Candidates & Simpler Alternative & Oracle */
    { "A6_pgoc_c2",           HINT_NONE,         GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA,     1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    { "A7_pgoc_cont_y_c2",    HINT_CONTINUOUS_Y, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA,     1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    { "A9_simple_hyd_c2",     HINT_NONE,         GEOM_G4S_SIMPLE_1PARAM, COMP_C2_FG_GAMMA,     1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 },
    { "A8_g3_ref_opt_c2",     HINT_NONE,         GEOM_G3_REF_LFS_OPT,    COMP_C2_FG_GAMMA,     1.0, 0, 0, 1.55, 1.10, 0.20, 1, 1 }
};
static const int N_CONFIGS_ALL = (int)(sizeof(CONFIGS_ALL) / sizeof(CONFIGS_ALL[0]));

/* ============================================================================
 * Stage 3: RGB & Grayscale Compositing Operators (Exact uint8 & double paths)
 * ============================================================================ */

static inline double apply_mask_contrast(double a, double contrast) {
    if (contrast <= 0.0 || a <= 0.0 || a >= 1.0) return a;
    return clampd((a * (1.0 + contrast)) / (1.0 + contrast * a), 0.0, 1.0);
}

/* Full RGB compositing supporting foreground alpha (src_alpha in [0,1]) for Item 4 */
static RGB composite_rgb(const PipelineConfig *cfg, uint8_t cov_u8,
                         RGB fg, double src_alpha, RGB bg, int bypass_lut) {
    double alpha = ((double)cov_u8 / 255.0) * clampd(src_alpha, 0.0, 1.0);
    if (alpha <= 0.0) return bg;
    if (alpha >= 1.0) return fg;

    switch (cfg->comp) {
    case COMP_C0_SRGB:
        return (RGB){
            alpha * fg.r + (1.0 - alpha) * bg.r,
            alpha * fg.g + (1.0 - alpha) * bg.g,
            alpha * fg.b + (1.0 - alpha) * bg.b
        };

    case COMP_C1_LINEAR: {
        double r = linear_to_srgb(alpha * srgb_to_linear(fg.r) + (1.0 - alpha) * srgb_to_linear(bg.r));
        double g = linear_to_srgb(alpha * srgb_to_linear(fg.g) + (1.0 - alpha) * srgb_to_linear(bg.g));
        double b = linear_to_srgb(alpha * srgb_to_linear(fg.b) + (1.0 - alpha) * srgb_to_linear(bg.b));
        return (RGB){ r, g, b };
    }

    case COMP_C_SHIP_LUT: {
        /* Exact shipping Cairo/GTK4 path: uint8 LUT indexed by foreground linear luma bucket,
         * then encoded sRGB Porter-Duff over! */
        init_shipping_coretext_lut();
        int bkt = shipping_luma_bucket_rgb(fg);
        uint8_t lut_a = bypass_lut ? cov_u8 : ship_coretext_lut[bkt][cov_u8];
        double a = ((double)lut_a / 255.0) * clampd(src_alpha, 0.0, 1.0);
        return (RGB){
            a * fg.r + (1.0 - a) * bg.r,
            a * fg.g + (1.0 - a) * bg.g,
            a * fg.b + (1.0 - a) * bg.b
        };
    }

    case COMP_C2_FG_GAMMA: {
        if (bypass_lut) {
            return (RGB){
                alpha * fg.r + (1.0 - alpha) * bg.r,
                alpha * fg.g + (1.0 - alpha) * bg.g,
                alpha * fg.b + (1.0 - alpha) * bg.b
            };
        }
        double fg_y_lin = 0.2126 * srgb_to_linear(fg.r) + 0.7152 * srgb_to_linear(fg.g) + 0.0722 * srgb_to_linear(fg.b);
        double fg_srgb_luma = linear_to_srgb(fg_y_lin);
        double c_eff = cfg->c2_contrast * (1.0 - fg_srgb_luma);
        double a = apply_mask_contrast((double)cov_u8 / 255.0, c_eff) * clampd(src_alpha, 0.0, 1.0);
        double g_eff = cfg->c2_g_bow + (cfg->c2_g_wob - cfg->c2_g_bow) * fg_srgb_luma;
        return (RGB){
            linear_to_gamma(g_eff, a * gamma_to_linear(g_eff, fg.r) + (1.0 - a) * gamma_to_linear(g_eff, bg.r)),
            linear_to_gamma(g_eff, a * gamma_to_linear(g_eff, fg.g) + (1.0 - a) * gamma_to_linear(g_eff, bg.g)),
            linear_to_gamma(g_eff, a * gamma_to_linear(g_eff, fg.b) + (1.0 - a) * gamma_to_linear(g_eff, bg.b))
        };
    }

    case COMP_C3_COVERAGE_ONLY: {
        double fg_y_lin = 0.2126 * srgb_to_linear(fg.r) + 0.7152 * srgb_to_linear(fg.g) + 0.0722 * srgb_to_linear(fg.b);
        double fg_srgb_luma = linear_to_srgb(fg_y_lin);
        double a = (double)cov_u8 / 255.0;
        if (!bypass_lut && a > 0.0 && a < 1.0) {
            double p = 0.58 + 0.42 * fg_srgb_luma;
            a = pow(a, p);
        }
        a *= clampd(src_alpha, 0.0, 1.0);
        return (RGB){
            linear_to_srgb(a * srgb_to_linear(fg.r) + (1.0 - a) * srgb_to_linear(bg.r)),
            linear_to_srgb(a * srgb_to_linear(fg.g) + (1.0 - a) * srgb_to_linear(bg.g)),
            linear_to_srgb(a * srgb_to_linear(fg.b) + (1.0 - a) * srgb_to_linear(bg.b))
        };
    }
    }
    return bg;
}

static inline uint8_t to_u8(double x) {
    int v = (int)llround(clampd(x, 0.0, 1.0) * 255.0);
    return (uint8_t)(v < 0 ? 0 : (v > 255 ? 255 : v));
}

/* ============================================================================
 * Zero-Allocation Scratch Workspace & Real Allocation Accounting (Item 10)
 * ============================================================================ */

#define MAX_FLAT_PTS   16384
#define MAX_CONTOURS   512
#define MAX_AXIS_SEGS  64
#define MAX_OUT_PTS    8192

typedef struct { double x, y; } Vec2;

typedef struct {
    double coord, lo, hi;
    int dir, contour;
} AxisSeg;

typedef struct {
    /* Flattening / G3 workspace */
    Vec2 pts[MAX_FLAT_PTS];
    Vec2 normals[MAX_FLAT_PTS];
    double delta[MAX_FLAT_PTS];
    double delta_tmp[MAX_FLAT_PTS];
    int c_start[MAX_CONTOURS];
    int c_end[MAX_CONTOURS];
    double c_area[MAX_CONTOURS];
    double c_perim[MAX_CONTOURS];
    int n_pts, n_contours;

    AxisSeg vsegs[MAX_AXIS_SEGS];
    AxisSeg hsegs[MAX_AXIS_SEGS];
    int n_vsegs, n_hsegs;

    /* TRUE zero-allocation outline backing buffers (Stage 1, Stage 2, Raster copy) */
    FT_Vector s1_pts[MAX_OUT_PTS];
    unsigned char s1_tags[MAX_OUT_PTS];
    unsigned short s1_contours[MAX_CONTOURS];

    FT_Vector s2_pts[MAX_FLAT_PTS];
    unsigned char s2_tags[MAX_FLAT_PTS];
    unsigned short s2_contours[MAX_CONTOURS];

    FT_Vector rast_pts[MAX_FLAT_PTS];
    unsigned char rast_tags[MAX_FLAT_PTS];
    unsigned short rast_contours[MAX_CONTOURS];

    uint8_t bmp_buf[256 * 256];
    /* BFS buffers for 4-connected counter topology (zero heap alloc!) */
    uint8_t bfs_vis[258 * 258];
    uint32_t bfs_q[258 * 258];

    /* Allocation counters */
    uint64_t heap_allocs_stage2;
} GeomScratch;

static int copy_outline_into_scratch(const FT_Outline *src,
                                     FT_Vector *pts, unsigned char *tags,
                                     unsigned short *contours, int max_pts,
                                     FT_Outline *dst) {
    if (src->n_points > max_pts || src->n_contours > MAX_CONTOURS) return -1;
    memcpy(pts, src->points, (size_t)src->n_points * sizeof(FT_Vector));
    memcpy(tags, src->tags, (size_t)src->n_points * sizeof(unsigned char));
    memcpy(contours, src->contours, (size_t)src->n_contours * sizeof(unsigned short));
    dst->n_contours = src->n_contours;
    dst->n_points = src->n_points;
    dst->points = pts;
    dst->tags = tags;
    dst->contours = contours;
    dst->flags = src->flags;
    return 0;
}

static void scratch_add_pt(GeomScratch *sc, double x, double y) {
    if (sc->n_pts >= MAX_FLAT_PTS) return;
    if (sc->n_pts > 0 && sc->n_contours > 0 &&
        sc->n_pts > sc->c_start[sc->n_contours - 1]) {
        double dx = x - sc->pts[sc->n_pts - 1].x;
        double dy = y - sc->pts[sc->n_pts - 1].y;
        if (dx * dx + dy * dy < 1e-10) return;
    }
    sc->pts[sc->n_pts].x = x;
    sc->pts[sc->n_pts].y = y;
    sc->n_pts++;
}

static void flatten_quad(GeomScratch *sc, Vec2 p0, Vec2 p1, Vec2 p2, double tol, int depth) {
    double mx = 0.5 * (p0.x + p2.x), my = 0.5 * (p0.y + p2.y);
    double dx = p1.x - mx, dy = p1.y - my;
    if (depth >= 6 || (dx * dx + dy * dy) <= tol * tol) {
        scratch_add_pt(sc, p2.x, p2.y);
        return;
    }
    Vec2 q0 = { 0.5 * (p0.x + p1.x), 0.5 * (p0.y + p1.y) };
    Vec2 q1 = { 0.5 * (p1.x + p2.x), 0.5 * (p1.y + p2.y) };
    Vec2 mid = { 0.5 * (q0.x + q1.x), 0.5 * (q0.y + q1.y) };
    flatten_quad(sc, p0, q0, mid, tol, depth + 1);
    flatten_quad(sc, mid, q1, p2, tol, depth + 1);
}

static void flatten_cubic(GeomScratch *sc, Vec2 p0, Vec2 p1, Vec2 p2, Vec2 p3, double tol, int depth) {
    double ux = 3.0 * p1.x - 2.0 * p0.x - p3.x;
    double uy = 3.0 * p1.y - 2.0 * p0.y - p3.y;
    double vx = 3.0 * p2.x - 2.0 * p3.x - p0.x;
    double vy = 3.0 * p2.y - 2.0 * p3.y - p0.y;
    double d2 = fmax(ux * ux + uy * uy, vx * vx + vy * vy) / 16.0;
    if (depth >= 6 || d2 <= tol * tol) {
        scratch_add_pt(sc, p3.x, p3.y);
        return;
    }
    Vec2 a = { 0.5 * (p0.x + p1.x), 0.5 * (p0.y + p1.y) };
    Vec2 b = { 0.5 * (p1.x + p2.x), 0.5 * (p1.y + p2.y) };
    Vec2 c = { 0.5 * (p2.x + p3.x), 0.5 * (p2.y + p3.y) };
    Vec2 d = { 0.5 * (a.x + b.x), 0.5 * (a.y + b.y) };
    Vec2 e = { 0.5 * (b.x + c.x), 0.5 * (b.y + c.y) };
    Vec2 m = { 0.5 * (d.x + e.x), 0.5 * (d.y + e.y) };
    flatten_cubic(sc, p0, a, d, m, tol, depth + 1);
    flatten_cubic(sc, m, e, c, p3, tol, depth + 1);
}

typedef struct { GeomScratch *sc; Vec2 cur; double tol; } DecompCtx;

static int cb_move_to(const FT_Vector *to, void *user) {
    DecompCtx *ctx = (DecompCtx *)user;
    GeomScratch *sc = ctx->sc;
    if (sc->n_contours > 0) sc->c_end[sc->n_contours - 1] = sc->n_pts;
    if (sc->n_contours < MAX_CONTOURS) {
        sc->c_start[sc->n_contours] = sc->n_pts;
        sc->n_contours++;
    }
    ctx->cur.x = to->x / 64.0;
    ctx->cur.y = to->y / 64.0;
    scratch_add_pt(sc, ctx->cur.x, ctx->cur.y);
    return 0;
}
static int cb_line_to(const FT_Vector *to, void *user) {
    DecompCtx *ctx = (DecompCtx *)user;
    Vec2 p = { to->x / 64.0, to->y / 64.0 };
    scratch_add_pt(ctx->sc, p.x, p.y);
    ctx->cur = p;
    return 0;
}
static int cb_conic_to(const FT_Vector *ctrl, const FT_Vector *to, void *user) {
    DecompCtx *ctx = (DecompCtx *)user;
    Vec2 p1 = { ctrl->x / 64.0, ctrl->y / 64.0 }, p2 = { to->x / 64.0, to->y / 64.0 };
    flatten_quad(ctx->sc, ctx->cur, p1, p2, ctx->tol, 0);
    ctx->cur = p2;
    return 0;
}
static int cb_cubic_to(const FT_Vector *c1, const FT_Vector *c2, const FT_Vector *to, void *user) {
    DecompCtx *ctx = (DecompCtx *)user;
    Vec2 p1 = { c1->x / 64.0, c1->y / 64.0 }, p2 = { c2->x / 64.0, c2->y / 64.0 }, p3 = { to->x / 64.0, to->y / 64.0 };
    flatten_cubic(ctx->sc, ctx->cur, p1, p2, p3, ctx->tol, 0);
    ctx->cur = p3;
    return 0;
}

static void flatten_outline(const FT_Outline *outline, GeomScratch *sc, double tol_px) {
    sc->n_pts = 0;
    sc->n_contours = 0;
    DecompCtx ctx = { sc, {0, 0}, tol_px };
    FT_Outline_Funcs funcs = { cb_move_to, cb_line_to, cb_conic_to, cb_cubic_to, 0, 0 };
    FT_Outline_Decompose((FT_Outline *)outline, &funcs, &ctx);
    if (sc->n_contours > 0) sc->c_end[sc->n_contours - 1] = sc->n_pts;
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c];
        while (e - s > 2) {
            double dx = sc->pts[e - 1].x - sc->pts[s].x;
            double dy = sc->pts[e - 1].y - sc->pts[s].y;
            if (dx * dx + dy * dy < 1e-10) e--;
            else break;
        }
        sc->c_end[c] = e;
    }
}

/* ============================================================================
 * Geometry Inspection (Stroke Width, Clearance, Pixel-Grid Detector)
 * ============================================================================ */

typedef struct {
    double pixel_grid_frac;
    int hv_seg_count;
    int is_pixel_aligned;
    double total_area, total_perim;
    double w_hyd, w_x, w_y;
    double c_hole, c_fill, c_eff;
    double bbox_w, bbox_h;
    int n_holes;
} GlyphGeomMetrics;

static inline double frac_dist_to_int(double v) { return fabs(v - round(v)); }

static void analyze_outline_fast(const FT_Outline *outline, GeomScratch *sc, GlyphGeomMetrics *m) {
    memset(m, 0, sizeof(*m));
    m->c_hole = m->c_fill = m->c_eff = 1e6;
    flatten_outline(outline, sc, 0.15);
    if (sc->n_contours == 0 || sc->n_pts < 3) return;

    double gx0 = 1e9, gy0 = 1e9, gx1 = -1e9, gy1 = -1e9;
    double total_signed_area = 0.0, total_perim = 0.0;
    int hv_count = 0, hv_aligned = 0;
    sc->n_vsegs = 0;
    sc->n_hsegs = 0;

    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
        if (n < 3) { sc->c_area[c] = sc->c_perim[c] = 0.0; continue; }
        double area2 = 0.0, perim = 0.0;
        for (int i = 0; i < n; i++) {
            Vec2 a = sc->pts[s + i], b = sc->pts[s + ((i + 1) % n)];
            if (a.x < gx0) gx0 = a.x;
            if (a.x > gx1) gx1 = a.x;
            if (a.y < gy0) gy0 = a.y;
            if (a.y > gy1) gy1 = a.y;
            area2 += a.x * b.y - b.x * a.y;
            double dx = b.x - a.x, dy = b.y - a.y, len = hypot(dx, dy);
            perim += len;
            if (len >= 0.40) {
                if (fabs(dx) <= 0.04 * len && fabs(dy) >= 0.40) {
                    hv_count++;
                    if (frac_dist_to_int(0.5 * (a.x + b.x)) <= (1.0 / 32.0)) hv_aligned++;
                    if (sc->n_vsegs < MAX_AXIS_SEGS) {
                        sc->vsegs[sc->n_vsegs++] = (AxisSeg){
                            0.5 * (a.x + b.x), fmin(a.y, b.y), fmax(a.y, b.y), (dy > 0) ? 1 : -1, c
                        };
                    }
                } else if (fabs(dy) <= 0.04 * len && fabs(dx) >= 0.40) {
                    hv_count++;
                    if (frac_dist_to_int(0.5 * (a.y + b.y)) <= (1.0 / 32.0)) hv_aligned++;
                    if (sc->n_hsegs < MAX_AXIS_SEGS) {
                        sc->hsegs[sc->n_hsegs++] = (AxisSeg){
                            0.5 * (a.y + b.y), fmin(a.x, b.x), fmax(a.x, b.x), (dx > 0) ? 1 : -1, c
                        };
                    }
                }
            }
        }
        sc->c_area[c] = 0.5 * area2;
        sc->c_perim[c] = perim;
        total_signed_area += sc->c_area[c];
        total_perim += perim;
    }

    m->total_area = total_signed_area;
    m->total_perim = total_perim;
    m->bbox_w = fmax(0.0, gx1 - gx0);
    m->bbox_h = fmax(0.0, gy1 - gy0);
    m->hv_seg_count = hv_count;
    m->pixel_grid_frac = (hv_count >= 4) ? ((double)hv_aligned / (double)hv_count) : 0.0;
    m->is_pixel_aligned = (m->pixel_grid_frac >= 0.90) ? 1 : 0;

    double abs_area = fabs(total_signed_area);
    m->w_hyd = (total_perim > 1e-6) ? (2.0 * abs_area / total_perim) : 0.0;

    int main_sign = (total_signed_area >= 0.0) ? 1 : -1;
    double min_hole = 1e6;
    int n_holes = 0;
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c];
        if (e - s < 3) continue;
        int c_sign = (sc->c_area[c] >= 0.0) ? 1 : -1;
        if (c_sign != main_sign && fabs(sc->c_area[c]) > 1e-4) {
            n_holes++;
            double x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9;
            for (int i = s; i < e; i++) {
                if (sc->pts[i].x < x0) x0 = sc->pts[i].x;
                if (sc->pts[i].x > x1) x1 = sc->pts[i].x;
                if (sc->pts[i].y < y0) y0 = sc->pts[i].y;
                if (sc->pts[i].y > y1) y1 = sc->pts[i].y;
            }
            double d_hyd = (sc->c_perim[c] > 1e-6) ? (4.0 * fabs(sc->c_area[c]) / sc->c_perim[c]) : 1e6;
            double hole_clear = fmin(fmin(x1 - x0, y1 - y0), d_hyd);
            if (hole_clear < min_hole) min_hole = hole_clear;
        }
    }
    m->n_holes = n_holes;
    m->c_hole = min_hole;

    double bbox_area = m->bbox_w * m->bbox_h;
    double white_area = fmax(0.0, bbox_area - abs_area);
    if (sc->n_contours >= 3 && total_perim > 1e-6) {
        m->c_fill = (2.0 * white_area) / (total_perim - 2.0 * (m->bbox_w + m->bbox_h) + 0.5 * total_perim);
        if (m->c_fill < 0.1) m->c_fill = 0.1;
    } else {
        m->c_fill = 1e6;
    }
    m->c_eff = fmin(m->c_hole, m->c_fill);

    double vw_samples[128];
    int n_vw = 0;
    for (int i = 0; i < sc->n_vsegs && n_vw < 128; i++) {
        double best_d = 1e9;
        double in_dir = (double)(-main_sign * sc->vsegs[i].dir);
        for (int j = 0; j < sc->n_vsegs; j++) {
            if (i == j || sc->vsegs[i].dir == sc->vsegs[j].dir) continue;
            double ov = fmin(sc->vsegs[i].hi, sc->vsegs[j].hi) - fmax(sc->vsegs[i].lo, sc->vsegs[j].lo);
            if (ov <= 0.25) continue;
            double diff = sc->vsegs[j].coord - sc->vsegs[i].coord;
            if (diff * in_dir > 0.15 && fabs(diff) < best_d) best_d = fabs(diff);
        }
        if (best_d < 1e8 && best_d < 0.65 * fmax(m->bbox_w, 1.0)) vw_samples[n_vw++] = best_d;
    }

    double hw_samples[128];
    int n_hw = 0;
    for (int i = 0; i < sc->n_hsegs && n_hw < 128; i++) {
        double best_d = 1e9;
        double in_dir = (double)(main_sign * sc->hsegs[i].dir);
        for (int j = 0; j < sc->n_hsegs; j++) {
            if (i == j || sc->hsegs[i].dir == sc->hsegs[j].dir) continue;
            double ov = fmin(sc->hsegs[i].hi, sc->hsegs[j].hi) - fmax(sc->hsegs[i].lo, sc->hsegs[j].lo);
            if (ov <= 0.25) continue;
            double diff = sc->hsegs[j].coord - sc->hsegs[i].coord;
            if (diff * in_dir > 0.15 && fabs(diff) < best_d) best_d = fabs(diff);
        }
        if (best_d < 1e8 && best_d < 0.65 * fmax(m->bbox_h, 1.0)) hw_samples[n_hw++] = best_d;
    }

    if (n_vw >= 2) { qsort(vw_samples, (size_t)n_vw, sizeof(double), cmp_double); m->w_x = vw_samples[n_vw / 2]; }
    else m->w_x = m->w_hyd;
    if (n_hw >= 2) { qsort(hw_samples, (size_t)n_hw, sizeof(double), cmp_double); m->w_y = hw_samples[n_hw / 2]; }
    else m->w_y = m->w_hyd;
}

/* ============================================================================
 * Stage 2 Geometry Compensation Operators (Exact Baselines + PGOC + Simple + G3)
 * ============================================================================ */

static void embolden_centered_26_6(FT_Outline *outline, FT_Pos xstr, FT_Pos ystr) {
    if (xstr <= 0 && ystr <= 0) return;
    FT_Outline_EmboldenXY(outline, xstr, ystr);
    FT_Outline_Translate(outline, -xstr / 2, -ystr / 2);
}

/* Exact shipping Clearstem ttgload.c: tt_estimate_stem_width_per_1000 + tt_compute_darkening_26_6 */
static void compute_g1_shipping_coretext(FT_Face face, int wght_override, double ppem,
                                         int n_contours, FT_Pos *out_sx, FT_Pos *out_sy) {
    *out_sx = 0; *out_sy = 0;
    int ppem_i = (int)llround(ppem);
    if (ppem_i < 4) return;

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
    if (n_contours > 6) y_mpx = (y_mpx * 6) / n_contours;

    /* Exact shipping Clearstem formula: y_mpx is in 1/1000 px! (NOT multiplied by scaled_stem_px!) */
    FT_Pos sx = (FT_Pos)((y_mpx * 64 + 500) / 1000);
    if (sx > 64) sx = 64;
    FT_Pos sy = (sx * 2 + 1) / 3;
    *out_sx = sx;
    *out_sy = sy;
}

/* Exact PR #13 ftobjs.c: clearstem_macos_outline (5 linear-luma buckets, span/160 guard) */
static void compute_g2_pr13_exact(const FT_Outline *o, double ppem, RGB fg, double strength,
                                  FT_Pos *out_2dx, FT_Pos *out_2dy) {
    *out_2dx = 0; *out_2dy = 0;
    /* PR #13 computes bucket from linear Rec.709 luminance: (int)(4 * y_lin + 0.5) */
    double y_lin = 0.2126 * srgb_to_linear(fg.r)
                 + 0.7152 * srgb_to_linear(fg.g)
                 + 0.0722 * srgb_to_linear(fg.b);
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
            double span = fmin((double)(xmax - xmin), (double)(ymax - ymin)); /* in 26.6 units */
            if (span > 0.0) {
                double r = span / 160.0; /* 160 = 2.5 * 64 */
                if (r < limit) limit = r;
            }
            first = end + 1;
        }
        x *= limit;
        y *= limit;
    }

    FT_Pos dx = (FT_Pos)(x * 32.0 + 0.5);
    FT_Pos dy = (FT_Pos)(y * 32.0 + 0.5);
    *out_2dx = 2 * dx;
    *out_2dy = 2 * dy;
}

static inline double optical_comp_curve(double w_px, double strength, double w0_in, double dmax_in) {
    if (w_px <= 1e-4 || strength <= 0.0) return 0.0;
    const double delta_max = (dmax_in > 0.0) ? dmax_in : 0.16;
    const double w0 = (w0_in > 0.0) ? w0_in : 1.80;
    const double w_min = 0.55;
    double r = w_px / w0;
    double thin_guard = 1.0 - exp(-(w_px / w_min) * (w_px / w_min));
    double raw = strength * (delta_max / (1.0 + r * r)) * thin_guard;
    double rel_cap = strength * 0.14 * w_px;
    return (rel_cap > 1e-5) ? (rel_cap * tanh(raw / rel_cap)) : 0.0;
}

static void compute_g4_pgoc(const GlyphGeomMetrics *m, const PipelineConfig *cfg,
                            double *out_dx, double *out_dy) {
    *out_dx = 0.0; *out_dy = 0.0;
    if (cfg->strength <= 0.0 || m->total_perim < 1e-4) return;
    double g_pixel = cfg->bypass_pixel_opt ? (1.0 - smoothstep(0.82, 0.94, m->pixel_grid_frac)) : 1.0;
    if (g_pixel <= 1e-6) return;

    double w_x = (m->w_x > 0.1) ? m->w_x : m->w_hyd;
    double w_y = (m->w_y > 0.1) ? m->w_y : m->w_hyd;
    double w_dom = fmax(w_x, fmax(w_y, m->w_hyd));

    double dx_raw = optical_comp_curve(w_x, cfg->strength, cfg->w0_override, cfg->dmax_override);
    double dy_raw = optical_comp_curve(w_y, cfg->strength, cfg->w0_override, cfg->dmax_override);
    double dy_cap = fmax(dx_raw, optical_comp_curve(w_dom, cfg->strength, cfg->w0_override, cfg->dmax_override)) *
                    clampd(w_y / fmax(w_x, 0.25), 0.35, 1.15);
    if (dy_raw > dy_cap) dy_raw = dy_cap;

    const double beta = 0.16;
    double max_edge = beta * m->c_eff;
    double dx_edge = (max_edge > 1e-5) ? (max_edge * tanh(dx_raw / max_edge)) : 0.0;
    double dy_edge = (max_edge > 1e-5) ? (max_edge * tanh(dy_raw / max_edge)) : 0.0;

    *out_dx = 2.0 * g_pixel * dx_edge;
    *out_dy = 2.0 * g_pixel * dy_edge;
}

/* Simpler upstream alternative G4S: isotropic hydraulic width w_hyd + hole clearance, zero H/V seg pairing */
static void compute_g4s_simple(const GlyphGeomMetrics *m, const PipelineConfig *cfg,
                               double *out_dx, double *out_dy) {
    *out_dx = 0.0; *out_dy = 0.0;
    if (cfg->strength <= 0.0 || m->total_perim < 1e-4) return;
    double g_pixel = cfg->bypass_pixel_opt ? (1.0 - smoothstep(0.82, 0.94, m->pixel_grid_frac)) : 1.0;
    if (g_pixel <= 1e-6) return;
    double d_raw = optical_comp_curve(m->w_hyd, cfg->strength, cfg->w0_override, cfg->dmax_override);
    const double beta = 0.16;
    double max_edge = beta * m->c_eff;
    double d_edge = (max_edge > 1e-5) ? (max_edge * tanh(d_raw / max_edge)) : 0.0;
    *out_dx = 2.0 * g_pixel * d_edge;
    *out_dy = *out_dx * (2.0 / 3.0); /* modest vertical factor like FreeType/DirectWrite */
}

static double ray_seg_hit(Vec2 o, Vec2 dir, Vec2 a, Vec2 b) {
    double sx = b.x - a.x, sy = b.y - a.y;
    double denom = dir.x * sy - dir.y * sx;
    if (fabs(denom) < 1e-10) return 1e9;
    double qx = a.x - o.x, qy = a.y - o.y;
    double t = (qx * sy - qy * sx) / denom;
    if (t <= 1e-4) return 1e9;
    double u = (qx * dir.y - qy * dir.x) / denom;
    if (u < -1e-4 || u > 1.0 + 1e-4) return 1e9;
    return t;
}

static void apply_g3_ref_opt(const FT_Outline *src, GeomScratch *sc,
                             const GlyphGeomMetrics *m, const PipelineConfig *cfg,
                             FT_Outline *dst_out) {
    flatten_outline(src, sc, 0.04);
    double g_pixel = cfg->bypass_pixel_opt ? (1.0 - smoothstep(0.82, 0.94, m->pixel_grid_frac)) : 1.0;
    int main_sign = (m->total_area >= 0.0) ? 1 : -1;

    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
        if (n < 3) continue;
        for (int i = 0; i < n; i++) {
            Vec2 prev = sc->pts[s + ((i + n - 1) % n)], cur = sc->pts[s + i], next = sc->pts[s + ((i + 1) % n)];
            double e1x = cur.x - prev.x, e1y = cur.y - prev.y, l1 = hypot(e1x, e1y);
            if (l1 > 1e-8) { e1x /= l1; e1y /= l1; }
            double e2x = next.x - cur.x, e2y = next.y - cur.y, l2 = hypot(e2x, e2y);
            if (l2 > 1e-8) { e2x /= l2; e2y /= l2; }
            double n1x = main_sign * e1y, n1y = -main_sign * e1x;
            double n2x = main_sign * e2y, n2y = -main_sign * e2x;
            double nx = n1x + n2x, ny = n1y + n2y, nl = hypot(nx, ny);
            sc->normals[s + i] = (nl > 1e-8) ? (Vec2){ nx / nl, ny / nl } : (Vec2){ n1x, n1y };
            sc->delta[s + i] = 0.0;
        }
    }

    if (cfg->strength > 0.0 && g_pixel > 1e-6) {
        const double beta = 0.16;
        for (int c = 0; c < sc->n_contours; c++) {
            int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
            if (n < 3) continue;
            for (int i = 0; i < n; i++) {
                Vec2 p = sc->pts[s + i], n_out = sc->normals[s + i], n_in = { -n_out.x, -n_out.y };
                double w_local = 1e9, c_local = 1e9;
                for (int oc = 0; oc < sc->n_contours; oc++) {
                    int os = sc->c_start[oc], oe = sc->c_end[oc], on = oe - os;
                    if (on < 3) continue;
                    for (int j = 0; j < on; j++) {
                        int j2 = (j + 1) % on;
                        if (oc == c && (j == i || j2 == i)) continue;
                        Vec2 a = sc->pts[os + j], b = sc->pts[os + j2];
                        double ex = b.x - a.x, ey = b.y - a.y, el = hypot(ex, ey);
                        if (el < 1e-8) continue;
                        Vec2 sn = { main_sign * ey / el, -main_sign * ex / el };
                        if (sn.x * n_out.x + sn.y * n_out.y > -0.35) continue;
                        double t_in = ray_seg_hit(p, n_in, a, b);
                        if (t_in < w_local) w_local = t_in;
                        double t_out = ray_seg_hit(p, n_out, a, b);
                        if (t_out < c_local) c_local = t_out;
                    }
                }
                if (w_local > 1e8) w_local = fmax(m->w_hyd, 0.5);
                double d_raw = optical_comp_curve(w_local, cfg->strength, cfg->w0_override, cfg->dmax_override);
                if (w_local < 0.75 * m->w_x && d_raw > 0.14 * w_local) d_raw = 0.14 * w_local;
                double max_edge = beta * c_local;
                double d_eff = (c_local < 1e8 && max_edge > 1e-5) ? (max_edge * tanh(d_raw / max_edge)) : d_raw;
                sc->delta[s + i] = g_pixel * d_eff;
            }
        }
        for (int pass = 0; pass < 3; pass++) {
            for (int c = 0; c < sc->n_contours; c++) {
                int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
                if (n < 3) continue;
                for (int i = 0; i < n; i++) {
                    sc->delta_tmp[s + i] = 0.25 * sc->delta[s + ((i + n - 1) % n)]
                                         + 0.50 * sc->delta[s + i]
                                         + 0.25 * sc->delta[s + ((i + 1) % n)];
                }
                for (int i = 0; i < n; i++) sc->delta[s + i] = sc->delta_tmp[s + i];
            }
        }
    }

    int out_pts = 0, out_contours = 0;
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
        if (n < 3) continue;
        for (int i = 0; i < n; i++) {
            sc->s2_pts[out_pts].x = (FT_Pos)llround((sc->pts[s + i].x + sc->delta[s + i] * sc->normals[s + i].x) * 64.0);
            sc->s2_pts[out_pts].y = (FT_Pos)llround((sc->pts[s + i].y + sc->delta[s + i] * sc->normals[s + i].y) * 64.0);
            sc->s2_tags[out_pts] = FT_CURVE_TAG_ON;
            out_pts++;
        }
        sc->s2_contours[out_contours++] = (unsigned short)(out_pts - 1);
    }
    dst_out->n_contours = (unsigned short)out_contours;
    dst_out->n_points = (unsigned short)out_pts;
    dst_out->points = sc->s2_pts;
    dst_out->tags = sc->s2_tags;
    dst_out->contours = sc->s2_contours;
    dst_out->flags = src->flags & FT_OUTLINE_EVEN_ODD_FILL;
}

/* True zero-allocation Stage 2 transform (Item 10: copies into sc->s2_* scratch, 0 heap allocs!) */
static int apply_stage2_geometry(FT_Face face_opt, int wght_override, double ppem,
                                 const FT_Outline *in_outline, const PipelineConfig *cfg,
                                 RGB fg, GeomScratch *sc,
                                 FT_Outline *out_outline, int *out_bypass_lut,
                                 double *out_delta_x, double *out_delta_y) {
    *out_bypass_lut = 0;
    *out_delta_x = 0.0;
    *out_delta_y = 0.0;

    if (cfg->geom == GEOM_G0_IDENTITY) {
        if (cfg->bypass_pixel_opt) {
            GlyphGeomMetrics gm;
            analyze_outline_fast(in_outline, sc, &gm);
            *out_bypass_lut = gm.is_pixel_aligned;
        }
        *out_outline = *in_outline;
        return 0;
    }

    if (cfg->geom == GEOM_G3_REF_LFS_OPT) {
        GlyphGeomMetrics gm;
        analyze_outline_fast(in_outline, sc, &gm);
        *out_bypass_lut = cfg->bypass_pixel_opt ? gm.is_pixel_aligned : 0;
        apply_g3_ref_opt(in_outline, sc, &gm, cfg, out_outline);
        double sd = 0.0;
        for (int i = 0; i < sc->n_pts; i++) sd += sc->delta[i];
        double me = (sc->n_pts > 0) ? (sd / sc->n_pts) : 0.0;
        *out_delta_x = 2.0 * me; *out_delta_y = 2.0 * me;
        return 0;
    }

    /* Zero-alloc copy into sc->s2_* scratch */
    if (copy_outline_into_scratch(in_outline, sc->s2_pts, sc->s2_tags, sc->s2_contours,
                                  MAX_FLAT_PTS, out_outline) != 0)
        return -1;

    if (cfg->geom == GEOM_G1_SHIP_CORETEXT) {
        FT_Pos sx = 0, sy = 0;
        compute_g1_shipping_coretext(face_opt, wght_override, ppem, in_outline->n_contours, &sx, &sy);
        if (sx > 0 || sy > 0) {
            /* Exact shipping Clearstem: FT_Outline_EmboldenXY without re-centering */
            FT_Outline_EmboldenXY(out_outline, sx, sy);
        }
        *out_delta_x = sx / 64.0;
        *out_delta_y = sy / 64.0;
        return 0;
    }

    if (cfg->geom == GEOM_G2_PR13_EXACT) {
        FT_Pos x2 = 0, y2 = 0;
        compute_g2_pr13_exact(in_outline, ppem, fg, cfg->strength, &x2, &y2);
        embolden_centered_26_6(out_outline, x2, y2);
        *out_delta_x = x2 / 64.0;
        *out_delta_y = y2 / 64.0;
        return 0;
    }

    GlyphGeomMetrics gm;
    analyze_outline_fast(in_outline, sc, &gm);
    *out_bypass_lut = cfg->bypass_pixel_opt ? gm.is_pixel_aligned : 0;
    double dx = 0.0, dy = 0.0;
    if (cfg->geom == GEOM_G4_PGOC_FAST) compute_g4_pgoc(&gm, cfg, &dx, &dy);
    else if (cfg->geom == GEOM_G4S_SIMPLE_1PARAM) compute_g4s_simple(&gm, cfg, &dx, &dy);

    embolden_centered_26_6(out_outline, (FT_Pos)llround(dx * 64.0), (FT_Pos)llround(dy * 64.0));
    *out_delta_x = dx;
    *out_delta_y = dy;
    return 0;
}

/* ============================================================================
 * Rasterization, Exact CBox Check & 4-Connected Counter Topology (Items 6 & 10)
 * ============================================================================ */

typedef struct {
    int width, height;
    int left, top;          /* pixel coordinates of bitmap[0,0]: x = left + c, y = top - 1 - r */
    uint8_t cov[256 * 256]; /* exact uint8 analytic coverage [0..255] */
    int clipped;
} RasterBuf;

static int rasterize_outline(FT_Library lib, const FT_Outline *outline,
                             double subpx_x, double subpx_y,
                             GeomScratch *sc, RasterBuf *rb) {
    memset(rb, 0, sizeof(*rb));
    if (outline->n_contours == 0 || outline->n_points == 0) return 0;

    FT_Outline copy;
    if (copy_outline_into_scratch(outline, sc->rast_pts, sc->rast_tags, sc->rast_contours,
                                  MAX_FLAT_PTS, &copy) != 0)
        return -1;

    FT_Outline_Translate(&copy, (FT_Pos)llround(subpx_x * 64.0), (FT_Pos)llround(subpx_y * 64.0));

    FT_BBox cbox;
    FT_Outline_Get_CBox(&copy, &cbox);
    int tight_x0 = (int)floor(cbox.xMin / 64.0);
    int tight_y0 = (int)floor(cbox.yMin / 64.0);
    int tight_x1 = (int)ceil(cbox.xMax / 64.0);
    int tight_y1 = (int)ceil(cbox.yMax / 64.0);

    int x0 = tight_x0 - 2, y0 = tight_y0 - 2;
    int x1 = tight_x1 + 2, y1 = tight_y1 + 2;
    int w = x1 - x0, h = y1 - y0;
    if (w <= 0 || h <= 0 || w > 240 || h > 240) return -1;

    FT_Outline_Translate(&copy, -(FT_Pos)x0 * 64, -(FT_Pos)y0 * 64);

    memset(sc->bmp_buf, 0, (size_t)(w * h));
    FT_Bitmap bmp = {0};
    bmp.rows = (unsigned int)h;
    bmp.width = (unsigned int)w;
    bmp.pitch = w;
    bmp.buffer = sc->bmp_buf;
    bmp.num_grays = 256;
    bmp.pixel_mode = FT_PIXEL_MODE_GRAY;

    FT_Raster_Params params = {0};
    params.target = &bmp;
    params.flags = FT_RASTER_FLAG_AA;

    if (FT_Outline_Render(lib, &copy, &params) != 0) return -1;

    rb->width = w;
    rb->height = h;
    rb->left = x0;
    rb->top = y1;
    memcpy(rb->cov, sc->bmp_buf, (size_t)(w * h));

    /* Exact bearing + CBox clip check matching corpus_bench.c / metrics.rs */
    rb->clipped = 0;
    for (int r = 0; r < h; r++) {
        int py = y1 - 1 - r;
        for (int c = 0; c < w; c++) {
            if (rb->cov[r * w + c] > 0) {
                int px = x0 + c;
                if (px < tight_x0 || px >= tight_x1 || py < tight_y0 || py >= tight_y1) {
                    rb->clipped = 1;
                }
            }
        }
    }
    return 0;
}

/* Exact 1:1 port of hardened count_open_counters() from corpus_bench.c / metrics.rs (Item 6)
 * Evaluates on COMPOSITED dark-ink buffer (ink_u8 = round((1 - Y_srgb)*255) for BoW)
 * so BOTH geometry dilation AND compositor gamma/LUT counter closure are measured! */
static void count_open_counters_composited(const RasterBuf *rb, const PipelineConfig *cfg,
                                           int bypass_lut, GeomScratch *sc,
                                           int *out_holes, int *out_area_px,
                                           int *out_aperture_px) {
    *out_holes = 0;
    *out_area_px = 0;
    *out_aperture_px = 0;
    int w = rb->width, h = rb->height;
    if (w <= 2 || h <= 2) return;

    static uint8_t ink[256 * 256];
    int b_min_x = w, b_max_x = -1, b_min_y = h, b_max_y = -1;
    for (int r = 0; r < h; r++) {
        for (int c = 0; c < w; c++) {
            RGB y = composite_rgb(cfg, rb->cov[r * w + c], (RGB){0,0,0}, 1.0, (RGB){1,1,1}, bypass_lut);
            uint8_t iv = to_u8(1.0 - y.r);
            ink[r * w + c] = iv;
            if (iv >= 128) {
                if (c < b_min_x) b_min_x = c;
                if (c > b_max_x) b_max_x = c;
                if (r < b_min_y) b_min_y = r;
                if (r > b_max_y) b_max_y = r;
            }
        }
    }

    int pw = w + 2, ph = h + 2;
    memset(sc->bfs_vis, 0, (size_t)(pw * ph));
    const int dx4[4] = { 1, -1, 0, 0 }, dy4[4] = { 0, 0, 1, -1 };

    /* Pass 1: 4-connected exterior flood fill from padded border (open = ink < 128) */
    int qh = 0, qt = 0;
    sc->bfs_vis[0] = 1;
    sc->bfs_q[qt++] = 0;
    while (qh < qt) {
        uint32_t cur = sc->bfs_q[qh++];
        int x = (int)(cur % (uint32_t)pw), y = (int)(cur / (uint32_t)pw);
        for (int d = 0; d < 4; d++) {
            int nx = x + dx4[d], ny = y + dy4[d];
            if (nx < 0 || ny < 0 || nx >= pw || ny >= ph) continue;
            int idx = ny * pw + nx;
            if (sc->bfs_vis[idx]) continue;
            uint8_t iv = (nx >= 1 && nx <= w && ny >= 1 && ny <= h) ? ink[(ny - 1) * w + (nx - 1)] : 0;
            if (iv < 128) {
                sc->bfs_vis[idx] = 1;
                sc->bfs_q[qt++] = (uint32_t)idx;
            }
        }
    }

    /* Pass 2: count distinct 4-connected interior counter holes & exact open pixel area */
    int holes = 0, area = 0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int pidx = (y + 1) * pw + (x + 1);
            if (ink[y * w + x] < 128 && sc->bfs_vis[pidx] == 0) {
                holes++;
                sc->bfs_vis[pidx] = 2;
                qh = 0; qt = 0;
                sc->bfs_q[qt++] = (uint32_t)(y * w + x);
                while (qh < qt) {
                    uint32_t cur = sc->bfs_q[qh++];
                    int cx = (int)(cur % (uint32_t)w), cy = (int)(cur / (uint32_t)w);
                    area++;
                    for (int d = 0; d < 4; d++) {
                        int nx = cx + dx4[d], ny = cy + dy4[d];
                        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                        int npidx = (ny + 1) * pw + (nx + 1);
                        if (sc->bfs_vis[npidx]) continue;
                        if (ink[ny * w + nx] < 128) {
                            sc->bfs_vis[npidx] = 2;
                            sc->bfs_q[qt++] = (uint32_t)(ny * w + nx);
                        }
                    }
                }
            }
        }
    }

    /* Pass 3: Semi-open aperture preservation (exterior open pixels strictly inside solid ink bbox) */
    int aperture = 0;
    if (b_max_x > b_min_x && b_max_y > b_min_y) {
        for (int y = b_min_y; y <= b_max_y; y++) {
            for (int x = b_min_x; x <= b_max_x; x++) {
                if (ink[y * w + x] < 128 && sc->bfs_vis[(y + 1) * pw + (x + 1)] == 1) {
                    aperture++;
                }
            }
        }
    }

    *out_holes = holes;
    *out_area_px = area;
    *out_aperture_px = aperture;
}

typedef struct {
    double ink_Lstar, peak_contrast, edge_sharp_h, edge_sharp_v;
} ImageMetrics;

static void measure_composited_gray(const RasterBuf *rb, const PipelineConfig *cfg,
                                    RGB fg, RGB bg, int bypass_lut, ImageMetrics *im) {
    memset(im, 0, sizeof(*im));
    int w = rb->width, h = rb->height;
    if (w <= 0 || h <= 0) return;

    double bg_L = linear_to_Lstar01(srgb_to_linear(bg.r));
    double fg_L = linear_to_Lstar01(srgb_to_linear(fg.r));
    double span = fabs(bg_L - fg_L);
    if (span < 1e-6) span = 1.0;

    static double Lbuf[256 * 256];
    double sum_L = 0.0, peak = 0.0;
    for (int i = 0; i < w * h; i++) {
        RGB y = composite_rgb(cfg, rb->cov[i], fg, 1.0, bg, bypass_lut);
        double L = linear_to_Lstar01(srgb_to_linear(y.r));
        Lbuf[i] = L;
        double d = fabs(bg_L - L) / span;
        sum_L += d;
        if (d > peak) peak = d;
    }

    double gxn = 0, gxd = 0, gyn = 0, gyd = 0;
    for (int r = 0; r < h; r++) {
        for (int c = 0; c < w; c++) {
            double v = Lbuf[r * w + c];
            if (c + 1 < w) { double g = fabs(Lbuf[r * w + c + 1] - v) / span; if (g > 0.02) { gxn += g * g; gxd += g; } }
            if (r + 1 < h) { double g = fabs(Lbuf[(r + 1) * w + c] - v) / span; if (g > 0.02) { gyn += g * g; gyd += g; } }
        }
    }
    im->ink_Lstar = sum_L;
    im->peak_contrast = peak;
    im->edge_sharp_v = (gxd > 1e-6) ? (gxn / gxd) : 0.0;
    im->edge_sharp_h = (gyd > 1e-6) ? (gyn / gyd) : 0.0;
}

/* ============================================================================
 * Stage 1 Outline Loading + Real Independent Advance & H2 Audit (Items 5 & 9)
 * ============================================================================ */

typedef struct {
    double design_adv_px;        /* Pure unhinted linear design advance */
    double ft_linear_adv_px;     /* FreeType FT_LOAD_TARGET_LIGHT linearHoriAdvance */
    double ft_hinted_adv_px;     /* FreeType FT_LOAD_TARGET_LIGHT rounded horiAdvance */
    int h2_correspondence_ok;    /* 1 if n_points, n_contours, contours[], and tags[] all match! */
    int h2_fallback_triggered;
} Stage1Audit;

static int load_stage1_outline(FT_Face face, FT_UInt gid, double ppem,
                               HintMode hint, int bypass_pixel_opt,
                               GeomScratch *sc, FT_Outline *out, Stage1Audit *audit) {
    memset(audit, 0, sizeof(*audit));
    audit->h2_correspondence_ok = 1;

    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) != 0)
        return -1;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE || face->glyph->outline.n_contours == 0)
        return -1;

    double upem = (face->units_per_EM > 0) ? (double)face->units_per_EM : 1000.0;
    double scale64 = (ppem * 64.0) / upem;
    audit->design_adv_px = ((double)face->glyph->metrics.horiAdvance / upem) * ppem;
    audit->ft_linear_adv_px = audit->design_adv_px;
    audit->ft_hinted_adv_px = audit->design_adv_px;

    if (copy_outline_into_scratch(&face->glyph->outline, sc->s1_pts, sc->s1_tags, sc->s1_contours,
                                  MAX_OUT_PTS, out) != 0)
        return -1;
    for (int i = 0; i < out->n_points; i++) {
        out->points[i].x = (FT_Pos)llround((double)out->points[i].x * scale64);
        out->points[i].y = (FT_Pos)llround((double)out->points[i].y * scale64);
    }

    if (hint == HINT_NONE) return 0;

    double lam_y = (hint == HINT_SLIGHT) ? 1.0 : smoothstep(22.0, 13.0, ppem);
    if (lam_y <= 1e-4) return 0;

    if (bypass_pixel_opt) {
        GlyphGeomMetrics gm;
        analyze_outline_fast(out, sc, &gm);
        if (gm.is_pixel_aligned) return 0;
    }

    FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT) != 0 ||
        face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) {
        audit->h2_correspondence_ok = 0;
        audit->h2_fallback_triggered = 1;
        return 0;
    }

    /* Independently record FreeType's actual linearHoriAdvance and rounded horiAdvance! */
    audit->ft_linear_adv_px = (double)face->glyph->linearHoriAdvance / 65536.0;
    audit->ft_hinted_adv_px = (double)face->glyph->metrics.horiAdvance / 64.0;

    /* Rigorous correspondence audit (Item 9): n_points, n_contours, contours[], AND curve tags[]! */
    const FT_Outline *ho = &face->glyph->outline;
    int ok = (ho->n_points == out->n_points && ho->n_contours == out->n_contours);
    if (ok) {
        for (int c = 0; c < out->n_contours; c++) {
            if (ho->contours[c] != out->contours[c]) { ok = 0; break; }
        }
    }
    if (ok) {
        for (int i = 0; i < out->n_points; i++) {
            if ((ho->tags[i] & 3) != (out->tags[i] & 3)) { ok = 0; break; }
        }
    }
    audit->h2_correspondence_ok = ok;
    if (!ok) {
        audit->h2_fallback_triggered = 1;
        return 0; /* safe fallback to unhinted outline */
    }

    for (int i = 0; i < out->n_points; i++) {
        double y0 = (double)out->points[i].y;
        double y1 = (double)ho->points[i].y;
        out->points[i].y = (FT_Pos)llround((1.0 - lam_y) * y0 + lam_y * y1);
    }
    return 0;
}

static double measure_gt_area_unit(FT_Face face, FT_UInt gid, GeomScratch *sc) {
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) != 0)
        return 0.0;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return 0.0;
    double upem = (face->units_per_EM > 0) ? (double)face->units_per_EM : 1000.0;
    GlyphGeomMetrics gm;
    analyze_outline_fast(&face->glyph->outline, sc, &gm);
    double s = 64.0 / upem;
    return fabs(gm.total_area) * s * s;
}

/* ============================================================================
 * Manifest Loader & Sample Texts
 * ============================================================================ */

typedef struct {
    char id[128], path[512], category[64], script[64], label[256];
    int face_index, wght_override;
} ManifestFace;

static int load_manifest(const char *tsv_path, ManifestFace *faces, int max_faces) {
    FILE *fp = fopen(tsv_path, "r");
    if (!fp) { perror(tsv_path); return 0; }
    char line[2048];
    int n = 0;
    if (!fgets(line, sizeof(line), fp)) { fclose(fp); return 0; }
    while (fgets(line, sizeof(line), fp) && n < max_faces) {
        size_t len = strlen(line);
        while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r')) line[--len] = '\0';
        if (len == 0) continue;
        char *cols[9] = {0}; int c = 0; char *p = line; cols[c++] = p;
        while (*p && c < 9) { if (*p == '\t') { *p = '\0'; cols[c++] = p + 1; } p++; }
        if (c < 7) continue;
        snprintf(faces[n].id, sizeof(faces[n].id), "%s", cols[0]);
        snprintf(faces[n].path, sizeof(faces[n].path), "%s", cols[1]);
        faces[n].face_index = atoi(cols[2]);
        faces[n].wght_override = atoi(cols[3]);
        snprintf(faces[n].category, sizeof(faces[n].category), "%s", cols[4]);
        snprintf(faces[n].script, sizeof(faces[n].script), "%s", cols[5]);
        snprintf(faces[n].label, sizeof(faces[n].label), "%s", cols[6]);
        n++;
    }
    fclose(fp);
    return n;
}

static const char *sample_text_for_script(const char *script) {
    if (strcmp(script, "cyrillic") == 0)   return "Привет мир, ёж и щёт";
    if (strcmp(script, "greek") == 0)      return "Καλημέρα κόσμε, αβγδεθ";
    if (strcmp(script, "arabic") == 0)     return "مرحبا بالعالم همزة عين";
    if (strcmp(script, "hebrew") == 0)     return "שלום עולם אבגדהוזחט";
    if (strcmp(script, "devanagari") == 0) return "नमस्ते दुनिया कमल क्षत्र";
    if (strcmp(script, "bengali") == 0)    return "নমস্কার বিশ্ব কলম";
    if (strcmp(script, "gujarati") == 0)   return "નમસ્તે દુનિયા કમળ";
    if (strcmp(script, "tamil") == 0)      return "வணக்கம் உலகம் தமிழ்";
    if (strcmp(script, "thai") == 0)       return "สวัสดีชาวโลก ภาษาไทย";
    if (strcmp(script, "armenian") == 0)   return "Բարև աշխարհ հայերեն";
    if (strcmp(script, "georgian") == 0)   return "გამარჯობა მსოფლიო";
    if (strcmp(script, "cjk") == 0)        return "日本語漢字鬱龍愛電書体";
    /* Include accented Latin diacritics (Item 12) + tight counters e a o 8 g */
    return "Hamburgefonstiv eao8g äéñč";
}

static void apply_var_wght(FT_Face face, int wght_override) {
    if (wght_override <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed coords[16];
    FT_UInt n = mm->num_axis < 16 ? mm->num_axis : 16;
    for (FT_UInt i = 0; i < n; i++) {
        coords[i] = mm->axis[i].def;
        if (mm->axis[i].tag == FT_MAKE_TAG('w', 'g', 'h', 't')) {
            FT_Fixed w = (FT_Fixed)wght_override << 16;
            if (w < mm->axis[i].minimum) w = mm->axis[i].minimum;
            if (w > mm->axis[i].maximum) w = mm->axis[i].maximum;
            coords[i] = w;
        }
    }
    FT_Set_Var_Design_Coordinates(face, n, coords);
    FT_Done_MM_Var(face->glyph->library, mm);
}

/* ============================================================================
 * AUDIT 4: Controlled RGB Foreground/Background, Transparency & Layered Compositing
 * Quantifies exact chromatic & luminance error vs ground-truth linear-light physics!
 * ============================================================================ */

static void run_chromatic_compositing_audit(const char *out_csv) {
    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }
    fprintf(fp, "scenario,comp_mode,mean_deltaE_vs_linear,max_deltaE_vs_linear,"
                "mid_alpha_lum_err_pct,layered_2pass_deltaE\n");

    typedef struct { const char *name; RGB fg; double fg_a; RGB bg; } ColorCase;
    const ColorCase cases[] = {
        { "BoW_achromatic",     {0.00, 0.00, 0.00}, 1.0, {1.00, 1.00, 1.00} },
        { "WoB_achromatic",     {1.00, 1.00, 1.00}, 1.0, {0.00, 0.00, 0.00} },
        { "Red_on_Green_fringe",{1.00, 0.00, 0.00}, 1.0, {0.00, 0.80, 0.00} },
        { "Cyan_on_Red_fringe", {0.00, 0.90, 0.95}, 1.0, {0.85, 0.05, 0.10} },
        { "Blue_on_White_UI",   {0.00, 0.48, 1.00}, 1.0, {1.00, 1.00, 1.00} },
        { "Amber_on_Dark_UI",   {1.00, 0.72, 0.15}, 1.0, {0.10, 0.11, 0.13} },
        { "SemiTransp_50pct_BoW",{0.00, 0.00, 0.00}, 0.5, {0.95, 0.95, 0.95} },
        { "SemiTransp_50pct_RGB",{0.90, 0.10, 0.30}, 0.5, {0.10, 0.55, 0.85} }
    };

    const PipelineConfig comps[] = {
        CONFIGS_ALL[0],  /* C0_SRGB */
        CONFIGS_ALL[3],  /* C1_LINEAR */
        CONFIGS_ALL[9],  /* C_SHIP_LUT (SkMaskGamma 1.8, 0.25) */
        CONFIGS_ALL[12], /* C2_FG_GAMMA (1.55->1.10, c=0.20) */
        CONFIGS_ALL[4],  /* C3_COVERAGE_ONLY */
    };
    const char *cnames[] = { "C0_sRGB", "C1_Linear_GT", "C_Ship_SkMaskGamma_LUT", "C2_PGOC_FgGamma", "C3_CovOnly" };

    for (int ci = 0; ci < 8; ci++) {
        for (int mi = 0; mi < 5; mi++) {
            double sum_de = 0.0, max_de = 0.0;
            for (int a = 1; a < 255; a++) {
                RGB gt = composite_rgb(&comps[1], (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                RGB got = composite_rgb(&comps[mi], (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                double de = deltaE76(gt, got);
                sum_de += de;
                if (de > max_de) max_de = de;
            }
            /* Mid-alpha (a=128) linear luminance relative error */
            RGB gt50 = composite_rgb(&comps[1], 128, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
            RGB g50  = composite_rgb(&comps[mi], 128, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
            double Ygt = 0.2126 * srgb_to_linear(gt50.r) + 0.7152 * srgb_to_linear(gt50.g) + 0.0722 * srgb_to_linear(gt50.b);
            double Yg  = 0.2126 * srgb_to_linear(g50.r)  + 0.7152 * srgb_to_linear(g50.g)  + 0.0722 * srgb_to_linear(g50.b);
            double lum_err = (Ygt > 1e-4) ? (100.0 * (Yg - Ygt) / Ygt) : 0.0;

            /* Layered 2-pass test: composite 50% glyph onto bg, then composite a second overlapping 50% glyph */
            RGB gt_l1 = composite_rgb(&comps[1], 128, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
            RGB gt_l2 = composite_rgb(&comps[1], 128, cases[ci].fg, cases[ci].fg_a, gt_l1, 0);
            RGB m_l1  = composite_rgb(&comps[mi], 128, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
            RGB m_l2  = composite_rgb(&comps[mi], 128, cases[ci].fg, cases[ci].fg_a, m_l1, 0);
            double de_l2 = deltaE76(gt_l2, m_l2);

            fprintf(fp, "%s,%s,%.3f,%.3f,%.2f,%.3f\n",
                    cases[ci].name, cnames[mi], sum_de / 254.0, max_de, lum_err, de_l2);
        }
    }
    fclose(fp);
    printf("[OK] Wrote chromatic & layered compositing audit to %s\n", out_csv);
}

/* ============================================================================
 * AUDIT 7: Exact Byte-Level Pixel-Font Preservation Over Union Bounds
 * (Zero tolerance: exact uint8 RGB equality, both BoW & WoB, 4 fractional origins)
 * ============================================================================ */

static void run_pixel_font_exact_audit(FT_Library lib, GeomScratch *sc, const char *out_csv) {
    const char *unbroken = "/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem/research/pixel-aligned-fonts/.fonts/UnbrokenFont/Unbroken-Regular.ttf";
    FT_Face face = NULL;
    if (FT_New_Face(lib, unbroken, 0, &face) != 0) {
        fprintf(stderr, "[WARN] Unbroken font missing for exact byte audit\n");
        return;
    }

    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); FT_Done_Face(face); return; }
    fprintf(fp, "ppem,origin_subpx,polarity,arch,total_union_px,exact_diff_px,max_u8_diff,exact_byte_match\n");

    const double sizes[] = { 10.0, 20.0, 30.0, 14.0 };
    const double origins[] = { 0.0, 0.25, 0.50, 0.75 };
    const char *sample = "Hamburgefonstiv eao8g";

    const int test_idxs[] = { 0, 1, 2, 3, 9, 10, 12, 13 }; /* B1, B2, B3, B4, A4_ship, A5a_pr13, A6, A7 */

    for (int si = 0; si < 4; si++) {
        double ppem = sizes[si];
        for (int oi = 0; oi < 4; oi++) {
            double ox = origins[oi];
            for (int pol = 0; pol < 2; pol++) {
                RGB fg = pol ? (RGB){1,1,1} : (RGB){0,0,0};
                RGB bg = pol ? (RGB){0,0,0} : (RGB){1,1,1};

                for (int ti = 0; ti < 8; ti++) {
                    const PipelineConfig *cfg = &CONFIGS_ALL[test_idxs[ti]];
                    int total_union = 0, diff_px = 0, max_u8 = 0;

                    for (int k = 0; sample[k]; k++) {
                        FT_UInt gid = FT_Get_Char_Index(face, (FT_ULong)sample[k]);
                        if (!gid) continue;

                        /* Reference: unmodified stock sRGB (B1) */
                        FT_Outline ref_out;
                        Stage1Audit ra;
                        if (load_stage1_outline(face, gid, ppem, HINT_NONE, 0, sc, &ref_out, &ra) != 0) continue;
                        RasterBuf rb_ref;
                        if (rasterize_outline(lib, &ref_out, ox, 0.0, sc, &rb_ref) != 0) continue;

                        /* Candidate */
                        FT_Outline s1_out, s2_out;
                        Stage1Audit ca;
                        if (load_stage1_outline(face, gid, ppem, cfg->hint, cfg->bypass_pixel_opt, sc, &s1_out, &ca) != 0) continue;
                        int byp = 0; double dx = 0, dy = 0;
                        apply_stage2_geometry(face, 0, ppem, &s1_out, cfg, fg, sc, &s2_out, &byp, &dx, &dy);
                        RasterBuf rb_cand;
                        if (rasterize_outline(lib, &s2_out, ox, 0.0, sc, &rb_cand) != 0) continue;

                        /* Exact union bounding box in global pixel coordinates */
                        int ux0 = rb_ref.left < rb_cand.left ? rb_ref.left : rb_cand.left;
                        int ux1 = (rb_ref.left + rb_ref.width) > (rb_cand.left + rb_cand.width)
                                  ? (rb_ref.left + rb_ref.width) : (rb_cand.left + rb_cand.width);
                        int uy0 = (rb_ref.top - rb_ref.height) < (rb_cand.top - rb_cand.height)
                                  ? (rb_ref.top - rb_ref.height) : (rb_cand.top - rb_cand.height);
                        int uy1 = rb_ref.top > rb_cand.top ? rb_ref.top : rb_cand.top;

                        for (int py = uy0; py < uy1; py++) {
                            for (int px = ux0; px < ux1; px++) {
                                int rc = px - rb_ref.left, rr = rb_ref.top - 1 - py;
                                uint8_t cr = (rc >= 0 && rc < rb_ref.width && rr >= 0 && rr < rb_ref.height)
                                             ? rb_ref.cov[rr * rb_ref.width + rc] : 0;
                                int cc = px - rb_cand.left, cr2 = rb_cand.top - 1 - py;
                                uint8_t ccov = (cc >= 0 && cc < rb_cand.width && cr2 >= 0 && cr2 < rb_cand.height)
                                               ? rb_cand.cov[cr2 * rb_cand.width + cc] : 0;
                                if (cr == 0 && ccov == 0) continue;
                                total_union++;
                                RGB yr = composite_rgb(&CONFIGS_ALL[0], cr, fg, 1.0, bg, 0);
                                RGB yc = composite_rgb(cfg, ccov, fg, 1.0, bg, byp);
                                int d = abs((int)to_u8(yr.r) - (int)to_u8(yc.r));
                                if (d > 0) diff_px++;
                                if (d > max_u8) max_u8 = d;
                            }
                        }
                    }

                    fprintf(fp, "%.0f,%.2f,%s,%s,%d,%d,%d,%d\n",
                            ppem, ox, pol ? "WoB" : "BoW", cfg->name,
                            total_union, diff_px, max_u8, (diff_px == 0) ? 1 : 0);
                }
            }
        }
    }
    fclose(fp);
    FT_Done_Face(face);
    printf("[OK] Wrote exact byte-level pixel-font audit to %s\n", out_csv);
}

/* ============================================================================
 * AUDIT 8: Pixel-Grid Detector False-Positive Audit Across ALL Ordinary Fonts
 * ============================================================================ */

static void run_pixel_detector_fp_audit(FT_Library lib, GeomScratch *sc,
                                        const char **manifests, int n_manifests,
                                        const char *out_csv) {
    (void)lib;
    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }
    fprintf(fp, "corpus,face_id,category,ppem,n_glyphs,n_fp_glyphs_ge90,n_fp_glyphs_ge82,face_mean_fgrid,fp_glyph_list\n");

    const double sizes[] = { 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0 };
    const char *cnames[] = { "dev", "heldout", "unseen" };
    int total_glyph_evals = 0, total_fp90 = 0, total_fp82 = 0;

    for (int mi = 0; mi < n_manifests; mi++) {
        ManifestFace faces[128];
        int nf = load_manifest(manifests[mi], faces, 128);
        for (int fi = 0; fi < nf; fi++) {
            if (strcmp(faces[fi].category, "pixel-aligned") == 0) continue; /* only ordinary fonts! */
            FT_Face face = NULL;
            if (FT_New_Face(lib, faces[fi].path, faces[fi].face_index, &face) != 0) continue;
            apply_var_wght(face, faces[fi].wght_override);

            FT_Set_Pixel_Sizes(face, 0, 16);
            hb_font_t *hbf = hb_ft_font_create_referenced(face);
            hb_buffer_t *buf = hb_buffer_create();
            const char *txt = sample_text_for_script(faces[fi].script);
            hb_buffer_add_utf8(buf, txt, -1, 0, -1);
            hb_buffer_guess_segment_properties(buf);
            hb_shape(hbf, buf, NULL, 0);
            unsigned int ns = 0;
            hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &ns);
            FT_UInt gids[32]; int ng = 0;
            for (unsigned int k = 0; k < ns && ng < 24; k++) {
                FT_UInt g = infos[k].codepoint;
                if (!g) continue;
                int dup = 0; for (int d = 0; d < ng; d++) if (gids[d] == g) dup = 1;
                if (!dup) gids[ng++] = g;
            }
            hb_buffer_destroy(buf); hb_font_destroy(hbf);

            for (int si = 0; si < 8; si++) {
                int fp90 = 0, fp82 = 0, valid = 0;
                double sum_fg = 0.0;
                char fplist[256] = "";
                for (int gi = 0; gi < ng; gi++) {
                    FT_Outline o; Stage1Audit a;
                    if (load_stage1_outline(face, gids[gi], sizes[si], HINT_NONE, 0, sc, &o, &a) != 0) continue;
                    GlyphGeomMetrics gm;
                    analyze_outline_fast(&o, sc, &gm);
                    valid++;
                    total_glyph_evals++;
                    sum_fg += gm.pixel_grid_frac;
                    if (gm.pixel_grid_frac >= 0.82) {
                        fp82++; total_fp82++;
                    }
                    if (gm.pixel_grid_frac >= 0.90) {
                        fp90++; total_fp90++;
                        char tmp[32];
                        snprintf(tmp, sizeof(tmp), "%u(%.2f,%d);", gids[gi], gm.pixel_grid_frac, gm.hv_seg_count);
                        if (strlen(fplist) + strlen(tmp) < sizeof(fplist) - 1) strcat(fplist, tmp);
                    }
                }
                if (fp82 > 0) {
                    fprintf(fp, "%s,%s,%s,%.0f,%d,%d,%d,%.3f,%s\n",
                            cnames[mi], faces[fi].id, faces[fi].category, sizes[si],
                            valid, fp90, fp82, valid ? (sum_fg / valid) : 0.0, fplist);
                }
            }
            FT_Done_Face(face);
        }
    }
    fclose(fp);
    printf("[OK] Pixel-grid FP audit: %d/%d glyph-evals >=0.90 (%.2f%%), %d/%d >=0.82 (%.2f%%) -> %s\n",
           total_fp90, total_glyph_evals, total_glyph_evals ? 100.0 * total_fp90 / total_glyph_evals : 0.0,
           total_fp82, total_glyph_evals, total_glyph_evals ? 100.0 * total_fp82 / total_glyph_evals : 0.0, out_csv);
}

/* ============================================================================
 * AUDIT 9: H2 Continuous-Y Correspondence, Composite, Tricky & Fractional-ppem Smoothness Audit
 * ============================================================================ */

static void run_h2_smoothness_and_safety_audit(FT_Library lib, GeomScratch *sc,
                                               const char *manifest_tsv, const char *out_csv) {
    ManifestFace faces[128];
    int nf = load_manifest(manifest_tsv, faces, 128);
    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }
    fprintf(fp, "face_id,category,script,n_glyphs_tested,correspondence_fail_count,"
                "max_linear_adv_diff_px,max_hinted_adv_diff_px,"
                "h2_max_step_y_jump_px,h1_max_step_y_jump_px,h0_max_step_y_jump_px\n");

    for (int fi = 0; fi < nf; fi++) {
        FT_Face face = NULL;
        if (FT_New_Face(lib, faces[fi].path, faces[fi].face_index, &face) != 0) continue;
        apply_var_wght(face, faces[fi].wght_override);

        FT_Set_Pixel_Sizes(face, 0, 16);
        hb_font_t *hbf = hb_ft_font_create_referenced(face);
        hb_buffer_t *buf = hb_buffer_create();
        const char *txt = sample_text_for_script(faces[fi].script);
        hb_buffer_add_utf8(buf, txt, -1, 0, -1);
        hb_buffer_guess_segment_properties(buf);
        hb_shape(hbf, buf, NULL, 0);
        unsigned int ns = 0;
        hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &ns);
        FT_UInt gids[24]; int ng = 0;
        for (unsigned int k = 0; k < ns && ng < 16; k++) {
            FT_UInt g = infos[k].codepoint;
            if (!g) continue;
            int dup = 0; for (int d = 0; d < ng; d++) if (gids[d] == g) dup = 1;
            if (!dup) gids[ng++] = g;
        }
        hb_buffer_destroy(buf); hb_font_destroy(hbf);

        int corr_fails = 0;
        double max_lin_diff = 0.0, max_hint_diff = 0.0;
        double max_jump_h2 = 0.0, max_jump_h1 = 0.0, max_jump_h0 = 0.0;

        /* Sweep fractional ppem from 10.0 to 24.0 in 0.25 ppem steps (57 steps) */
        for (int gi = 0; gi < ng; gi++) {
            double prev_y[3][512];
            int prev_n[3] = { 0, 0, 0 };
            for (int step = 0; step <= 56; step++) {
                double ppem = 10.0 + 0.25 * step;
                for (int hm = 0; hm < 3; hm++) {
                    FT_Outline o; Stage1Audit a;
                    if (load_stage1_outline(face, gids[gi], ppem, (HintMode)hm, 0, sc, &o, &a) != 0) continue;
                    if (hm == 2) {
                        if (!a.h2_correspondence_ok) corr_fails++;
                        double ld = fabs(a.ft_linear_adv_px - a.design_adv_px);
                        double hd = fabs(a.ft_hinted_adv_px - a.design_adv_px);
                        if (ld > max_lin_diff) max_lin_diff = ld;
                        if (hd > max_hint_diff) max_hint_diff = hd;
                    }
                    int ncheck = o.n_points < 512 ? o.n_points : 512;
                    if (step > 0 && prev_n[hm] == ncheck) {
                        double max_dy = 0.0;
                        for (int i = 0; i < ncheck; i++) {
                            double cur_y = o.points[i].y / 64.0;
                            double dy = fabs(cur_y - prev_y[hm][i]);
                            if (dy > max_dy) max_dy = dy;
                        }
                        if (hm == 0 && max_dy > max_jump_h0) max_jump_h0 = max_dy;
                        if (hm == 1 && max_dy > max_jump_h1) max_jump_h1 = max_dy;
                        if (hm == 2 && max_dy > max_jump_h2) max_jump_h2 = max_dy;
                    }
                    for (int i = 0; i < ncheck; i++) prev_y[hm][i] = o.points[i].y / 64.0;
                    prev_n[hm] = ncheck;
                }
            }
        }

        fprintf(fp, "%s,%s,%s,%d,%d,%.6f,%.6f,%.4f,%.4f,%.4f\n",
                faces[fi].id, faces[fi].category, faces[fi].script, ng, corr_fails,
                max_lin_diff, max_hint_diff, max_jump_h2, max_jump_h1, max_jump_h0);
        FT_Done_Face(face);
    }
    fclose(fp);
    printf("[OK] Wrote H2 safety & fractional-ppem smoothness audit to %s\n", out_csv);
}

/* ============================================================================
 * AUDIT 1-3, 5-6, 10, 12: Full Factorial Corpus Benchmark + Glyph-Level Worst Cases
 * ============================================================================ */

static void run_audited_corpus(FT_Library lib, GeomScratch *sc,
                               const char *manifest_tsv, const char *out_csv,
                               const char *glyph_dist_csv_opt,
                               const PipelineConfig *cfgs, int n_cfgs,
                               const double *sizes, int n_sizes) {
    ManifestFace faces[128];
    int nf = load_manifest(manifest_tsv, faces, 128);
    if (nf == 0) return;

    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }
    fprintf(fp, "face_id,category,script,wght_override,ppem,arch,n_glyphs,"
                "ft_linear_adv_err_px,ft_hinted_adv_err_px,clip_rate_pct,"
                "phase_cv_pct,peak_contrast,bow_ink_L,wob_ink_L,gt_area_px,"
                "bow_ink_vs_gt,wob_bow_ratio,edge_sh_h,edge_sh_v,"
                "ref_holes,cand_holes,hole_loss_pct,counter_area_ratio,aperture_area_ratio,"
                "mean_dx_px,s1_us,s2_us,s3_rast_us,s3_comp_us,s2_heap_allocs,cache_mult\n");

    FILE *gfp = NULL;
    if (glyph_dist_csv_opt) {
        gfp = fopen(glyph_dist_csv_opt, "w");
        if (gfp) {
            fprintf(gfp, "face_id,category,script,ppem,gid,arch,bow_ink_vs_gt,wob_bow_ratio,"
                         "phase_cv_pct,ref_holes,cand_holes,counter_area_ratio,aperture_ratio,dx_px\n");
        }
    }

    for (int fi = 0; fi < nf; fi++) {
        FT_Face face = NULL;
        if (FT_New_Face(lib, faces[fi].path, faces[fi].face_index, &face) != 0) continue;
        apply_var_wght(face, faces[fi].wght_override);

        FT_Set_Pixel_Sizes(face, 0, 16);
        hb_font_t *hbf = hb_ft_font_create_referenced(face);
        hb_buffer_t *buf = hb_buffer_create();
        const char *txt = sample_text_for_script(faces[fi].script);
        hb_buffer_add_utf8(buf, txt, -1, 0, -1);
        hb_buffer_guess_segment_properties(buf);
        hb_shape(hbf, buf, NULL, 0);
        unsigned int ns = 0;
        hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &ns);

        FT_UInt gids[32]; int ng = 0;
        for (unsigned int k = 0; k < ns && ng < 18; k++) {
            FT_UInt g = infos[k].codepoint;
            if (!g) continue;
            int dup = 0; for (int d = 0; d < ng; d++) if (gids[d] == g) dup = 1;
            if (dup) continue;
            if (FT_Load_Glyph(face, g, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) == 0 &&
                face->glyph->format == FT_GLYPH_FORMAT_OUTLINE && face->glyph->outline.n_contours > 0) {
                gids[ng++] = g;
            }
        }
        hb_buffer_destroy(buf); hb_font_destroy(hbf);
        if (ng == 0) { FT_Done_Face(face); continue; }

        double gt_unit[32];
        for (int gi = 0; gi < ng; gi++) gt_unit[gi] = measure_gt_area_unit(face, gids[gi], sc);

        for (int si = 0; si < n_sizes; si++) {
            double ppem = sizes[si];

            /* Reference (B1 stock sRGB) 4-connected hole count, counter area & aperture per glyph */
            int ref_holes_g[32] = {0}, ref_area_g[32] = {0}, ref_aper_g[32] = {0};
            for (int gi = 0; gi < ng; gi++) {
                FT_Outline ro; Stage1Audit ra;
                if (load_stage1_outline(face, gids[gi], ppem, HINT_NONE, 0, sc, &ro, &ra) == 0) {
                    RasterBuf rrb;
                    if (rasterize_outline(lib, &ro, 0.0, 0.0, sc, &rrb) == 0) {
                        count_open_counters_composited(&rrb, &CONFIGS_ALL[0], 0, sc,
                                                       &ref_holes_g[gi], &ref_area_g[gi], &ref_aper_g[gi]);
                    }
                }
            }

            for (int ci = 0; ci < n_cfgs; ci++) {
                const PipelineConfig *cfg = &cfgs[ci];
                double max_lin_adv = 0.0, max_hint_adv = 0.0;
                int n_clip = 0, n_rast = 0;
                double s_cv = 0, s_pk = 0, s_bow = 0, s_wob = 0, s_gt = 0;
                double s_shh = 0, s_shv = 0, s_dx = 0;
                double t_s1 = 0, t_s2 = 0, t_rast = 0, t_comp = 0;
                int tot_ref_h = 0, tot_cand_h = 0, tot_ref_a = 0, tot_cand_a = 0;
                int tot_ref_ap = 0, tot_cand_ap = 0;
                uint64_t alloc_before = sc->heap_allocs_stage2;

                for (int gi = 0; gi < ng; gi++) {
                    FT_Outline s1_out, s2_bow, s2_wob;
                    Stage1Audit s1a;
                    double t0 = now_us();
                    if (load_stage1_outline(face, gids[gi], ppem, cfg->hint, cfg->bypass_pixel_opt,
                                            sc, &s1_out, &s1a) != 0)
                        continue;
                    double t1 = now_us();
                    t_s1 += (t1 - t0);

                    double la = fabs(s1a.ft_linear_adv_px - s1a.design_adv_px);
                    double ha = fabs(s1a.ft_hinted_adv_px - s1a.design_adv_px);
                    if (la > max_lin_adv) max_lin_adv = la;
                    if (ha > max_hint_adv) max_hint_adv = ha;

                    int byp = 0; double dx = 0, dy = 0;
                    double t2 = now_us();
                    apply_stage2_geometry(face, faces[fi].wght_override, ppem, &s1_out, cfg,
                                          (RGB){0,0,0}, sc, &s2_bow, &byp, &dx, &dy);
                    double t3 = now_us();
                    t_s2 += (t3 - t2);
                    s_dx += dx;

                    double peaks[8], g_bow = 0, g_shh = 0, g_shv = 0;
                    RasterBuf rb0 = {0};
                    for (int ph = 0; ph < 8; ph++) {
                        RasterBuf rb;
                        double tr0 = now_us();
                        int rerr = rasterize_outline(lib, &s2_bow, (double)ph / 8.0, 0.0, sc, &rb);
                        double tr1 = now_us();
                        t_rast += (tr1 - tr0);
                        if (rerr != 0) { peaks[ph] = 0.0; continue; }
                        if (ph == 0) rb0 = rb;
                        n_rast++;
                        if (rb.clipped) n_clip++;

                        ImageMetrics im;
                        double tc0 = now_us();
                        measure_composited_gray(&rb, cfg, (RGB){0,0,0}, (RGB){1,1,1}, byp, &im);
                        double tc1 = now_us();
                        t_comp += (tc1 - tc0);
                        peaks[ph] = im.peak_contrast;
                        g_bow += im.ink_Lstar;
                        g_shh += im.edge_sharp_h;
                        g_shv += im.edge_sharp_v;
                    }

                    double mp = 0, vp = 0;
                    for (int ph = 0; ph < 8; ph++) mp += peaks[ph];
                    mp /= 8.0;
                    for (int ph = 0; ph < 8; ph++) vp += (peaks[ph] - mp) * (peaks[ph] - mp);
                    double g_cv = (mp > 1e-6) ? (100.0 * sqrt(vp / 8.0) / mp) : 0.0;
                    g_bow /= 8.0; g_shh /= 8.0; g_shv /= 8.0;

                    int ch = 0, ca = 0, cap = 0;
                    count_open_counters_composited(&rb0, cfg, byp, sc, &ch, &ca, &cap);
                    tot_ref_h += ref_holes_g[gi];
                    tot_cand_h += (ch < ref_holes_g[gi] ? ch : ref_holes_g[gi]);
                    tot_ref_a += ref_area_g[gi];
                    tot_cand_a += ca;
                    tot_ref_ap += ref_aper_g[gi];
                    tot_cand_ap += cap;

                    /* WoB at 2 phases */
                    int byp2 = 0; double dx2 = 0, dy2 = 0;
                    apply_stage2_geometry(face, faces[fi].wght_override, ppem, &s1_out, cfg,
                                          (RGB){1,1,1}, sc, &s2_wob, &byp2, &dx2, &dy2);
                    double g_wob = 0;
                    for (int ph = 0; ph < 2; ph++) {
                        RasterBuf rb;
                        if (rasterize_outline(lib, &s2_wob, ph * 0.5, 0.0, sc, &rb) == 0) {
                            ImageMetrics imw;
                            measure_composited_gray(&rb, cfg, (RGB){1,1,1}, (RGB){0,0,0}, byp2, &imw);
                            g_wob += imw.ink_Lstar;
                        }
                    }
                    g_wob /= 2.0;

                    double g_gt = gt_unit[gi] * ppem * ppem;
                    s_cv += g_cv; s_pk += mp; s_bow += g_bow; s_wob += g_wob;
                    s_gt += g_gt; s_shh += g_shh; s_shv += g_shv;

                    if (gfp) {
                        double c_ar = (ref_area_g[gi] > 0) ? ((double)ca / (double)ref_area_g[gi]) : 1.0;
                        double ap_r = (ref_aper_g[gi] > 0) ? ((double)cap / (double)ref_aper_g[gi]) : 1.0;
                        fprintf(gfp, "%s,%s,%s,%.0f,%u,%s,%.4f,%.4f,%.3f,%d,%d,%.4f,%.4f,%.4f\n",
                                faces[fi].id, faces[fi].category, faces[fi].script, ppem, gids[gi],
                                cfg->name, (g_gt > 1e-6) ? (g_bow / g_gt) : 0.0,
                                (g_bow > 1e-6) ? (g_wob / g_bow) : 0.0,
                                g_cv, ref_holes_g[gi], ch, c_ar, ap_r, dx);
                    }
                }

                double dng = (double)ng;
                double hole_loss = (tot_ref_h > 0) ? (100.0 * (double)(tot_ref_h - tot_cand_h) / (double)tot_ref_h) : 0.0;
                double area_rat  = (tot_ref_a > 0) ? ((double)tot_cand_a / (double)tot_ref_a) : 1.0;
                double aper_rat  = (tot_ref_ap > 0) ? ((double)tot_cand_ap / (double)tot_ref_ap) : 1.0;

                fprintf(fp, "%s,%s,%s,%d,%.1f,%s,%d,"
                            "%.6f,%.6f,%.3f,"
                            "%.4f,%.4f,%.4f,%.4f,%.4f,"
                            "%.4f,%.4f,%.4f,%.4f,"
                            "%d,%d,%.3f,%.4f,%.4f,"
                            "%.4f,%.3f,%.3f,%.3f,%.3f,%llu,%d\n",
                        faces[fi].id, faces[fi].category, faces[fi].script, faces[fi].wght_override,
                        ppem, cfg->name, ng,
                        max_lin_adv, max_hint_adv, n_rast ? (100.0 * n_clip / n_rast) : 0.0,
                        s_cv / dng, s_pk / dng, s_bow / dng, s_wob / dng, s_gt / dng,
                        (s_gt > 1e-6) ? (s_bow / s_gt) : 0.0, (s_bow > 1e-6) ? (s_wob / s_bow) : 0.0,
                        s_shh / dng, s_shv / dng,
                        tot_ref_h, tot_cand_h, hole_loss, area_rat, aper_rat,
                        s_dx / dng, t_s1 / dng, t_s2 / dng, t_rast / (dng * 8.0), t_comp / (dng * 8.0),
                        (unsigned long long)(sc->heap_allocs_stage2 - alloc_before), cfg->cache_multiplier);
            }
        }
        FT_Done_Face(face);
    }
    if (gfp) fclose(gfp);
    fclose(fp);
    printf("[OK] Wrote audited corpus benchmark to %s (%d faces x %d sizes x %d cfgs)\n",
           out_csv, nf, n_sizes, n_cfgs);
}

/* ============================================================================
 * AUDIT 11: Sensitivity Analysis on Dev Corpus Only (Zero Held-Out Tuning!)
 * ============================================================================ */

static void run_sensitivity_audit_dev(FT_Library lib, GeomScratch *sc,
                                      const char *dev_manifest, const char *out_csv) {
    /* Sweep w0, delta_max, and C2 gamma endpoints on dev corpus ONLY */
    const PipelineConfig sens[] = {
        { "PGOC_default_w180_d16",  HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.80, 0.16, 1.55, 1.10, 0.20, 1, 1 },
        { "PGOC_w0_140",            HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.40, 0.16, 1.55, 1.10, 0.20, 1, 1 },
        { "PGOC_w0_220",            HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 2.20, 0.16, 1.55, 1.10, 0.20, 1, 1 },
        { "PGOC_dmax_12",           HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.80, 0.12, 1.55, 1.10, 0.20, 1, 1 },
        { "PGOC_dmax_20",           HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.80, 0.20, 1.55, 1.10, 0.20, 1, 1 },
        { "PGOC_c2_g140_100_c00",   HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.80, 0.16, 1.40, 1.00, 0.00, 1, 1 },
        { "PGOC_c2_g180_120_c20",   HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.80, 0.16, 1.80, 1.20, 0.20, 1, 1 },
        { "PGOC_c2_g180_180_c25",   HINT_NONE, GEOM_G4_PGOC_FAST,      COMP_C2_FG_GAMMA, 1.0, 1.80, 0.16, 1.80, 1.80, 0.25, 1, 1 },
        { "SIMPLE_hyd_c2_default",  HINT_NONE, GEOM_G4S_SIMPLE_1PARAM, COMP_C2_FG_GAMMA, 1.0, 1.80, 0.16, 1.55, 1.10, 0.20, 1, 1 },
        { "SIMPLE_hyd_srgb",        HINT_NONE, GEOM_G4S_SIMPLE_1PARAM, COMP_C0_SRGB,     1.0, 1.80, 0.16, 1.55, 1.10, 0.20, 1, 1 }
    };
    const double sizes[] = { 10.0, 14.0, 20.0, 28.0 };
    run_audited_corpus(lib, sc, dev_manifest, out_csv, NULL, sens, 10, sizes, 4);
}

/* ============================================================================
 * Main Entry Point
 * ============================================================================ */

int main(int argc, char **argv) {
    const char *res_dir = (argc >= 2) ? argv[1] : "results";
    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) { fprintf(stderr, "FT_Init_FreeType failed\n"); return 1; }
    FT_Bool ft_no_dark = 1;
    FT_Property_Set(lib, "autofitter", "no-stem-darkening", &ft_no_dark);
    FT_Property_Set(lib, "cff", "no-stem-darkening", &ft_no_dark);
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &ft_no_dark);
    init_shipping_coretext_lut();

    GeomScratch *sc = (GeomScratch *)calloc(1, sizeof(GeomScratch));
    if (!sc) return 1;

    char p_dev[512], p_ho[512], p_unseen[512];
    snprintf(p_dev,    sizeof(p_dev),    "%s/dev_manifest.tsv",          res_dir);
    snprintf(p_ho,     sizeof(p_ho),     "%s/heldout_manifest.tsv",      res_dir);
    snprintf(p_unseen, sizeof(p_unseen), "%s/unseen_audit_manifest.tsv", res_dir);

    char out[512], out_g[512];
    const double sizes[] = { 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0 };

    /* 1. Chromatic, transparency & layered compositing audit (Item 4) */
    snprintf(out, sizeof(out), "%s/audit_chromatic.csv", res_dir);
    run_chromatic_compositing_audit(out);

    /* 2. Exact byte-level pixel-font audit over union bounds (Item 7) */
    snprintf(out, sizeof(out), "%s/audit_pixel_exact.csv", res_dir);
    run_pixel_font_exact_audit(lib, sc, out);

    /* 3. Pixel-grid detector false-positive audit across ALL 117 ordinary faces (Item 8) */
    const char *all_manifests[3] = { p_dev, p_ho, p_unseen };
    snprintf(out, sizeof(out), "%s/audit_pixel_fp.csv", res_dir);
    run_pixel_detector_fp_audit(lib, sc, all_manifests, 3, out);

    /* 4. H2 correspondence & fractional-ppem smoothness audit on unseen 24-face corpus (Item 9) */
    snprintf(out, sizeof(out), "%s/audit_h2_smoothness.csv", res_dir);
    run_h2_smoothness_and_safety_audit(lib, sc, p_unseen, out);

    /* 5. Full 15-config factorial + exact baseline ablation on dev (69 faces, excl G3 for speed) */
    snprintf(out, sizeof(out), "%s/audit_factorial_dev.csv", res_dir);
    run_audited_corpus(lib, sc, p_dev, out, NULL, CONFIGS_ALL, N_CONFIGS_ALL - 1, sizes, 8);

    /* 6. Full 16-config (incl G3 oracle) + glyph-level distribution on held-out 25 faces */
    snprintf(out, sizeof(out), "%s/audit_factorial_heldout.csv", res_dir);
    snprintf(out_g, sizeof(out_g), "%s/audit_glyph_dist_heldout.csv", res_dir);
    run_audited_corpus(lib, sc, p_ho, out, out_g, CONFIGS_ALL, N_CONFIGS_ALL, sizes, 8);

    /* 7. Full 16-config (incl G3 oracle) + glyph-level distribution on brand-new 24 unseen faces */
    snprintf(out, sizeof(out), "%s/audit_factorial_unseen.csv", res_dir);
    snprintf(out_g, sizeof(out_g), "%s/audit_glyph_dist_unseen.csv", res_dir);
    run_audited_corpus(lib, sc, p_unseen, out, out_g, CONFIGS_ALL, N_CONFIGS_ALL, sizes, 8);

    /* 8. Parameter sensitivity & simpler-alternative sweep on dev corpus ONLY (Item 11) */
    snprintf(out, sizeof(out), "%s/audit_sensitivity_dev.csv", res_dir);
    run_sensitivity_audit_dev(lib, sc, p_dev, out);

    free(sc);
    FT_Done_FreeType(lib);
    return 0;
}
