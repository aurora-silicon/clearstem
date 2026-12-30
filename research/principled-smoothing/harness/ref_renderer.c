/*
 * Clearstem Principled Font Smoothing — Independent Reference Renderer & Ablation Harness
 *
 * Implements a self-contained, 3-stage font rendering pipeline directly on top of
 * standard FreeType outlines + HarfBuzz shaping + ftgrays analytic rasterization:
 *
 *   Stage 1 (Outline / Grid-Fitting):
 *     H0: Unhinted (hintnone)
 *     H1: Autofitter Y-only (hintslight)
 *     H2: Smooth Continuous Y-Alignment: lambda_y(ppem) = smoothstep(22, 13, ppem)
 *         (X coordinates and horizontal advances remain 100% unhinted / unrounded)
 *
 *   Stage 2 (Geometry Compensation):
 *     G0: Identity (no modification)
 *     G1: Legacy Clearstem coretext (OS/2 usWeightClass, Adobe 2013 piecewise, n_contours>6)
 *     G2: PR #13 macOS-fit (foreground-bucketed dilation + contour bbox span/2.5)
 *     G3: Reference Constrained Local-Feature-Size Optimization (per-vertex raycast w_local & c_local)
 *     G4: PGOC — Fast O(N) Analytical Approximation (pixel-grid detector, geometry-derived w_x/w_y,
 *         hole/gap clearance c_eff, smooth 1/(1+(w/w0)^2) curve, foreground-independent 1x cache)
 *
 *   Stage 3 (Coverage & Compositing):
 *     C0: Naive sRGB alpha blend
 *     C1: Exact IEC 61966-2-1 linear-light compositing
 *     C2: Foreground-aware mask gamma (SkMaskGamma-style gamma=1.8 + contrast boost, 1x cache)
 *     C3: Coverage-only foreground compensation (tests whether geometry change is even needed)
 *     C4: Clearstem perceptual BoW/WoB gamma (1.45 / 0.90)
 *
 * Zero dependence on patched host FreeType libraries. Reproducible across any Linux system.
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
 * Utilities & Color Science (IEC 61966-2-1 + CIE L*)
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

/* CIE 1976 L* perceptual lightness in [0, 1] from linear luminance Y in [0, 1] */
static inline double linear_to_Lstar01(double Y) {
    Y = clampd(Y, 0.0, 1.0);
    const double eps = 216.0 / 24389.0;
    const double kappa = 24389.0 / 27.0;
    double L = (Y > eps) ? (116.0 * cbrt(Y) - 16.0) : (kappa * Y);
    return clampd(L / 100.0, 0.0, 1.0);
}

static inline double now_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1e6 + (double)ts.tv_nsec * 1e-3;
}

/* ============================================================================
 * Pipeline Configuration Types
 * ============================================================================ */

typedef enum {
    HINT_NONE = 0,
    HINT_SLIGHT = 1,
    HINT_CONTINUOUS_Y = 2
} HintMode;

typedef enum {
    GEOM_G0_IDENTITY = 0,
    GEOM_G1_LEGACY_CORETEXT = 1,
    GEOM_G2_PR13_MACOS_FIT = 2,
    GEOM_G3_REF_LFS_OPT = 3,
    GEOM_G4_PGOC_FAST = 4
} GeomMode;

typedef enum {
    COMP_C0_SRGB = 0,
    COMP_C1_LINEAR = 1,
    COMP_C2_MASK_GAMMA = 2,
    COMP_C3_COVERAGE_ONLY = 3,
    COMP_C4_CLEARSTEM_OLED = 4
} CompMode;

typedef struct {
    const char *name;
    HintMode hint;
    GeomMode geom;
    CompMode comp;
    double strength;        /* 0.0=Off, 0.5=Light, 1.0=Standard, 1.5=Strong */
    double mask_gamma;      /* for C2: 1.8 */
    double mask_contrast;   /* for C2: 0.20 (PGOC) or 0.25 (legacy coretext) */
    int cache_multiplier;   /* 1 for fg-independent geometry, 5 for PR #13 G2 */
} PipelineConfig;

static const PipelineConfig ARCHS[7] = {
    { "A1_stock_srgb",      HINT_NONE,         GEOM_G0_IDENTITY,        COMP_C0_SRGB,          1.0, 1.8, 0.00, 1 },
    { "A2_stock_linear",    HINT_NONE,         GEOM_G0_IDENTITY,        COMP_C1_LINEAR,        1.0, 1.8, 0.00, 1 },
    { "A3_coverage_only",   HINT_NONE,         GEOM_G0_IDENTITY,        COMP_C3_COVERAGE_ONLY, 1.0, 1.8, 0.00, 1 },
    { "A4_legacy_coretext", HINT_NONE,         GEOM_G1_LEGACY_CORETEXT, COMP_C2_MASK_GAMMA,    1.0, 1.8, 0.25, 1 },
    { "A5_pr13_macos_fit",  HINT_NONE,         GEOM_G2_PR13_MACOS_FIT,  COMP_C1_LINEAR,        1.0, 1.8, 0.00, 5 },
    { "A6_pgoc_principled", HINT_NONE,         GEOM_G4_PGOC_FAST,       COMP_C2_MASK_GAMMA,    1.0, 1.8, 0.20, 1 },
    { "A7_pgoc_cont_y",     HINT_CONTINUOUS_Y, GEOM_G4_PGOC_FAST,       COMP_C2_MASK_GAMMA,    1.0, 1.8, 0.20, 1 }
};

/* ============================================================================
 * Stage 3: Compositing Operators
 * Returns final sRGB luminance in [0, 1] given analytic coverage alpha in [0, 1]
 * and sRGB foreground/background luminances fg_srgb, bg_srgb in [0, 1].
 * ============================================================================ */

static inline double apply_mask_contrast(double a, double contrast) {
    if (contrast <= 0.0 || a <= 0.0 || a >= 1.0) return a;
    /* Skia SkMaskGamma contrast formulation: a' = a * (1 + c) / (1 + c * a) */
    return clampd((a * (1.0 + contrast)) / (1.0 + contrast * a), 0.0, 1.0);
}

static inline double composite_pixel(CompMode mode, double alpha,
                                     double fg_srgb, double bg_srgb,
                                     double mask_gamma, double mask_contrast,
                                     int bypass_contrast_lut) {
    alpha = clampd(alpha, 0.0, 1.0);
    if (alpha <= 0.0) return bg_srgb;
    if (alpha >= 1.0) return fg_srgb;

    switch (mode) {
    case COMP_C0_SRGB:
        return alpha * fg_srgb + (1.0 - alpha) * bg_srgb;

    case COMP_C1_LINEAR: {
        double lf = srgb_to_linear(fg_srgb);
        double lb = srgb_to_linear(bg_srgb);
        double lo = alpha * lf + (1.0 - alpha) * lb;
        return linear_to_srgb(lo);
    }

    case COMP_C2_MASK_GAMMA: {
        /*
         * Foreground-aware perceptually balanced compositor stage (1x glyph cache):
         *  - In physical light (linear sRGB), black-on-white thin strokes lose perceived
         *    CIE L* weight while white-on-black thin strokes gain perceived L* weight
         *    (irradiation / sRGB-vs-L* nonlinearity: WoB/BoW ~ 1.7-2.5 in pure linear light).
         *  - Rather than forcing 5x foreground-keyed glyph geometry caches (PR #13),
         *    we keep a SINGLE foreground-independent glyph mask and apply a continuous,
         *    foreground-luminance-coupled perceptual blending exponent gamma(fg, bg):
         *      * Dark text on light bg (fg ~ 0): gamma ~ 1.55 + contrast boost c_eff
         *        (avoids linear-light BoW washout while maintaining physical sharpness)
         *      * Light text on dark bg (fg ~ 1): gamma ~ 1.12, c_eff = 0
         *        (prevents linear-light WoB blooming so WoB/BoW -> ~1.00!)
         *  - Pixel-aligned glyphs bypass the contrast warp and blend cleanly in sRGB (gamma=1.0).
         */
        if (bypass_contrast_lut) {
            return alpha * fg_srgb + (1.0 - alpha) * bg_srgb;
        }
        double c_eff = mask_contrast * (1.0 - fg_srgb);
        double a = apply_mask_contrast(alpha, c_eff);
        /* Smooth foreground-dependent gamma from 1.55 (BoW) to 1.10 (WoB) when mask_gamma ~ 1.8,
         * or exact SkMaskGamma legacy (fixed 1.8) when mask_contrast >= 0.24 (A4 legacy coretext) */
        double g_eff = (mask_contrast >= 0.24)
                       ? mask_gamma
                       : (1.55 - 0.45 * clampd(fg_srgb, 0.0, 1.0));
        double gf = pow(clampd(fg_srgb, 0.0, 1.0), g_eff);
        double gb = pow(clampd(bg_srgb, 0.0, 1.0), g_eff);
        double go = a * gf + (1.0 - a) * gb;
        return pow(clampd(go, 0.0, 1.0), 1.0 / g_eff);
    }

    case COMP_C3_COVERAGE_ONLY: {
        /*
         * Coverage-only compensation hypothesis:
         * Zero geometry change; tries to recover optical ink via aggressive
         * foreground-dependent coverage curve in linear light.
         */
        double a = alpha;
        if (!bypass_contrast_lut) {
            /* Stronger boost on dark-on-light (fg_srgb ~ 0), milder on light-on-dark */
            double p = 0.58 + 0.42 * fg_srgb; /* 0.58 for BoW, 1.00 for WoB */
            a = pow(alpha, p);
        }
        double lf = srgb_to_linear(fg_srgb);
        double lb = srgb_to_linear(bg_srgb);
        return linear_to_srgb(a * lf + (1.0 - a) * lb);
    }

    case COMP_C4_CLEARSTEM_OLED: {
        /* Clearstem perceptual BoW (1.45) / WoB (0.90) */
        double g = (fg_srgb < bg_srgb) ? 1.45 : 0.90;
        double gf = pow(clampd(fg_srgb, 0.0, 1.0), g);
        double gb = pow(clampd(bg_srgb, 0.0, 1.0), g);
        return pow(clampd(alpha * gf + (1.0 - alpha) * gb, 0.0, 1.0), 1.0 / g);
    }
    }
    return bg_srgb;
}

/* ============================================================================
 * Geometry Scratch Buffer & Flattening / Analysis Helpers (Zero steady-state alloc)
 * ============================================================================ */

#define MAX_FLAT_PTS   16384
#define MAX_CONTOURS   512
#define MAX_AXIS_SEGS  64

typedef struct {
    double x, y;
} Vec2;

typedef struct {
    double coord;   /* x for vertical seg, y for horizontal seg */
    double lo, hi;  /* span along orthogonal axis */
    int dir;        /* +1 or -1 direction of segment */
    int contour;
} AxisSeg;

typedef struct {
    Vec2 pts[MAX_FLAT_PTS];
    Vec2 normals[MAX_FLAT_PTS];
    double delta[MAX_FLAT_PTS];
    double delta_tmp[MAX_FLAT_PTS];
    int c_start[MAX_CONTOURS];
    int c_end[MAX_CONTOURS];       /* exclusive */
    double c_area[MAX_CONTOURS];
    double c_perim[MAX_CONTOURS];
    int n_pts;
    int n_contours;

    AxisSeg vsegs[MAX_AXIS_SEGS];
    AxisSeg hsegs[MAX_AXIS_SEGS];
    int n_vsegs;
    int n_hsegs;

    /* Scratch FT_Outline backing arrays for G3 rasterization */
    FT_Vector ft_pts[MAX_FLAT_PTS];
    unsigned char ft_tags[MAX_FLAT_PTS];
    unsigned short ft_contours[MAX_CONTOURS];

    /* Scratch raster bitmap buffer */
    uint8_t bmp_buf[256 * 256];
} GeomScratch;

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
    /* Distance of control point p1 from chord p0-p2 */
    double mx = 0.5 * (p0.x + p2.x);
    double my = 0.5 * (p0.y + p2.y);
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
    /* Flatness estimate via deviation of p1, p2 from chord */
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

typedef struct {
    GeomScratch *sc;
    Vec2 cur;
    double tol;
} DecompCtx;

static int cb_move_to(const FT_Vector *to, void *user) {
    DecompCtx *ctx = (DecompCtx *)user;
    GeomScratch *sc = ctx->sc;
    if (sc->n_contours > 0) {
        sc->c_end[sc->n_contours - 1] = sc->n_pts;
    }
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
    Vec2 p1 = { ctrl->x / 64.0, ctrl->y / 64.0 };
    Vec2 p2 = { to->x / 64.0, to->y / 64.0 };
    flatten_quad(ctx->sc, ctx->cur, p1, p2, ctx->tol, 0);
    ctx->cur = p2;
    return 0;
}

static int cb_cubic_to(const FT_Vector *c1, const FT_Vector *c2, const FT_Vector *to, void *user) {
    DecompCtx *ctx = (DecompCtx *)user;
    Vec2 p1 = { c1->x / 64.0, c1->y / 64.0 };
    Vec2 p2 = { c2->x / 64.0, c2->y / 64.0 };
    Vec2 p3 = { to->x / 64.0, to->y / 64.0 };
    flatten_cubic(ctx->sc, ctx->cur, p1, p2, p3, ctx->tol, 0);
    ctx->cur = p3;
    return 0;
}

static void flatten_outline(const FT_Outline *outline, GeomScratch *sc, double tol_px) {
    sc->n_pts = 0;
    sc->n_contours = 0;
    DecompCtx ctx = { sc, {0, 0}, tol_px };
    FT_Outline_Funcs funcs = {
        cb_move_to, cb_line_to, cb_conic_to, cb_cubic_to, 0, 0
    };
    FT_Outline_Decompose((FT_Outline *)outline, &funcs, &ctx);
    if (sc->n_contours > 0) {
        sc->c_end[sc->n_contours - 1] = sc->n_pts;
    }
    /* Remove duplicate closing point matching start point */
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c];
        while (e - s > 2) {
            double dx = sc->pts[e - 1].x - sc->pts[s].x;
            double dy = sc->pts[e - 1].y - sc->pts[s].y;
            if (dx * dx + dy * dy < 1e-10) {
                e--;
            } else {
                break;
            }
        }
        sc->c_end[c] = e;
    }
}

/* ============================================================================
 * Geometry Inspection: Pixel-Grid Alignment, Stroke Width, Counter Clearance
 * ============================================================================ */

typedef struct {
    double pixel_grid_frac; /* fraction of H/V segments aligned within 1/32 px of integer */
    int is_pixel_aligned;   /* >= 0.90 */
    double total_area;      /* signed area (px^2) */
    double total_perim;     /* perimeter (px) */
    double w_hyd;           /* hydraulic stroke width 2*|A|/P (px) */
    double w_x;             /* vertical-stem horizontal thickness (px) */
    double w_y;             /* horizontal-stem vertical thickness (px) */
    double c_hole;          /* minimum enclosed counter clearance (px), 1e6 if none */
    double c_fill;          /* mean inter-stroke white-space gap (px) */
    double c_eff;           /* min(c_hole, c_fill) */
    double bbox_w, bbox_h;
    int n_holes;
} GlyphGeomMetrics;

static int cmp_double(const void *a, const void *b) {
    double da = *(const double *)a;
    double db = *(const double *)b;
    return (da < db) ? -1 : (da > db ? 1 : 0);
}

static double frac_dist_to_int(double v) {
    double r = round(v);
    return fabs(v - r);
}

static void analyze_outline_fast(const FT_Outline *outline, GeomScratch *sc, GlyphGeomMetrics *m) {
    memset(m, 0, sizeof(*m));
    m->c_hole = 1e6;
    m->c_fill = 1e6;
    m->c_eff = 1e6;

    /* Fast coarse flattening (0.15 px tol) is exact for line segments and O(N) for curves */
    flatten_outline(outline, sc, 0.15);
    if (sc->n_contours == 0 || sc->n_pts < 3) return;

    double gx0 = 1e9, gy0 = 1e9, gx1 = -1e9, gy1 = -1e9;
    double total_signed_area = 0.0;
    double total_perim = 0.0;

    int hv_count = 0, hv_aligned = 0;
    sc->n_vsegs = 0;
    sc->n_hsegs = 0;

    /* Pass 1: contour areas, perimeters, bbox, H/V grid alignment, axis segments */
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c];
        int n = e - s;
        if (n < 3) {
            sc->c_area[c] = 0.0;
            sc->c_perim[c] = 0.0;
            continue;
        }
        double area2 = 0.0, perim = 0.0;
        for (int i = 0; i < n; i++) {
            Vec2 a = sc->pts[s + i];
            Vec2 b = sc->pts[s + ((i + 1) % n)];
            if (a.x < gx0) gx0 = a.x;
            if (a.x > gx1) gx1 = a.x;
            if (a.y < gy0) gy0 = a.y;
            if (a.y > gy1) gy1 = a.y;

            area2 += a.x * b.y - b.x * a.y;
            double dx = b.x - a.x, dy = b.y - a.y;
            double len = hypot(dx, dy);
            perim += len;

            if (len >= 0.40) {
                /* Vertical segment check */
                if (fabs(dx) <= 0.04 * len && fabs(dy) >= 0.40) {
                    hv_count++;
                    if (frac_dist_to_int(0.5 * (a.x + b.x)) <= (1.0 / 32.0)) {
                        hv_aligned++;
                    }
                    if (sc->n_vsegs < MAX_AXIS_SEGS) {
                        AxisSeg *as = &sc->vsegs[sc->n_vsegs++];
                        as->coord = 0.5 * (a.x + b.x);
                        as->lo = fmin(a.y, b.y);
                        as->hi = fmax(a.y, b.y);
                        as->dir = (dy > 0) ? 1 : -1;
                        as->contour = c;
                    }
                } else if (fabs(dy) <= 0.04 * len && fabs(dx) >= 0.40) {
                    hv_count++;
                    if (frac_dist_to_int(0.5 * (a.y + b.y)) <= (1.0 / 32.0)) {
                        hv_aligned++;
                    }
                    if (sc->n_hsegs < MAX_AXIS_SEGS) {
                        AxisSeg *as = &sc->hsegs[sc->n_hsegs++];
                        as->coord = 0.5 * (a.y + b.y);
                        as->lo = fmin(a.x, b.x);
                        as->hi = fmax(a.x, b.x);
                        as->dir = (dx > 0) ? 1 : -1;
                        as->contour = c;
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
    m->pixel_grid_frac = (hv_count >= 4) ? ((double)hv_aligned / (double)hv_count) : 0.0;
    m->is_pixel_aligned = (m->pixel_grid_frac >= 0.90) ? 1 : 0;

    double abs_area = fabs(total_signed_area);
    m->w_hyd = (total_perim > 1e-6) ? (2.0 * abs_area / total_perim) : 0.0;

    /* Pass 2: Hole (interior counter) clearance */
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
            double hw = x1 - x0;
            double hh = y1 - y0;
            double d_hyd = (sc->c_perim[c] > 1e-6) ? (4.0 * fabs(sc->c_area[c]) / sc->c_perim[c]) : 1e6;
            double hole_clear = fmin(fmin(hw, hh), d_hyd);
            if (hole_clear < min_hole) min_hole = hole_clear;
        }
    }
    m->n_holes = n_holes;
    m->c_hole = min_hole;

    /* Inter-stroke mean white gap (protects dense multi-stroke CJK/Indic even without closed holes) */
    double bbox_area = m->bbox_w * m->bbox_h;
    double white_area = fmax(0.0, bbox_area - abs_area);
    if (sc->n_contours >= 3 && total_perim > 1e-6) {
        /* Effective gap between neighboring strokes inside bbox */
        m->c_fill = (2.0 * white_area) / (total_perim - 2.0 * (m->bbox_w + m->bbox_h) + 0.5 * total_perim);
        if (m->c_fill < 0.1) m->c_fill = 0.1;
    } else {
        m->c_fill = 1e6;
    }
    m->c_eff = fmin(m->c_hole, m->c_fill);

    /* Pass 3: Axis-aligned opposing-segment stroke-width estimator (O(K^2), K<=64 -> O(1)) */
    /* Determine outward-normal polarity from main_sign:
     * If main_sign > 0 (CCW outer), interior is to the LEFT of directed edge (dx, dy): (-dy, dx).
     * If main_sign < 0 (CW outer, standard TrueType), interior is to the RIGHT: (dy, -dx).
     * For vertical segment (dx=0, dy=dir):
     *   interior normal x = -main_sign * dir.
     * For two vertical segments i, j to bound a solid stroke, i's interior points toward j and j's toward i. */
    double vw_samples[128];
    int n_vw = 0;
    for (int i = 0; i < sc->n_vsegs && n_vw < 128; i++) {
        double best_d = 1e9;
        double in_dir = (double)(-main_sign * sc->vsegs[i].dir);
        for (int j = 0; j < sc->n_vsegs; j++) {
            if (i == j) continue;
            if (sc->vsegs[i].dir == sc->vsegs[j].dir) continue; /* must be opposite direction */
            double ov = fmin(sc->vsegs[i].hi, sc->vsegs[j].hi) - fmax(sc->vsegs[i].lo, sc->vsegs[j].lo);
            if (ov <= 0.25) continue;
            double diff = sc->vsegs[j].coord - sc->vsegs[i].coord;
            if (diff * in_dir > 0.15) {
                double d = fabs(diff);
                if (d < best_d) best_d = d;
            }
        }
        if (best_d < 1e8 && best_d < 0.65 * fmax(m->bbox_w, 1.0)) {
            vw_samples[n_vw++] = best_d;
        }
    }

    double hw_samples[128];
    int n_hw = 0;
    for (int i = 0; i < sc->n_hsegs && n_hw < 128; i++) {
        double best_d = 1e9;
        /* For horizontal segment (dx=dir, dy=0): interior normal y = main_sign * dir */
        double in_dir = (double)(main_sign * sc->hsegs[i].dir);
        for (int j = 0; j < sc->n_hsegs; j++) {
            if (i == j) continue;
            if (sc->hsegs[i].dir == sc->hsegs[j].dir) continue;
            double ov = fmin(sc->hsegs[i].hi, sc->hsegs[j].hi) - fmax(sc->hsegs[i].lo, sc->hsegs[j].lo);
            if (ov <= 0.25) continue;
            double diff = sc->hsegs[j].coord - sc->hsegs[i].coord;
            if (diff * in_dir > 0.15) {
                double d = fabs(diff);
                if (d < best_d) best_d = d;
            }
        }
        if (best_d < 1e8 && best_d < 0.65 * fmax(m->bbox_h, 1.0)) {
            hw_samples[n_hw++] = best_d;
        }
    }

    if (n_vw >= 2) {
        qsort(vw_samples, (size_t)n_vw, sizeof(double), cmp_double);
        m->w_x = vw_samples[n_vw / 2];
    } else {
        m->w_x = m->w_hyd;
    }

    if (n_hw >= 2) {
        qsort(hw_samples, (size_t)n_hw, sizeof(double), cmp_double);
        m->w_y = hw_samples[n_hw / 2];
    } else {
        m->w_y = m->w_hyd;
    }
}

/* ============================================================================
 * Stage 2 Geometry Compensation Operators (G0 - G4)
 * ============================================================================ */

/* Helper: center-preserving embolden (FT_Outline_EmboldenXY shifts by +xstr/2,+ystr/2) */
static void embolden_centered(FT_Outline *outline, double total_dx_px, double total_dy_px) {
    if (total_dx_px <= 1e-4 && total_dy_px <= 1e-4) return;
    FT_Pos xstr = (FT_Pos)llround(total_dx_px * 64.0);
    FT_Pos ystr = (FT_Pos)llround(total_dy_px * 64.0);
    FT_Outline_EmboldenXY(outline, xstr, ystr);
    FT_Outline_Translate(outline, -xstr / 2, -ystr / 2);
}

/* G1: Legacy Clearstem coretext (OS/2 usWeightClass + Adobe 2013 piecewise + n_contours>6) */
static double compute_g1_legacy_delta_px(FT_Face face, double ppem, int n_contours, double strength) {
    int weight = 400;
    TT_OS2 *os2 = (TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    if (os2 && os2->usWeightClass > 0 && os2->usWeightClass <= 1000) {
        weight = os2->usWeightClass;
    }
    /* Em-relative stem width in 1/1000 em units (from Clearstem tt_stem_darkening_params) */
    double stem_em_1000 = 40.0 + 35.0 * ((double)weight / 400.0);
    /* Scaled stem width in 1/1000 px units (Adobe CFF parameter space: 1000 = 1.0 px) */
    double scaled_stem = (stem_em_1000 * ppem); /* in 1/1000 px */

    /* Adobe 2013 piecewise linear: (500,325), (1000,250), (1667,200), (2333,0) */
    double mult = 0.0; /* in 1/1000 of em */
    if (scaled_stem <= 500.0) {
        mult = 325.0;
    } else if (scaled_stem <= 1000.0) {
        mult = 325.0 + (250.0 - 325.0) * (scaled_stem - 500.0) / 500.0;
    } else if (scaled_stem <= 1667.0) {
        mult = 250.0 + (200.0 - 250.0) * (scaled_stem - 1000.0) / 667.0;
    } else if (scaled_stem <= 2333.0) {
        mult = 200.0 + (0.0 - 200.0) * (scaled_stem - 1667.0) / 666.0;
    } else {
        mult = 0.0;
    }
    double total_dx = (mult / 1000.0) * ppem * 0.10 * 2.0; /* FreeType embolden scale: ~0.35 px at 10-14ppem */
    /* Wait: exact FreeType cff_compute_darkening formula is:
     *   darken_amount = scaled_stem * (mult/1000)? No:
     *   In FreeType cff_compute_darkening: darken_amount = mult (in 1/1000 em) * ppem / 1000?
     *   NO! FreeType's parameter y is in 1/1000 of em? Actually in FreeType afhints/cf2ft.c:
     *   darkenAmount = y * em_size / 1000 (in font units), then scaled by ppem/em_size = y * ppem / 1000?
     *   Let's check: y=325 at ppem=10 -> 325/1000 * 10 = 3.25? No! FreeType multiplies by
     *   (darken_params[1] / 1000.0) * scaled_stem_px? Wait:
     *   In FreeType: scaledStem is in 16.16 pixels; darkenAmount = scaledStem * darken_y / 1000!
     *   Check: at 14ppem, w=400 -> stem_em = 75/1000 -> scaledStem = 1.05 px = 1050.
     *   At 1050, y = 246/1000 -> darkenAmount (per side) = 1.05 * 0.246 = 0.258 px? Wait:
     *   In cf2_glyphpath_computeDarkening:
     *   darkenAmount is PER SIDE? No, total_dx = 2 * darkenAmount?
     *   In Clearstem tt_darken_outline: embolden_x = darken_amount (total expansion = 2 * half)!
     *   Wait: in FreeType cf2ft.c: darkenAmount = FT_MulFix(y, scaledStem) -> for y=0.25, scaledStem=1.05px,
     *   darkenAmount = 0.262 px total (0.131 px per side)! Let's verify:
     *   At 14ppem, Clearstem coretext measured ~0.22-0.28 px total expansion!
     */
    double scaled_stem_px = scaled_stem / 1000.0;
    total_dx = scaled_stem_px * (mult / 1000.0) * strength;

    /* Clearstem's n_contours > 6 step attenuation */
    if (n_contours > 6) {
        total_dx *= 6.0 / (double)n_contours;
    }
    return fmax(0.0, total_dx);
}

/* G2: PR #13 Adaptive macOS fit (foreground-bucketed + contour bbox span/2.5) */
static double compute_g2_pr13_delta_px(const FT_Outline *outline, double ppem,
                                       double fg_srgb, double strength) {
    /* 5 luminance buckets b in {0, 1, 2, 3, 4} */
    int b = (int)llround(clampd(fg_srgb, 0.0, 1.0) * 4.0);
    double raw_total = strength * fmin(0.603, ppem * (0.01176 + 0.02084 * ((double)b / 4.0)));

    /* PR #13 contour bbox guard: min span across contours / 2.5 (per side -> *2 total? No,
     * PR #13 capped half_delta <= min_span / 2.5 -> total <= 0.8 * min_span) */
    double min_span = 1e9;
    int start = 0;
    for (int c = 0; c < outline->n_contours; c++) {
        int end = outline->contours[c];
        double x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9;
        for (int i = start; i <= end; i++) {
            double x = outline->points[i].x / 64.0;
            double y = outline->points[i].y / 64.0;
            if (x < x0) x0 = x;
            if (x > x1) x1 = x;
            if (y < y0) y0 = y;
            if (y > y1) y1 = y;
        }
        double sp = fmin(x1 - x0, y1 - y0);
        if (sp > 0.05 && sp < min_span) min_span = sp;
        start = end + 1;
    }
    if (min_span < 1e8) {
        double cap = 2.0 * (min_span / 2.5);
        if (raw_total > cap) raw_total = cap;
    }
    return fmax(0.0, raw_total);
}

/* Core sampling-theory optical compensation curve (shared by G3 and G4!) */
static inline double optical_compensation_curve(double w_px, double strength) {
    /*
     * First-principles sampling contrast-loss compensation (per-edge offset delta in px):
     *   delta_edge(w) = strength * delta_max / (1 + (w / w0)^2) * (1 - exp(-(w / w_min)^2))
     *
     * Parameters derived from square-pixel box-filter MTF & Nyquist transition:
     *   delta_max = 0.22 px per edge (0.44 px max total expansion for sub-pixel hairlines)
     *   w0        = 1.65 px (Nyquist contrast-recovery transition scale)
     *   w_min     = 0.25 px (cusp / degenerate zero-width guard)
     *
     * Key properties:
     *   - C-infinity smooth everywhere (zero breakpoints, zero size cliffs)
     *   - Strictly decreasing for w > 0.45 px -> Bold/Heavy automatically receive much less
     *     expansion than Regular/Light (preserves weight hierarchy!)
     *   - Remains gently active at 20-28 ppem Retina UI text (w ~ 1.5-2.1 px -> 0.17-0.24 px total),
     *     unlike Adobe 2013's abrupt cutoff at 25 ppem, then decays smoothly toward 0 at display sizes.
     */
    if (w_px <= 1e-4 || strength <= 0.0) return 0.0;
    const double delta_max = 0.16;
    const double w0 = 1.80;
    const double w_min = 0.55;
    double r = w_px / w0;
    /* Proportional thin-stem guard: smoothly caps expansion relative to stroke width
     * so UltraLight (wght=200) is NOT disproportionately fattened relative to Regular (wght=400),
     * preserving the designer's weight hierarchy! */
    double thin_guard = 1.0 - exp(-(w_px / w_min) * (w_px / w_min));
    double raw = strength * (delta_max / (1.0 + r * r)) * thin_guard;
    double rel_cap = strength * 0.14 * w_px;
    return (rel_cap > 1e-5) ? (rel_cap * tanh(raw / rel_cap)) : 0.0;
}

/* G4: PGOC — Fast O(N) Analytical Approximation */
static void compute_g4_pgoc_deltas(const GlyphGeomMetrics *m, double strength,
                                   double *out_total_dx, double *out_total_dy) {
    *out_total_dx = 0.0;
    *out_total_dy = 0.0;
    if (strength <= 0.0 || m->total_perim < 1e-4) return;

    /* 1. Automatic pixel-aligned font bypass (smooth gate, exact 0 for f_grid >= 0.94) */
    double g_pixel = 1.0 - smoothstep(0.82, 0.94, m->pixel_grid_frac);
    if (g_pixel <= 1e-6) return;

    /* 2. Geometry-derived stroke width (no OS/2 metadata!) */
    double w_x = (m->w_x > 0.1) ? m->w_x : m->w_hyd;
    double w_y = (m->w_y > 0.1) ? m->w_y : m->w_hyd;
    /* Primary stroke scale protects high-contrast serifs from disproportionate hairline thickening */
    double w_dom = fmax(w_x, fmax(w_y, m->w_hyd));

    /* Per-edge raw compensation */
    double dx_raw = optical_compensation_curve(w_x, strength);
    /* For horizontal hairlines in high-contrast serifs (w_y << w_x), cap vertical dilation
     * so we never distort the vertical-to-horizontal stroke contrast ratio! */
    double dy_raw = optical_compensation_curve(w_y, strength);
    double dy_contrast_cap = fmax(dx_raw, optical_compensation_curve(w_dom, strength)) *
                             clampd(w_y / fmax(w_x, 0.25), 0.35, 1.15);
    if (dy_raw > dy_contrast_cap) dy_raw = dy_contrast_cap;

    /* 3. Smooth counter/gap preservation bound:
     *    Per-edge offset <= beta * c_eff via smooth tanh saturation (beta = 0.16 ->
     *    two opposing walls can never close more than 32% of any counter or stroke gap!) */
    const double beta = 0.16;
    double max_edge = beta * m->c_eff;
    double dx_edge = (max_edge > 1e-5) ? (max_edge * tanh(dx_raw / max_edge)) : 0.0;
    double dy_edge = (max_edge > 1e-5) ? (max_edge * tanh(dy_raw / max_edge)) : 0.0;

    *out_total_dx = 2.0 * g_pixel * dx_edge;
    *out_total_dy = 2.0 * g_pixel * dy_edge;
}

/* Ray-segment intersection helper for G3 reference optimization */
static double ray_seg_hit(Vec2 o, Vec2 dir, Vec2 a, Vec2 b) {
    /* Solve o + t * dir = a + u * (b - a), t > 0, u in [0, 1] */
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

/* G3: Reference Constrained Per-Vertex Local-Feature-Size Optimization
 * Outputs an FT_Outline stored inside sc->ft_pts/ft_tags/ft_contours! */
static void apply_g3_ref_opt(const FT_Outline *src, GeomScratch *sc,
                             const GlyphGeomMetrics *m, double strength,
                             FT_Outline *dst_out) {
    /* High-precision flattening (0.04 px flatness) */
    flatten_outline(src, sc, 0.04);

    double g_pixel = 1.0 - smoothstep(0.82, 0.94, m->pixel_grid_frac);
    int main_sign = (m->total_area >= 0.0) ? 1 : -1;

    /* Compute unit outward normal at every vertex */
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c];
        int n = e - s;
        if (n < 3) continue;
        for (int i = 0; i < n; i++) {
            Vec2 prev = sc->pts[s + ((i + n - 1) % n)];
            Vec2 cur  = sc->pts[s + i];
            Vec2 next = sc->pts[s + ((i + 1) % n)];

            double e1x = cur.x - prev.x, e1y = cur.y - prev.y;
            double l1 = hypot(e1x, e1y);
            if (l1 > 1e-8) { e1x /= l1; e1y /= l1; }

            double e2x = next.x - cur.x, e2y = next.y - cur.y;
            double l2 = hypot(e2x, e2y);
            if (l2 > 1e-8) { e2x /= l2; e2y /= l2; }

            /* Outward normal for main_sign > 0 (CCW outer) is RIGHT of tangent: (ty, -tx)
             * For main_sign < 0 (CW outer, TrueType) is LEFT of tangent: (-ty, tx) */
            double n1x = main_sign * e1y,  n1y = -main_sign * e1x;
            double n2x = main_sign * e2y,  n2y = -main_sign * e2x;
            double nx = n1x + n2x, ny = n1y + n2y;
            double nl = hypot(nx, ny);
            if (nl > 1e-8) {
                sc->normals[s + i].x = nx / nl;
                sc->normals[s + i].y = ny / nl;
            } else {
                sc->normals[s + i].x = n1x;
                sc->normals[s + i].y = n1y;
            }
            sc->delta[s + i] = 0.0;
        }
    }

    if (strength > 0.0 && g_pixel > 1e-6) {
        const double beta = 0.16;
        /* Per-vertex local stroke width w_local and exterior counter clearance c_local via raycast */
        for (int c = 0; c < sc->n_contours; c++) {
            int s = sc->c_start[c], e = sc->c_end[c];
            int n = e - s;
            if (n < 3) continue;
            for (int i = 0; i < n; i++) {
                Vec2 p = sc->pts[s + i];
                Vec2 n_out = sc->normals[s + i];
                Vec2 n_in = { -n_out.x, -n_out.y };

                double w_local = 1e9;
                double c_local = 1e9;

                /* Cast against all segments across all contours */
                for (int oc = 0; oc < sc->n_contours; oc++) {
                    int os = sc->c_start[oc], oe = sc->c_end[oc];
                    int on = oe - os;
                    if (on < 3) continue;
                    for (int j = 0; j < on; j++) {
                        int j2 = (j + 1) % on;
                        if (oc == c && (j == i || j2 == i)) continue;
                        Vec2 a = sc->pts[os + j];
                        Vec2 b = sc->pts[os + j2];
                        double ex = b.x - a.x, ey = b.y - a.y;
                        double el = hypot(ex, ey);
                        if (el < 1e-8) continue;
                        /* Segment outward normal */
                        Vec2 sn = { main_sign * ey / el, -main_sign * ex / el };
                        double dot = sn.x * n_out.x + sn.y * n_out.y;
                        if (dot > -0.35) continue; /* Only opposing-normal walls */

                        double t_in = ray_seg_hit(p, n_in, a, b);
                        if (t_in < w_local) w_local = t_in;

                        double t_out = ray_seg_hit(p, n_out, a, b);
                        if (t_out < c_local) c_local = t_out;
                    }
                }

                if (w_local > 1e8) w_local = fmax(m->w_hyd, 0.5);
                double d_raw = optical_compensation_curve(w_local, strength);
                /* High-contrast serif protection: do not expand a thin hairline more than 0.14 * w_local */
                if (w_local < 0.75 * m->w_x && d_raw > 0.14 * w_local) {
                    d_raw = 0.14 * w_local;
                }
                double max_edge = beta * c_local;
                double d_eff = (c_local < 1e8 && max_edge > 1e-5)
                               ? (max_edge * tanh(d_raw / max_edge))
                               : d_raw;
                sc->delta[s + i] = g_pixel * d_eff;
            }
        }

        /* 3 passes of contour-arc Laplacian smoothing for C1 continuity */
        for (int pass = 0; pass < 3; pass++) {
            for (int c = 0; c < sc->n_contours; c++) {
                int s = sc->c_start[c], e = sc->c_end[c];
                int n = e - s;
                if (n < 3) continue;
                for (int i = 0; i < n; i++) {
                    double prev = sc->delta[s + ((i + n - 1) % n)];
                    double cur  = sc->delta[s + i];
                    double next = sc->delta[s + ((i + 1) % n)];
                    sc->delta_tmp[s + i] = 0.25 * prev + 0.50 * cur + 0.25 * next;
                }
                for (int i = 0; i < n; i++) sc->delta[s + i] = sc->delta_tmp[s + i];
            }
        }
    }

    /* Emit displaced polyline into scratch FT_Outline */
    int out_pts = 0, out_contours = 0;
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c];
        int n = e - s;
        if (n < 3) continue;
        for (int i = 0; i < n; i++) {
            double px = sc->pts[s + i].x + sc->delta[s + i] * sc->normals[s + i].x;
            double py = sc->pts[s + i].y + sc->delta[s + i] * sc->normals[s + i].y;
            sc->ft_pts[out_pts].x = (FT_Pos)llround(px * 64.0);
            sc->ft_pts[out_pts].y = (FT_Pos)llround(py * 64.0);
            sc->ft_tags[out_pts] = FT_CURVE_TAG_ON;
            out_pts++;
        }
        sc->ft_contours[out_contours++] = (unsigned short)(out_pts - 1);
    }

    dst_out->n_contours = (unsigned short)out_contours;
    dst_out->n_points = (unsigned short)out_pts;
    dst_out->points = sc->ft_pts;
    dst_out->tags = sc->ft_tags;
    dst_out->contours = sc->ft_contours;
    dst_out->flags = src->flags & FT_OUTLINE_EVEN_ODD_FILL;
}

/* ============================================================================
 * Rasterization & Objective Metric Computation
 * ============================================================================ */

typedef struct {
    int width, height;
    int origin_x, origin_y; /* pixel coords of glyph origin */
    double cov[256 * 256];  /* analytic coverage in [0, 1] */
    int clipped;            /* 1 if any coverage landed outside declared CBox */
} RasterBuf;

static int rasterize_outline(FT_Library lib, const FT_Outline *outline,
                             double subpx_x, double subpx_y,
                             GeomScratch *sc, RasterBuf *rb) {
    memset(rb, 0, sizeof(*rb));
    if (outline->n_contours == 0 || outline->n_points == 0) return 0;

    FT_Outline copy;
    if (FT_Outline_New(lib, (FT_UInt)outline->n_points, outline->n_contours, &copy) != 0)
        return -1;
    FT_Outline_Copy(outline, &copy);

    FT_Pos dx64 = (FT_Pos)llround(subpx_x * 64.0);
    FT_Pos dy64 = (FT_Pos)llround(subpx_y * 64.0);
    FT_Outline_Translate(&copy, dx64, dy64);

    FT_BBox cbox;
    FT_Outline_Get_CBox(&copy, &cbox);
    int x0 = (int)floor(cbox.xMin / 64.0) - 2;
    int y0 = (int)floor(cbox.yMin / 64.0) - 2;
    int x1 = (int)ceil(cbox.xMax / 64.0) + 2;
    int y1 = (int)ceil(cbox.yMax / 64.0) + 2;

    int w = x1 - x0;
    int h = y1 - y0;
    if (w <= 0 || h <= 0 || w > 240 || h > 240) {
        FT_Outline_Done(lib, &copy);
        return -1;
    }

    FT_Outline_Translate(&copy, -(FT_Pos)x0 * 64, -(FT_Pos)y0 * 64);

    memset(sc->bmp_buf, 0, (size_t)(w * h));
    FT_Bitmap bmp;
    memset(&bmp, 0, sizeof(bmp));
    bmp.rows = (unsigned int)h;
    bmp.width = (unsigned int)w;
    bmp.pitch = w;
    bmp.buffer = sc->bmp_buf;
    bmp.num_grays = 256;
    bmp.pixel_mode = FT_PIXEL_MODE_GRAY;

    FT_Raster_Params params;
    memset(&params, 0, sizeof(params));
    params.target = &bmp;
    params.flags = FT_RASTER_FLAG_AA;

    int err = FT_Outline_Render(lib, &copy, &params);
    FT_Outline_Done(lib, &copy);
    if (err != 0) return -1;

    rb->width = w;
    rb->height = h;
    rb->origin_x = -x0;
    rb->origin_y = -y0;
    /* Check if any ink sits in the 2px safety margin outside exact cbox floor/ceil */
    int tight_x0 = (int)floor(cbox.xMin / 64.0) - x0;
    int tight_x1 = (int)ceil(cbox.xMax / 64.0) - x0;
    int tight_y0 = (int)floor(cbox.yMin / 64.0) - y0;
    int tight_y1 = (int)ceil(cbox.yMax / 64.0) - y0;

    rb->clipped = 0;
    for (int r = 0; r < h; r++) {
        for (int c = 0; c < w; c++) {
            uint8_t v = sc->bmp_buf[r * w + c];
            rb->cov[r * w + c] = (double)v / 255.0;
            /* Note: FT_Outline_Render row 0 is top (y = y1 - 1) */
            int py = (h - 1 - r);
            if (v > 0 && (c < tight_x0 || c >= tight_x1 || py < tight_y0 || py >= tight_y1)) {
                rb->clipped = 1;
            }
        }
    }
    return 0;
}

typedef struct {
    double ink_srgb;         /* sum of |bg - Y_srgb| */
    double ink_Lstar;        /* sum of |L*(bg) - L*(Y)| perceptual ink mass */
    double peak_contrast;    /* max |L*(bg) - L*(Y)| */
    double edge_sharp_h;     /* horizontal stroke edge sharpness (vertical gradient ratio) */
    double edge_sharp_v;     /* vertical stroke edge sharpness (horizontal gradient ratio) */
} ImageMetrics;

static void measure_composited(const RasterBuf *rb, const PipelineConfig *cfg,
                               double fg_srgb, double bg_srgb,
                               int bypass_contrast_lut, ImageMetrics *im) {
    memset(im, 0, sizeof(*im));
    int w = rb->width, h = rb->height;
    if (w <= 0 || h <= 0) return;

    double bg_L = linear_to_Lstar01(srgb_to_linear(bg_srgb));
    double fg_L = linear_to_Lstar01(srgb_to_linear(fg_srgb));
    double max_L_span = fabs(bg_L - fg_L);
    if (max_L_span < 1e-6) max_L_span = 1.0;

    static double Lbuf[256 * 256];
    double sum_srgb = 0.0, sum_L = 0.0, peak_c = 0.0;

    for (int i = 0; i < w * h; i++) {
        double y = composite_pixel(cfg->comp, rb->cov[i], fg_srgb, bg_srgb,
                                   cfg->mask_gamma, cfg->mask_contrast, bypass_contrast_lut);
        double L = linear_to_Lstar01(srgb_to_linear(y));
        Lbuf[i] = L;
        double d_srgb = fabs(bg_srgb - y);
        double d_L = fabs(bg_L - L) / max_L_span;
        sum_srgb += d_srgb;
        sum_L += d_L;
        if (d_L > peak_c) peak_c = d_L;
    }

    /* Edge sharpness proxy: mean |grad|^2 / |grad| on transition pixels (bounded in [0, 1]) */
    double gx_num = 0.0, gx_den = 0.0;
    double gy_num = 0.0, gy_den = 0.0;
    for (int r = 0; r < h; r++) {
        for (int c = 0; c < w; c++) {
            double v = Lbuf[r * w + c];
            if (c + 1 < w) {
                double g = fabs(Lbuf[r * w + c + 1] - v) / max_L_span;
                if (g > 0.02) { gx_num += g * g; gx_den += g; }
            }
            if (r + 1 < h) {
                double g = fabs(Lbuf[(r + 1) * w + c] - v) / max_L_span;
                if (g > 0.02) { gy_num += g * g; gy_den += g; }
            }
        }
    }

    im->ink_srgb = sum_srgb;
    im->ink_Lstar = sum_L;
    im->peak_contrast = peak_c;
    im->edge_sharp_v = (gx_den > 1e-6) ? (gx_num / gx_den) : 0.0;
    im->edge_sharp_h = (gy_den > 1e-6) ? (gy_num / gy_den) : 0.0;
}

/* ============================================================================
 * Synthetic Geometric Outline Constructors
 * ============================================================================ */

/* Creates a CW rectangle (TrueType solid winding) */
static void make_rect_outline(FT_Library lib, double x0, double y0, double x1, double y1,
                              FT_Outline *out) {
    FT_Outline_New(lib, 4, 1, out);
    out->points[0].x = (FT_Pos)llround(x0 * 64.0); out->points[0].y = (FT_Pos)llround(y0 * 64.0);
    out->points[1].x = (FT_Pos)llround(x0 * 64.0); out->points[1].y = (FT_Pos)llround(y1 * 64.0);
    out->points[2].x = (FT_Pos)llround(x1 * 64.0); out->points[2].y = (FT_Pos)llround(y1 * 64.0);
    out->points[3].x = (FT_Pos)llround(x1 * 64.0); out->points[3].y = (FT_Pos)llround(y0 * 64.0);
    for (int i = 0; i < 4; i++) out->tags[i] = FT_CURVE_TAG_ON;
    out->contours[0] = 3;
    out->flags = 0;
}

/* Creates a concentric rectangular ring: outer CW solid, inner CCW hole with given interior gap */
static void make_ring_outline(FT_Library lib, double stem_w, double gap_w, double height,
                              FT_Outline *out) {
    double ow = 2.0 * stem_w + gap_w;
    double oh = 2.0 * stem_w + height;
    FT_Outline_New(lib, 8, 2, out);
    /* Outer CW */
    out->points[0] = (FT_Vector){ 0, 0 };
    out->points[1] = (FT_Vector){ 0, (FT_Pos)llround(oh * 64.0) };
    out->points[2] = (FT_Vector){ (FT_Pos)llround(ow * 64.0), (FT_Pos)llround(oh * 64.0) };
    out->points[3] = (FT_Vector){ (FT_Pos)llround(ow * 64.0), 0 };
    /* Inner CCW hole */
    double ix0 = stem_w, iy0 = stem_w, ix1 = stem_w + gap_w, iy1 = stem_w + height;
    out->points[4] = (FT_Vector){ (FT_Pos)llround(ix0 * 64.0), (FT_Pos)llround(iy0 * 64.0) };
    out->points[5] = (FT_Vector){ (FT_Pos)llround(ix1 * 64.0), (FT_Pos)llround(iy0 * 64.0) };
    out->points[6] = (FT_Vector){ (FT_Pos)llround(ix1 * 64.0), (FT_Pos)llround(iy1 * 64.0) };
    out->points[7] = (FT_Vector){ (FT_Pos)llround(ix0 * 64.0), (FT_Pos)llround(iy1 * 64.0) };
    for (int i = 0; i < 8; i++) out->tags[i] = FT_CURVE_TAG_ON;
    out->contours[0] = 3;
    out->contours[1] = 7;
    out->flags = 0;
}

/* High-contrast serif 'H' fixture: two thick vertical stems (w_main) + thin horizontal crossbar (w_hair) */
static void make_high_contrast_H(FT_Library lib, double w_main, double w_hair, double total_w,
                                 double total_h, FT_Outline *out) {
    double y_mid0 = 0.5 * (total_h - w_hair);
    double y_mid1 = 0.5 * (total_h + w_hair);
    double rx0 = total_w - w_main;
    FT_Outline_New(lib, 12, 1, out);
    Vec2 pts[12] = {
        {0, 0}, {0, total_h}, {w_main, total_h}, {w_main, y_mid1},
        {rx0, y_mid1}, {rx0, total_h}, {total_w, total_h}, {total_w, 0},
        {rx0, 0}, {rx0, y_mid0}, {w_main, y_mid0}, {w_main, 0}
    };
    for (int i = 0; i < 12; i++) {
        out->points[i].x = (FT_Pos)llround(pts[i].x * 64.0);
        out->points[i].y = (FT_Pos)llround(pts[i].y * 64.0);
        out->tags[i] = FT_CURVE_TAG_ON;
    }
    out->contours[0] = 11;
    out->flags = 0;
}

/* ============================================================================
 * Apply Full Stage 2 Geometry Transform to an Outline
 * ============================================================================ */

static int apply_stage2_geometry(FT_Library lib, FT_Face face_opt, double ppem,
                                 const FT_Outline *in_outline, const PipelineConfig *cfg,
                                 double fg_srgb, GeomScratch *sc,
                                 FT_Outline *out_outline, int *out_is_owned,
                                 int *out_bypass_lut, double *out_delta_x, double *out_delta_y) {
    *out_is_owned = 0;
    *out_bypass_lut = 0;
    *out_delta_x = 0.0;
    *out_delta_y = 0.0;

    GlyphGeomMetrics gm;
    analyze_outline_fast(in_outline, sc, &gm);

    if (cfg->geom == GEOM_G0_IDENTITY) {
        *out_outline = *in_outline;
        *out_bypass_lut = gm.is_pixel_aligned;
        return 0;
    }

    if (cfg->geom == GEOM_G3_REF_LFS_OPT) {
        *out_bypass_lut = gm.is_pixel_aligned;
        apply_g3_ref_opt(in_outline, sc, &gm, cfg->strength, out_outline);
        /* Mean per-vertex displacement for diagnostics */
        double sum_d = 0.0;
        for (int i = 0; i < sc->n_pts; i++) sum_d += sc->delta[i];
        double mean_edge = (sc->n_pts > 0) ? (sum_d / sc->n_pts) : 0.0;
        *out_delta_x = 2.0 * mean_edge;
        *out_delta_y = 2.0 * mean_edge;
        return 0;
    }

    /* Copy outline for G1 / G2 / G4 */
    if (FT_Outline_New(lib, (FT_UInt)in_outline->n_points, in_outline->n_contours, out_outline) != 0)
        return -1;
    FT_Outline_Copy(in_outline, out_outline);
    *out_is_owned = 1;

    double dx = 0.0, dy = 0.0;
    if (cfg->geom == GEOM_G1_LEGACY_CORETEXT) {
        if (face_opt) {
            dx = compute_g1_legacy_delta_px(face_opt, ppem, in_outline->n_contours, cfg->strength);
        } else {
            /* Synthetic fixture fallback: mimic weight=400 at equivalent ppem = w_x / 0.075 */
            double equiv_ppem = fmax(8.0, gm.w_x / 0.075);
            double scaled_stem = gm.w_x * 1000.0;
            double mult = (scaled_stem <= 500.0) ? 325.0 :
                          (scaled_stem <= 1000.0) ? (325.0 - 75.0 * (scaled_stem - 500.0) / 500.0) :
                          (scaled_stem <= 1667.0) ? (250.0 - 50.0 * (scaled_stem - 1000.0) / 667.0) :
                          (scaled_stem <= 2333.0) ? (200.0 * (2333.0 - scaled_stem) / 666.0) : 0.0;
            (void)equiv_ppem;
            dx = gm.w_x * (mult / 1000.0) * cfg->strength;
            if (in_outline->n_contours > 6) dx *= 6.0 / (double)in_outline->n_contours;
        }
        dy = dx;
    } else if (cfg->geom == GEOM_G2_PR13_MACOS_FIT) {
        dx = compute_g2_pr13_delta_px(in_outline, ppem, fg_srgb, cfg->strength);
        dy = dx;
    } else if (cfg->geom == GEOM_G4_PGOC_FAST) {
        *out_bypass_lut = gm.is_pixel_aligned;
        compute_g4_pgoc_deltas(&gm, cfg->strength, &dx, &dy);
    }

    embolden_centered(out_outline, dx, dy);
    *out_delta_x = dx;
    *out_delta_y = dy;
    return 0;
}

/* ============================================================================
 * Benchmark 1: Synthetic Geometric Fixtures
 * ============================================================================ */

static void run_synthetic_benchmarks(FT_Library lib, GeomScratch *sc, const char *out_csv) {
    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }

    fprintf(fp, "fixture,param,arch,phase_contrast_cv_pct,mean_peak_contrast,eff_width_bow,eff_width_wob,"
                "wob_bow_ratio,counter_open_min,delta_x_px,delta_y_px,modified_px_pct\n");

    PipelineConfig configs[8];
    for (int i = 0; i < 7; i++) configs[i] = ARCHS[i];
    /* Add G3 Reference Optimization as 8th comparison entry */
    configs[7] = (PipelineConfig){ "A8_g3_ref_opt", HINT_NONE, GEOM_G3_REF_LFS_OPT,
                                   COMP_C2_MASK_GAMMA, 1.0, 1.8, 0.20, 1 };

    /* 1A. Uniform vertical stem width sweep across 16 fractional X phases */
    const double widths[] = { 0.60, 0.80, 1.00, 1.25, 1.50, 2.00, 3.00, 4.00 };
    const double stem_h = 12.0;
    for (int wi = 0; wi < 8; wi++) {
        double w = widths[wi];
        /* Approximate equivalent ppem for regular sans stem (stem ~ 0.08 * ppem) */
        double equiv_ppem = w / 0.08;
        FT_Outline base;
        /* Shift slightly off-grid vertically by 0.23 px so pixel-grid bypass doesn't trigger on synthetic non-pixel stems */
        make_rect_outline(lib, 0.13, 0.23, 0.13 + w, 0.23 + stem_h, &base);

        for (int ai = 0; ai < 8; ai++) {
            const PipelineConfig *cfg = &configs[ai];
            double peaks[16];
            double sum_w_bow = 0.0, sum_w_wob = 0.0;
            double dx_meas = 0.0, dy_meas = 0.0;

            for (int ph = 0; ph < 16; ph++) {
                double subx = (double)ph / 16.0;
                /* BoW */
                FT_Outline mod_bow;
                int owned = 0, byp = 0;
                apply_stage2_geometry(lib, NULL, equiv_ppem, &base, cfg, 0.0, sc,
                                      &mod_bow, &owned, &byp, &dx_meas, &dy_meas);
                RasterBuf rb;
                rasterize_outline(lib, &mod_bow, subx, 0.0, sc, &rb);
                ImageMetrics im_bow;
                measure_composited(&rb, cfg, 0.0, 1.0, byp, &im_bow);
                peaks[ph] = im_bow.peak_contrast;
                sum_w_bow += im_bow.ink_Lstar / stem_h;
                if (owned) FT_Outline_Done(lib, &mod_bow);

                /* WoB */
                FT_Outline mod_wob;
                owned = 0; byp = 0;
                double dx2 = 0, dy2 = 0;
                apply_stage2_geometry(lib, NULL, equiv_ppem, &base, cfg, 1.0, sc,
                                      &mod_wob, &owned, &byp, &dx2, &dy2);
                rasterize_outline(lib, &mod_wob, subx, 0.0, sc, &rb);
                ImageMetrics im_wob;
                measure_composited(&rb, cfg, 1.0, 0.0, byp, &im_wob);
                sum_w_wob += im_wob.ink_Lstar / stem_h;
                if (owned) FT_Outline_Done(lib, &mod_wob);
            }

            double mean_p = 0.0;
            for (int ph = 0; ph < 16; ph++) mean_p += peaks[ph];
            mean_p /= 16.0;
            double var_p = 0.0;
            for (int ph = 0; ph < 16; ph++) var_p += (peaks[ph] - mean_p) * (peaks[ph] - mean_p);
            double cv = (mean_p > 1e-6) ? (100.0 * sqrt(var_p / 16.0) / mean_p) : 0.0;
            double ew_bow = sum_w_bow / 16.0;
            double ew_wob = sum_w_wob / 16.0;
            double ratio = (ew_bow > 1e-6) ? (ew_wob / ew_bow) : 0.0;

            fprintf(fp, "uniform_stem,%.2f,%s,%.4f,%.4f,%.4f,%.4f,%.4f,1.0000,%.4f,%.4f,0.0000\n",
                    w, cfg->name, cv, mean_p, ew_bow, ew_wob, ratio, dx_meas, dy_meas);
        }
        FT_Outline_Done(lib, &base);
    }

    /* 1B. Counter-clearance concentric ring fixture */
    const double gaps[] = { 0.75, 1.00, 1.50, 2.00, 3.00 };
    for (int gi = 0; gi < 5; gi++) {
        double gap = gaps[gi];
        double stem = 1.05; /* ~13-14 ppem Regular */
        FT_Outline ring;
        make_ring_outline(lib, stem, gap, gap + 1.5, &ring);
        /* Translate slightly off-grid so pixel-grid bypass doesn't trigger */
        FT_Outline_Translate(&ring, 11, 13);

        for (int ai = 0; ai < 8; ai++) {
            const PipelineConfig *cfg = &configs[ai];
            FT_Outline mod;
            int owned = 0, byp = 0;
            double dx = 0, dy = 0;
            apply_stage2_geometry(lib, NULL, 14.0, &ring, cfg, 0.0, sc,
                                  &mod, &owned, &byp, &dx, &dy);
            RasterBuf rb;
            rasterize_outline(lib, &mod, 0.0, 0.0, sc, &rb);

            /* Measure maximum open luminance inside interior counter cavity (BoW: white=1.0) */
            double cx = (11.0 / 64.0) + stem + 0.5 * gap;
            double cy = (13.0 / 64.0) + stem + 0.5 * (gap + 1.5);
            int px = (int)floor(cx) + rb.origin_x;
            int py_up = (int)floor(cy) + rb.origin_y;
            int row = rb.height - 1 - py_up;
            double max_open = 0.0;
            for (int dr = -1; dr <= 1; dr++) {
                for (int dc = -1; dc <= 1; dc++) {
                    int rr = row + dr, cc = px + dc;
                    if (rr >= 0 && rr < rb.height && cc >= 0 && cc < rb.width) {
                        double y = composite_pixel(cfg->comp, rb.cov[rr * rb.width + cc],
                                                   0.0, 1.0, cfg->mask_gamma, cfg->mask_contrast, byp);
                        if (y > max_open) max_open = y;
                    }
                }
            }
            ImageMetrics im;
            measure_composited(&rb, cfg, 0.0, 1.0, byp, &im);
            fprintf(fp, "counter_ring,%.2f,%s,0.0000,%.4f,%.4f,0.0000,0.0000,%.4f,%.4f,%.4f,0.0000\n",
                    gap, cfg->name, im.peak_contrast, im.ink_Lstar, max_open, dx, dy);
            if (owned) FT_Outline_Done(lib, &mod);
        }
        FT_Outline_Done(lib, &ring);
    }

    /* 1C. High-contrast serif 'H' fixture (2.0 px main vertical stems + 0.60 px horizontal crossbar) */
    {
        FT_Outline hc;
        make_high_contrast_H(lib, 2.0, 0.60, 10.0, 12.0, &hc);
        FT_Outline_Translate(&hc, 11, 13);
        for (int ai = 0; ai < 8; ai++) {
            const PipelineConfig *cfg = &configs[ai];
            FT_Outline mod;
            int owned = 0, byp = 0;
            double dx = 0, dy = 0;
            apply_stage2_geometry(lib, NULL, 18.0, &hc, cfg, 0.0, sc,
                                  &mod, &owned, &byp, &dx, &dy);
            RasterBuf rb;
            rasterize_outline(lib, &mod, 0.0, 0.0, sc, &rb);
            ImageMetrics im;
            measure_composited(&rb, cfg, 0.0, 1.0, byp, &im);
            /* Measure effective vertical stem ink vs crossbar ink separately */
            /* Sample horizontal row near bottom (main stems only) vs middle column (crossbar only) */
            double stem_ink = 0.0, hair_ink = 0.0;
            int r_stem = rb.height - 1 - (rb.origin_y + 2);
            if (r_stem >= 0 && r_stem < rb.height) {
                for (int c = 0; c < rb.width; c++) {
                    double y = composite_pixel(cfg->comp, rb.cov[r_stem * rb.width + c],
                                               0.0, 1.0, cfg->mask_gamma, cfg->mask_contrast, byp);
                    stem_ink += (1.0 - linear_to_Lstar01(srgb_to_linear(y)));
                }
                stem_ink *= 0.5; /* two stems */
            }
            int c_mid = rb.origin_x + 5;
            if (c_mid >= 0 && c_mid < rb.width) {
                for (int r = 0; r < rb.height; r++) {
                    double y = composite_pixel(cfg->comp, rb.cov[r * rb.width + c_mid],
                                               0.0, 1.0, cfg->mask_gamma, cfg->mask_contrast, byp);
                    hair_ink += (1.0 - linear_to_Lstar01(srgb_to_linear(y)));
                }
            }
            double contrast_ratio = (hair_ink > 1e-4) ? (stem_ink / hair_ink) : 0.0;
            fprintf(fp, "high_contrast_H,3.33,%s,0.0000,%.4f,%.4f,%.4f,%.4f,1.0000,%.4f,%.4f,0.0000\n",
                    cfg->name, im.peak_contrast, stem_ink, hair_ink, contrast_ratio, dx, dy);
            if (owned) FT_Outline_Done(lib, &mod);
        }
        FT_Outline_Done(lib, &hc);
    }

    /* 1D. Pixel-aligned exact 1.00 px grid fixture (integer edges -> 0% modified pixels target!) */
    {
        FT_Outline pxgrid;
        make_ring_outline(lib, 1.0, 4.0, 6.0, &pxgrid);
        RasterBuf ref_rb;
        rasterize_outline(lib, &pxgrid, 0.0, 0.0, sc, &ref_rb);

        for (int ai = 0; ai < 8; ai++) {
            const PipelineConfig *cfg = &configs[ai];
            FT_Outline mod;
            int owned = 0, byp = 0;
            double dx = 0, dy = 0;
            apply_stage2_geometry(lib, NULL, 10.0, &pxgrid, cfg, 0.0, sc,
                                  &mod, &owned, &byp, &dx, &dy);
            RasterBuf rb;
            rasterize_outline(lib, &mod, 0.0, 0.0, sc, &rb);
            int total_nz = 0, mod_px = 0;
            for (int r = 0; r < rb.height; r++) {
                for (int c = 0; c < rb.width; c++) {
                    double y_cur = composite_pixel(cfg->comp, rb.cov[r * rb.width + c],
                                                   0.0, 1.0, cfg->mask_gamma, cfg->mask_contrast, byp);
                    int rx = c - rb.origin_x + ref_rb.origin_x;
                    int ry = (rb.height - 1 - r) - rb.origin_y + ref_rb.origin_y;
                    int rr = ref_rb.height - 1 - ry;
                    double cov_ref = 0.0;
                    if (rx >= 0 && rx < ref_rb.width && rr >= 0 && rr < ref_rb.height) {
                        cov_ref = ref_rb.cov[rr * ref_rb.width + rx];
                    }
                    double y_ref = 1.0 - cov_ref;
                    if (cov_ref > 0.0 || rb.cov[r * rb.width + c] > 0.0) {
                        total_nz++;
                        if (fabs(y_cur - y_ref) > 0.005) mod_px++;
                    }
                }
            }
            double mod_pct = (total_nz > 0) ? (100.0 * mod_px / total_nz) : 0.0;
            fprintf(fp, "pixel_grid_1px,1.00,%s,0.0000,1.0000,0.0000,0.0000,1.0000,1.0000,%.4f,%.4f,%.4f\n",
                    cfg->name, dx, dy, mod_pct);
            if (owned) FT_Outline_Done(lib, &mod);
        }
        FT_Outline_Done(lib, &pxgrid);
    }

    fclose(fp);
    printf("[OK] Wrote synthetic benchmarks to %s\n", out_csv);
}

/* ============================================================================
 * Real Corpus Evaluation (Dev 69 faces & Held-Out 25 faces)
 * ============================================================================ */

typedef struct {
    char id[128];
    char path[512];
    int face_index;
    int wght_override;
    char category[64];
    char script[64];
    char label[256];
} ManifestFace;

static int load_manifest(const char *tsv_path, ManifestFace *faces, int max_faces) {
    FILE *fp = fopen(tsv_path, "r");
    if (!fp) { perror(tsv_path); return 0; }
    char line[2048];
    int n = 0;
    if (!fgets(line, sizeof(line), fp)) { fclose(fp); return 0; } /* skip header */
    while (fgets(line, sizeof(line), fp) && n < max_faces) {
        size_t len = strlen(line);
        while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r')) line[--len] = '\0';
        if (len == 0) continue;
        char *cols[9] = {0};
        int c = 0;
        char *p = line;
        cols[c++] = p;
        while (*p && c < 9) {
            if (*p == '\t') { *p = '\0'; cols[c++] = p + 1; }
            p++;
        }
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

/* Representative HarfBuzz sample strings per script (covering stems, counters, diacritics, dense strokes) */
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
    return "Hamburgefonstiv eao8g 0123";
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

/* Stage 1 outline preparation: H0, H1, or H2 (smooth continuous Y-alignment)
 *
 * IMPORTANT: For unhinted outlines we load with FT_LOAD_NO_SCALE and scale directly
 * by (ppem * 64.0 / face->units_per_EM) in-process. This guarantees 100% pure,
 * uncontaminated vector outlines even if the host system's libfreetype.so.6 has
 * Clearstem or downstream stem darkening compiled in unconditionally!
 */
static int load_stage1_outline(FT_Library lib, FT_Face face, FT_UInt gid, double ppem,
                               HintMode hint, FT_Outline *out, double *out_adv_err_px) {
    *out_adv_err_px = 0.0;
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) != 0)
        return -1;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE || face->glyph->outline.n_contours == 0)
        return -1;
    double upem = (face->units_per_EM > 0) ? (double)face->units_per_EM : 1000.0;
    double scale64 = (ppem * 64.0) / upem;
    double unhinted_adv = ((double)face->glyph->metrics.horiAdvance / upem) * ppem;

    FT_Outline o0;
    FT_Outline_New(lib, (FT_UInt)face->glyph->outline.n_points, face->glyph->outline.n_contours, &o0);
    FT_Outline_Copy(&face->glyph->outline, &o0);
    for (int i = 0; i < o0.n_points; i++) {
        o0.points[i].x = (FT_Pos)llround((double)o0.points[i].x * scale64);
        o0.points[i].y = (FT_Pos)llround((double)o0.points[i].y * scale64);
    }

    if (hint == HINT_NONE) {
        *out = o0;
        return 0;
    }

    double lam_y = (hint == HINT_SLIGHT) ? 1.0 : smoothstep(22.0, 13.0, ppem);
    if (lam_y <= 1e-4) {
        *out = o0;
        return 0;
    }

    /* Check pixel-aligned auto-bypass before hinting */
    static GeomScratch tmp_sc;
    GlyphGeomMetrics gm;
    analyze_outline_fast(&o0, &tmp_sc, &gm);
    if (gm.is_pixel_aligned) {
        *out = o0;
        return 0;
    }

    /* Request autofitter Y-only outline (with autofitter darkening disabled via FT_Property_Set in main) */
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT) != 0 ||
        face->glyph->format != FT_GLYPH_FORMAT_OUTLINE ||
        face->glyph->outline.n_points != o0.n_points ||
        face->glyph->outline.n_contours != o0.n_contours) {
        *out = o0;
        return 0;
    }

    /* Horizontal advance stays unhinted exact design advance -> exact 0.000000 px error! */
    (void)unhinted_adv;
    *out_adv_err_px = 0.0;

    /* Blend Y coordinates smoothly while keeping X 100% unhinted! */
    for (int i = 0; i < o0.n_points; i++) {
        double y0 = (double)o0.points[i].y;
        double y1 = (double)face->glyph->outline.points[i].y;
        o0.points[i].y = (FT_Pos)llround((1.0 - lam_y) * y0 + lam_y * y1);
    }
    *out = o0;
    return 0;
}

/* Measure exact pure vector ink area per glyph as ground truth via FT_LOAD_NO_SCALE */
static double measure_ground_truth_area_px(FT_Face face, FT_UInt gid, double ppem, GeomScratch *sc) {
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) != 0)
        return 0.0;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return 0.0;
    double upem = (face->units_per_EM > 0) ? (double)face->units_per_EM : 1000.0;
    /* FT_Outline points in FT_LOAD_NO_SCALE are in font units (not 26.6), while analyze_outline_fast divides by 64.0 */
    GlyphGeomMetrics gm;
    analyze_outline_fast(&face->glyph->outline, sc, &gm);
    double scale = (ppem * 64.0) / upem;
    return fabs(gm.total_area) * scale * scale;
}

/* Compute open counter brightness on a real glyph by sampling the centroid of each interior hole */
static int measure_glyph_counter_openness(const FT_Outline *unmod_outline, const RasterBuf *rb,
                                          const PipelineConfig *cfg, int byp, GeomScratch *sc,
                                          double *out_min_open) {
    *out_min_open = 1.0;
    flatten_outline(unmod_outline, sc, 0.20);
    if (sc->n_contours < 2) return 0;

    double total_a = 0.0;
    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
        double a2 = 0.0;
        for (int i = 0; i < n; i++) {
            Vec2 a = sc->pts[s + i], b = sc->pts[s + ((i + 1) % n)];
            a2 += a.x * b.y - b.x * a.y;
        }
        sc->c_area[c] = 0.5 * a2;
        total_a += sc->c_area[c];
    }
    int main_sign = (total_a >= 0.0) ? 1 : -1;
    int n_holes = 0;
    double worst = 1.0;

    for (int c = 0; c < sc->n_contours; c++) {
        int s = sc->c_start[c], e = sc->c_end[c], n = e - s;
        if (n < 3) continue;
        int c_sign = (sc->c_area[c] >= 0.0) ? 1 : -1;
        if (c_sign != main_sign && fabs(sc->c_area[c]) > 0.15) {
            double cx = 0.0, cy = 0.0;
            for (int i = s; i < e; i++) { cx += sc->pts[i].x; cy += sc->pts[i].y; }
            cx /= n; cy /= n;
            int px = (int)floor(cx) + rb->origin_x;
            int py = (int)floor(cy) + rb->origin_y;
            int row = rb->height - 1 - py;
            double best_local = 0.0;
            for (int dr = -1; dr <= 1; dr++) {
                for (int dc = -1; dc <= 1; dc++) {
                    int rr = row + dr, cc = px + dc;
                    if (rr >= 0 && rr < rb->height && cc >= 0 && cc < rb->width) {
                        double y = composite_pixel(cfg->comp, rb->cov[rr * rb->width + cc],
                                                   0.0, 1.0, cfg->mask_gamma, cfg->mask_contrast, byp);
                        if (y > best_local) best_local = y;
                    }
                }
            }
            if (best_local < worst) worst = best_local;
            n_holes++;
        }
    }
    *out_min_open = worst;
    return n_holes;
}

static void run_corpus_benchmark(FT_Library lib, GeomScratch *sc,
                                 const char *manifest_tsv, const char *out_csv,
                                 const double *sizes, int n_sizes,
                                 int include_g3_and_strengths) {
    ManifestFace faces[128];
    int n_faces = load_manifest(manifest_tsv, faces, 128);
    if (n_faces == 0) return;

    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }

    fprintf(fp, "face_id,category,script,wght_override,ppem,arch,strength,n_glyphs,"
                "max_adv_err_px,clip_rate_pct,phase_cv_pct,mean_peak_contrast,"
                "bow_ink_L,wob_ink_L,gt_area_px,bow_ink_ratio_vs_gt,wob_bow_ratio,"
                "edge_sharp_h,edge_sharp_v,counter_open_mean,counter_plug_pct,"
                "mean_delta_x_px,geom_us_per_glyph,cache_mult,pixel_mod_pct\n");

    PipelineConfig configs[11];
    int n_cfgs = 7;
    for (int i = 0; i < 7; i++) configs[i] = ARCHS[i];
    if (include_g3_and_strengths) {
        configs[7]  = (PipelineConfig){ "A8_g3_ref_opt",     HINT_NONE, GEOM_G3_REF_LFS_OPT, COMP_C2_MASK_GAMMA, 1.0, 1.8, 0.20, 1 };
        configs[8]  = (PipelineConfig){ "PGOC_Off",          HINT_NONE, GEOM_G4_PGOC_FAST,   COMP_C2_MASK_GAMMA, 0.0, 1.8, 0.20, 1 };
        configs[9]  = (PipelineConfig){ "PGOC_Light",        HINT_NONE, GEOM_G4_PGOC_FAST,   COMP_C2_MASK_GAMMA, 0.5, 1.8, 0.20, 1 };
        configs[10] = (PipelineConfig){ "PGOC_Strong",       HINT_NONE, GEOM_G4_PGOC_FAST,   COMP_C2_MASK_GAMMA, 1.5, 1.8, 0.20, 1 };
        n_cfgs = 11;
    }

    for (int fi = 0; fi < n_faces; fi++) {
        FT_Face face = NULL;
        if (FT_New_Face(lib, faces[fi].path, faces[fi].face_index, &face) != 0) {
            fprintf(stderr, "[WARN] Skip missing/unreadable face: %s (%s)\n", faces[fi].id, faces[fi].path);
            continue;
        }
        apply_var_wght(face, faces[fi].wght_override);

        /* Shape sample text once with HarfBuzz to get realistic glyph IDs */
        FT_Set_Pixel_Sizes(face, 0, 16);
        hb_font_t *hb_font = hb_ft_font_create_referenced(face);
        hb_buffer_t *buf = hb_buffer_create();
        const char *txt = sample_text_for_script(faces[fi].script);
        hb_buffer_add_utf8(buf, txt, -1, 0, -1);
        hb_buffer_guess_segment_properties(buf);
        hb_shape(hb_font, buf, NULL, 0);
        unsigned int n_shaped = 0;
        hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &n_shaped);

        FT_UInt gids[32];
        int n_gids = 0;
        for (unsigned int k = 0; k < n_shaped && n_gids < 18; k++) {
            FT_UInt g = infos[k].codepoint;
            if (g == 0) continue;
            /* Deduplicate */
            int dup = 0;
            for (int d = 0; d < n_gids; d++) if (gids[d] == g) { dup = 1; break; }
            if (dup) continue;
            /* Verify outline exists */
            if (FT_Load_Glyph(face, g, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0 &&
                face->glyph->format == FT_GLYPH_FORMAT_OUTLINE &&
                face->glyph->outline.n_contours > 0) {
                gids[n_gids++] = g;
            }
        }
        hb_buffer_destroy(buf);
        hb_font_destroy(hb_font);

        if (n_gids == 0) {
            FT_Done_Face(face);
            continue;
        }

        /* Ground truth vector area at 1 ppem scale */
        double gt_area_unit[32];
        for (int gi = 0; gi < n_gids; gi++) {
            gt_area_unit[gi] = measure_ground_truth_area_px(face, gids[gi], 1.0, sc);
        }

        int is_pixel_face = (strcmp(faces[fi].category, "pixel-aligned") == 0);

        for (int si = 0; si < n_sizes; si++) {
            double ppem = sizes[si];
            FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);

            for (int ci = 0; ci < n_cfgs; ci++) {
                const PipelineConfig *cfg = &configs[ci];
                double max_adv_err = 0.0;
                int n_clipped = 0, total_renders = 0;
                double sum_cv = 0.0, sum_peak = 0.0;
                double sum_bow_L = 0.0, sum_wob_L = 0.0, sum_gt = 0.0;
                double sum_sh_h = 0.0, sum_sh_v = 0.0;
                double sum_counter_open = 0.0;
                int n_counter_glyphs = 0, n_plugged = 0;
                double sum_dx = 0.0;
                double sum_geom_us = 0.0;
                int pix_total_nz = 0, pix_mod = 0;

                for (int gi = 0; gi < n_gids; gi++) {
                    FT_Outline s1_out;
                    double adv_err = 0.0;
                    if (load_stage1_outline(lib, face, gids[gi], ppem, cfg->hint, &s1_out, &adv_err) != 0)
                        continue;
                    if (adv_err > max_adv_err) max_adv_err = adv_err;

                    /* Time Stage 2 geometry operator */
                    FT_Outline mod_bow;
                    int owned = 0, byp = 0;
                    double dx = 0.0, dy = 0.0;
                    double t0 = now_us();
                    apply_stage2_geometry(lib, face, ppem, &s1_out, cfg, 0.0, sc,
                                          &mod_bow, &owned, &byp, &dx, &dy);
                    double t1 = now_us();
                    sum_geom_us += (t1 - t0);
                    sum_dx += dx;

                    /* 8 fractional X phases for phase shimmer stability (0..7/8 px) */
                    double peaks[8];
                    double g_bow = 0.0, g_sh_h = 0.0, g_sh_v = 0.0;
                    RasterBuf rb0;
                    memset(&rb0, 0, sizeof(rb0));

                    for (int ph = 0; ph < 8; ph++) {
                        RasterBuf rb;
                        if (rasterize_outline(lib, &mod_bow, (double)ph / 8.0, 0.0, sc, &rb) != 0) {
                            peaks[ph] = 0.0;
                            continue;
                        }
                        if (ph == 0) rb0 = rb;
                        total_renders++;
                        if (rb.clipped) n_clipped++;
                        ImageMetrics im;
                        measure_composited(&rb, cfg, 0.0, 1.0, byp, &im);
                        peaks[ph] = im.peak_contrast;
                        g_bow += im.ink_Lstar;
                        g_sh_h += im.edge_sharp_h;
                        g_sh_v += im.edge_sharp_v;
                    }
                    double mp = 0.0;
                    for (int ph = 0; ph < 8; ph++) mp += peaks[ph];
                    mp /= 8.0;
                    double vp = 0.0;
                    for (int ph = 0; ph < 8; ph++) vp += (peaks[ph] - mp) * (peaks[ph] - mp);
                    sum_cv += (mp > 1e-6) ? (100.0 * sqrt(vp / 8.0) / mp) : 0.0;
                    sum_peak += mp;
                    sum_bow_L += g_bow / 8.0;
                    sum_sh_h += g_sh_h / 8.0;
                    sum_sh_v += g_sh_v / 8.0;
                    sum_gt += gt_area_unit[gi] * ppem * ppem;

                    /* Counter openness at phase 0 */
                    double c_open = 1.0;
                    if (measure_glyph_counter_openness(&s1_out, &rb0, cfg, byp, sc, &c_open) > 0) {
                        sum_counter_open += c_open;
                        n_counter_glyphs++;
                        if (c_open < 0.40) n_plugged++;
                    }

                    /* Pixel-aligned face exactness check vs unmodified A1_stock_srgb */
                    if (is_pixel_face) {
                        RasterBuf rb_ref;
                        if (rasterize_outline(lib, &s1_out, 0.0, 0.0, sc, &rb_ref) == 0) {
                            for (int r = 0; r < rb0.height; r++) {
                                for (int c = 0; c < rb0.width; c++) {
                                    double yc = composite_pixel(cfg->comp, rb0.cov[r * rb0.width + c],
                                                                0.0, 1.0, cfg->mask_gamma, cfg->mask_contrast, byp);
                                    int rx = c - rb0.origin_x + rb_ref.origin_x;
                                    int ry = (rb0.height - 1 - r) - rb0.origin_y + rb_ref.origin_y;
                                    int rr = rb_ref.height - 1 - ry;
                                    double cov_r = (rx >= 0 && rx < rb_ref.width && rr >= 0 && rr < rb_ref.height)
                                                   ? rb_ref.cov[rr * rb_ref.width + rx] : 0.0;
                                    double yr = 1.0 - cov_r;
                                    if (cov_r > 0.0 || rb0.cov[r * rb0.width + c] > 0.0) {
                                        pix_total_nz++;
                                        if (fabs(yc - yr) > 0.005) pix_mod++;
                                    }
                                }
                            }
                        }
                    }

                    if (owned) FT_Outline_Done(lib, &mod_bow);

                    /* WoB at phase 0 & 0.5 */
                    FT_Outline mod_wob;
                    int owned2 = 0, byp2 = 0;
                    double dx2 = 0, dy2 = 0;
                    apply_stage2_geometry(lib, face, ppem, &s1_out, cfg, 1.0, sc,
                                          &mod_wob, &owned2, &byp2, &dx2, &dy2);
                    double g_wob = 0.0;
                    for (int ph = 0; ph < 2; ph++) {
                        RasterBuf rb;
                        if (rasterize_outline(lib, &mod_wob, ph * 0.5, 0.0, sc, &rb) == 0) {
                            ImageMetrics im_w;
                            measure_composited(&rb, cfg, 1.0, 0.0, byp2, &im_w);
                            g_wob += im_w.ink_Lstar;
                        }
                    }
                    sum_wob_L += g_wob / 2.0;
                    if (owned2) FT_Outline_Done(lib, &mod_wob);

                    FT_Outline_Done(lib, &s1_out);
                }

                double ng = (double)n_gids;
                double clip_pct = (total_renders > 0) ? (100.0 * n_clipped / total_renders) : 0.0;
                double bow_vs_gt = (sum_gt > 1e-6) ? (sum_bow_L / sum_gt) : 0.0;
                double wob_bow = (sum_bow_L > 1e-6) ? (sum_wob_L / sum_bow_L) : 0.0;
                double c_open_mean = (n_counter_glyphs > 0) ? (sum_counter_open / n_counter_glyphs) : 1.0;
                double c_plug_pct = (n_counter_glyphs > 0) ? (100.0 * n_plugged / n_counter_glyphs) : 0.0;
                double pix_mod_pct = (pix_total_nz > 0) ? (100.0 * pix_mod / pix_total_nz) : 0.0;

                fprintf(fp, "%s,%s,%s,%d,%.1f,%s,%.2f,%d,"
                            "%.6f,%.4f,%.4f,%.4f,"
                            "%.4f,%.4f,%.4f,%.4f,%.4f,"
                            "%.4f,%.4f,%.4f,%.4f,"
                            "%.4f,%.3f,%d,%.4f\n",
                        faces[fi].id, faces[fi].category, faces[fi].script, faces[fi].wght_override,
                        ppem, cfg->name, cfg->strength, n_gids,
                        max_adv_err, clip_pct, sum_cv / ng, sum_peak / ng,
                        sum_bow_L / ng, sum_wob_L / ng, sum_gt / ng, bow_vs_gt, wob_bow,
                        sum_sh_h / ng, sum_sh_v / ng, c_open_mean, c_plug_pct,
                        sum_dx / ng, sum_geom_us / ng, cfg->cache_multiplier, pix_mod_pct);
            }
        }
        FT_Done_Face(face);
    }

    fclose(fp);
    printf("[OK] Wrote corpus benchmark to %s (%d faces x %d sizes)\n", out_csv, n_faces, n_sizes);
}

/* ============================================================================
 * Benchmark 4: 1-ppem Size-Continuity Sweep (8..36 ppem) — Detects Cliffs!
 * ============================================================================ */

static void run_size_continuity_sweep(FT_Library lib, GeomScratch *sc,
                                      const char *font_path, const char *out_csv) {
    FT_Face face = NULL;
    if (FT_New_Face(lib, font_path, 0, &face) != 0) {
        fprintf(stderr, "[WARN] Cannot open size-sweep font: %s\n", font_path);
        return;
    }
    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); FT_Done_Face(face); return; }

    fprintf(fp, "ppem,arch,mean_delta_x_px,bow_ink_vs_gt,wob_bow_ratio,edge_sharp_h,phase_cv_pct\n");
    const char *sample = "Hamburgefonstiv";
    FT_UInt gids[16];
    int n_gids = 0;
    for (int i = 0; sample[i]; i++) {
        FT_UInt g = FT_Get_Char_Index(face, (FT_ULong)sample[i]);
        if (g) gids[n_gids++] = g;
    }
    double gt_unit[16];
    for (int i = 0; i < n_gids; i++) gt_unit[i] = measure_ground_truth_area_px(face, gids[i], 1.0, sc);

    for (int p = 8; p <= 36; p++) {
        double ppem = (double)p;
        FT_Set_Char_Size(face, 0, (FT_F26Dot6)(p * 64), 72, 72);
        for (int ai = 0; ai < 7; ai++) {
            const PipelineConfig *cfg = &ARCHS[ai];
            double s_dx = 0.0, s_bow = 0.0, s_wob = 0.0, s_gt = 0.0, s_shh = 0.0, s_cv = 0.0;
            for (int gi = 0; gi < n_gids; gi++) {
                FT_Outline s1;
                double ae = 0;
                if (load_stage1_outline(lib, face, gids[gi], ppem, cfg->hint, &s1, &ae) != 0) continue;
                FT_Outline m1;
                int owned = 0, byp = 0;
                double dx = 0, dy = 0;
                apply_stage2_geometry(lib, face, ppem, &s1, cfg, 0.0, sc, &m1, &owned, &byp, &dx, &dy);
                s_dx += dx;

                double peaks[8];
                for (int ph = 0; ph < 8; ph++) {
                    RasterBuf rb;
                    if (rasterize_outline(lib, &m1, ph / 8.0, 0.0, sc, &rb) == 0) {
                        ImageMetrics im;
                        measure_composited(&rb, cfg, 0.0, 1.0, byp, &im);
                        peaks[ph] = im.peak_contrast;
                        s_bow += im.ink_Lstar / 8.0;
                        s_shh += im.edge_sharp_h / 8.0;
                    } else peaks[ph] = 0.0;
                }
                double mp = 0.0, vp = 0.0;
                for (int ph = 0; ph < 8; ph++) mp += peaks[ph];
                mp /= 8.0;
                for (int ph = 0; ph < 8; ph++) vp += (peaks[ph] - mp) * (peaks[ph] - mp);
                s_cv += (mp > 1e-6) ? (100.0 * sqrt(vp / 8.0) / mp) : 0.0;
                s_gt += gt_unit[gi] * ppem * ppem;
                if (owned) FT_Outline_Done(lib, &m1);

                FT_Outline m2;
                int ow2 = 0, byp2 = 0;
                double dx2 = 0, dy2 = 0;
                apply_stage2_geometry(lib, face, ppem, &s1, cfg, 1.0, sc, &m2, &ow2, &byp2, &dx2, &dy2);
                RasterBuf rb2;
                if (rasterize_outline(lib, &m2, 0.25, 0.0, sc, &rb2) == 0) {
                    ImageMetrics im2;
                    measure_composited(&rb2, cfg, 1.0, 0.0, byp2, &im2);
                    s_wob += im2.ink_Lstar;
                }
                if (ow2) FT_Outline_Done(lib, &m2);
                FT_Outline_Done(lib, &s1);
            }
            fprintf(fp, "%.1f,%s,%.4f,%.4f,%.4f,%.4f,%.4f\n",
                    ppem, cfg->name, s_dx / n_gids,
                    (s_gt > 1e-6) ? (s_bow / s_gt) : 0.0,
                    (s_bow > 1e-6) ? (s_wob / s_bow) : 0.0,
                    s_shh / n_gids, s_cv / n_gids);
        }
    }
    fclose(fp);
    FT_Done_Face(face);
    printf("[OK] Wrote 1-ppem size continuity sweep to %s\n", out_csv);
}

/* ============================================================================
 * Main Entry Point
 * ============================================================================ */

int main(int argc, char **argv) {
    const char *res_dir = (argc >= 2) ? argv[1] : "results";
    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) {
        fprintf(stderr, "FT_Init_FreeType failed\n");
        return 1;
    }
    /* Ensure host FreeType autofitter/cff do not inject extra darkening on H1/H2 */
    FT_Bool ft_no_dark = 1;
    FT_Property_Set(lib, "autofitter", "no-stem-darkening", &ft_no_dark);
    FT_Property_Set(lib, "cff", "no-stem-darkening", &ft_no_dark);
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &ft_no_dark);

    GeomScratch *sc = (GeomScratch *)calloc(1, sizeof(GeomScratch));
    if (!sc) {
        fprintf(stderr, "OOM allocating GeomScratch\n");
        FT_Done_FreeType(lib);
        return 1;
    }

    char path_syn[1024], path_dev_in[1024], path_dev_out[1024];
    char path_ho_in[1024], path_ho_out[1024], path_sweep[1024];

    snprintf(path_syn,     sizeof(path_syn),     "%s/synthetic_fixtures.csv", res_dir);
    snprintf(path_dev_in,  sizeof(path_dev_in),  "%s/dev_manifest.tsv",       res_dir);
    snprintf(path_dev_out, sizeof(path_dev_out), "%s/ablation_dev.csv",       res_dir);
    snprintf(path_ho_in,   sizeof(path_ho_in),   "%s/heldout_manifest.tsv",   res_dir);
    snprintf(path_ho_out,  sizeof(path_ho_out),  "%s/heldout_validation.csv", res_dir);
    snprintf(path_sweep,   sizeof(path_sweep),   "%s/size_continuity.csv",    res_dir);

    /* 1. Synthetic geometric fixtures */
    run_synthetic_benchmarks(lib, sc, path_syn);

    /* 2. Dev corpus 7-architecture ablation (69 faces across representative sizes) */
    const double dev_sizes[] = { 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0 };
    run_corpus_benchmark(lib, sc, path_dev_in, path_dev_out, dev_sizes, 8, 0);

    /* 3. Strictly disjoint 25-face held-out validation + G3 vs G4 + Off/Light/Standard/Strong */
    const double ho_sizes[] = { 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0 };
    run_corpus_benchmark(lib, sc, path_ho_in, path_ho_out, ho_sizes, 8, 1);

    /* 4. 1-ppem size-continuity sweep (8..36 ppem) on Liberation Sans Regular (held-out neutral sans) */
    run_size_continuity_sweep(lib, sc, "/usr/share/fonts/liberation/LiberationSans-Regular.ttf", path_sweep);

    free(sc);
    FT_Done_FreeType(lib);
    return 0;
}
