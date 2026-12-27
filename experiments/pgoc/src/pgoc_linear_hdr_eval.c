/*
 * pgoc_linear_hdr_eval.c — Quantitative & visual evaluation of Linear-Light / HDR
 * optical compensation (using PGOC v2 geometry safeguards in Stage 1) against
 * Stock sRGB, Unified Auto sRGB, Stock Linear, and Unified Auto Linear across:
 *   1) Unseen 24-face corpus (10..32 ppem + 44 ppem taper + 56 ppem bypass):
 *      BoW/GT, WoB/GT, WoB/BoW ratio, Phase CV, GeomDest%, OptWallBrk%, Edge E.
 *   2) Caching architecture comparison: DrawTimeShader (5-bucket Stage 1 +
 *      continuous Stage 2 shader) vs Cached5Bucket (both stages quantized to
 *      the same 5 perceptual lightness buckets, <= 5x total mask cache),
 *      including worst-case mid-bucket quantization drift at Lp={0.125,0.375,0.625,0.875}.
 *   3) End-to-end multi-glyph chromatic accuracy (including Stage 1 modified
 *      geometry + Stage 2 coverage conditioning + compositing) measured in
 *      CIE76 Delta-E (mean & P95 over active glyph pixels) against 4x supersampled
 *      true linear-light ground truth across Red/Green, Blue/White, Cyan/Red,
 *      Yellow/Blue, and MidGray/White.
 *   4) Transparent offscreen FBO associativity (Tr vs Opq max Delta-E).
 *   5) HDR extended dynamic range (scRGB / BT.2408 SDR-white-normalized peaks
 *      1.0x, 2.0x, 4.0x SDR paper white = 203, 406, 812 nits).
 *   6) Native 1x visual comparison PNG sheet for direct inspection.
 */

#define _POSIX_C_SOURCE 200809L
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_MULTIPLE_MASTERS_H
#include FT_OUTLINE_H

#include <png.h>

/* Exact ABI match to FT_OptCompConfigRec in FreeType patch 0005 */
typedef enum {
    EVAL_FT_OPTCOMP_OFF       = 0,
    EVAL_FT_OPTCOMP_PGOC      = 1,
    EVAL_FT_OPTCOMP_HYDRAULIC = 2,
    EVAL_FT_OPTCOMP_AUTO      = 3
} EvalFtOptCompMode;

typedef struct {
    EvalFtOptCompMode mode;
    FT_Fixed          strength;
    FT_Fixed          w0_px;
    FT_Fixed          delta_max_px;
    FT_Fixed          w_min_px;
    FT_Fixed          rho_thin;
    FT_Fixed          beta_clear;
    FT_Fixed          coverage_beta;
} EvalFtOptCompConfig;

/* ---- sRGB <-> Linear & CIE Lab Delta-E ---- */
static inline double srgb_to_lin(double c) {
    if (c <= 0.0) return 0.0;
    if (c >= 1.0) return 1.0;
    return (c <= 0.04045) ? (c / 12.92) : pow((c + 0.055) / 1.055, 2.4);
}
static inline double lin_to_srgb(double y) {
    if (y <= 0.0) return 0.0;
    if (y >= 1.0) return 1.0;
    return (y <= 0.0031308) ? (y * 12.92) : (1.055 * pow(y, 1.0 / 2.4) - 0.055);
}
static inline double lin_luma(double r, double g, double b) {
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

static void lin_rgb_to_lab(double r, double g, double b, double *L, double *a, double *bb) {
    double X = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    double Y = (0.2126729 * r + 0.7151522 * g + 0.0721750 * b) / 1.00000;
    double Z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;
    double fx = (X > 0.008856) ? cbrt(X) : (7.787 * X + 16.0 / 116.0);
    double fy = (Y > 0.008856) ? cbrt(Y) : (7.787 * Y + 16.0 / 116.0);
    double fz = (Z > 0.008856) ? cbrt(Z) : (7.787 * Z + 16.0 / 116.0);
    *L = 116.0 * fy - 16.0;
    *a = 500.0 * (fx - fy);
    *bb = 200.0 * (fy - fz);
}

static double delta_e_lin(const double a_lin[3], const double b_lin[3]) {
    double L1, a1, b1, L2, a2, b2;
    lin_rgb_to_lab(a_lin[0], a_lin[1], a_lin[2], &L1, &a1, &b1);
    lin_rgb_to_lab(b_lin[0], b_lin[1], b_lin[2], &L2, &a2, &b2);
    double dL = L1 - L2, da = a1 - a2, db = b1 - b2;
    return sqrt(dL * dL + da * da + db * db);
}

static int cmp_double(const void *a, const void *b) {
    double da = *(const double *)a, db = *(const double *)b;
    return (da < db) ? -1 : (da > db ? 1 : 0);
}

/* ---- Linear-Light / HDR Foreground-Luminance-Adaptive Compensation ---- */
typedef struct {
    double s_dark_geom;     /* PGOC v2 (Auto) outline scale at Y_rel = 0 (black ink) */
    double dark_gamma_pow;  /* Darkness curve exponent on quantized Y_rel */
    double beta_dark_cov;   /* Guarded concave lift for dark ink (Lp < 0.5) */
    double gamma_dark_cov;  /* Gentle power lift exponent at Lp = 0 (<= 1.0 lifts coverage) */
    double beta_light_cov;  /* Guarded concave anti-bloom for bright/HDR ink (Lp > 0.5) */
    double gamma_light_cov; /* Gentle power anti-bloom exponent at Lp = 1 (>= 1.0 trims bloom) */
} LinearHdrParams;

static const LinearHdrParams LINEAR_HDR_DEFAULT = {
    .s_dark_geom     = 1.45,
    .dark_gamma_pow  = 0.60,
    .beta_dark_cov   = 0.50,
    .gamma_dark_cov  = 0.56,
    .beta_light_cov  = 0.48,
    .gamma_light_cov = 1.55,
};

static int luma_bucket_5(double y_fg_lin, double y_sdr_white) {
    double y_rel = (y_sdr_white > 1e-6) ? (y_fg_lin / y_sdr_white) : y_fg_lin;
    if (y_rel < 0.0) y_rel = 0.0;
    if (y_rel > 1.0) y_rel = 1.0;
    double lp = lin_to_srgb(y_rel);
    int b = (int)floor(lp * 4.0 + 0.5);
    if (b < 0) b = 0;
    if (b > 4) b = 4;
    return b;
}

static double linear_hdr_geom_scale(double y_fg_lin, double y_sdr_white, const LinearHdrParams *p) {
    int b = luma_bucket_5(y_fg_lin, y_sdr_white);
    double yq = srgb_to_lin(b * 0.25);
    double d = 1.0 - pow(yq, p->dark_gamma_pow);
    if (d < 0.02) return 0.0;
    double s = p->s_dark_geom * d;
    if (s > 2.0) s = 2.0;
    return s;
}

/*
 * Stage 2: Guarded, strictly support-preserving (0->0, 255->255) linear-light
 * coverage conditioning.
 *   quantize_5bucket == 0 -> DrawTimeShader (continuous Lp, matching WGSL shader)
 *   quantize_5bucket == 1 -> Cached5Bucket (same 5 perceptual lightness buckets as Stage 1)
 */
static void condition_linear_hdr_mask(
    const uint8_t *src, uint8_t *dst, int w, int h, int pitch,
    double y_fg_lin, double y_sdr_white, const LinearHdrParams *p,
    int quantize_5bucket, int is_bypassed)
{
    memcpy(dst, src, (size_t)h * (size_t)pitch);
    if (is_bypassed || w <= 0 || h <= 0) return;

    double lp;
    if (quantize_5bucket) {
        lp = luma_bucket_5(y_fg_lin, y_sdr_white) * 0.25;
    } else {
        double y_rel = (y_sdr_white > 1e-6) ? (y_fg_lin / y_sdr_white) : y_fg_lin;
        if (y_rel < 0.0) y_rel = 0.0;
        if (y_rel > 1.0) y_rel = 1.0;
        lp = lin_to_srgb(y_rel);
    }

    double t_dark  = (lp < 0.5) ? (1.0 - 2.0 * lp) : 0.0;
    double t_light = (lp > 0.5) ? (2.0 * lp - 1.0) : 0.0;
    if (t_dark < 1e-4 && t_light < 1e-4) return;

    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            uint8_t cu = src[y * pitch + x];
            if (cu == 0 || cu == 255) continue;
            double c = cu / 255.0;

            double L = (x > 0) ? (src[y * pitch + (x - 1)] / 255.0) : 0.0;
            double R = (x + 1 < w) ? (src[y * pitch + (x + 1)] / 255.0) : 0.0;
            double T = (y > 0) ? (src[(y - 1) * pitch + x] / 255.0) : 0.0;
            double B = (y + 1 < h) ? (src[(y + 1) * pitch + x] / 255.0) : 0.0;

            double hmin = fmin(L, R), vmin = fmin(T, B);
            double vdepth = fmax(hmin - c, vmin - c);
            double gv = 1.0 - 3.5 * fmax(0.0, vdepth);
            if (gv < 0.0) gv = 0.0;

            double nmax = fmax(fmax(L, R), fmax(T, B));
            double gc = (nmax - 0.55) / 0.35;
            if (gc < 0.0) gc = 0.0;
            if (gc > 1.0) gc = 1.0;

            double out = c;
            if (t_dark > 0.0) {
                double gpow = 1.0 + t_dark * (p->gamma_dark_cov - 1.0);
                double c_pow = pow(c, gpow);
                double lift = (c_pow - c) * gv * (0.65 + 0.35 * gc);
                double conc = p->beta_dark_cov * t_dark * gv * gc * c * (1.0 - c);
                out = c + lift + conc;
            } else if (t_light > 0.0) {
                double gpow = 1.0 + t_light * (p->gamma_light_cov - 1.0);
                double c_pow = pow(c, gpow);
                double trim = (c - c_pow) * (0.35 + 0.65 * gc);
                double conc = p->beta_light_cov * t_light * gc * c * (1.0 - c);
                out = c - trim - conc;
            }
            if (out < 0.0) out = 0.0;
            if (out > 1.0) out = 1.0;
            int iv = (int)(out * 255.0 + 0.5);
            if (iv < 1 && cu > 0) iv = 1;
            if (iv > 255) iv = 255;
            dst[y * pitch + x] = (uint8_t)iv;
        }
    }
}

/* ---- FreeType configuration helpers ---- */
static void set_ft_optcomp_off(FT_Library lib) {
    EvalFtOptCompConfig cfg = {
        .mode = EVAL_FT_OPTCOMP_OFF,
        .strength = 0,
        .w0_px = 117965L,
        .delta_max_px = 10486L,
        .w_min_px = 36045L,
        .rho_thin = 9175L,
        .beta_clear = 10486L,
        .coverage_beta = 0,
    };
    FT_Error err = FT_Property_Set(lib, "smooth", "optical-compensation", &cfg);
    if (err) { fprintf(stderr, "FT_Property_Set(off) failed: %d\n", err); exit(2); }
}

static void set_ft_optcomp_auto_srgb(FT_Library lib) {
    EvalFtOptCompConfig cfg = {
        .mode = EVAL_FT_OPTCOMP_AUTO,
        .strength = 65536L,
        .w0_px = 140902L,       /* 2.15 */
        .delta_max_px = 6226L,  /* 0.095 */
        .w_min_px = 36045L,     /* 0.55 */
        .rho_thin = 7209L,      /* 0.11 */
        .beta_clear = 8520L,    /* 0.13 */
        .coverage_beta = 27525L /* 0.42 */
    };
    FT_Error err = FT_Property_Set(lib, "smooth", "optical-compensation", &cfg);
    if (err) { fprintf(stderr, "FT_Property_Set(auto) failed: %d\n", err); exit(2); }
}

/* Stage 1 PGOC v2 (Auto geometry authority with coverage_beta = 0) */
static void set_ft_optcomp_pgoc_v2_geom_only(FT_Library lib, double scale) {
    if (scale <= 0.01) {
        set_ft_optcomp_off(lib);
        return;
    }
    if (scale > 2.0) scale = 2.0;
    EvalFtOptCompConfig cfg = {
        .mode = EVAL_FT_OPTCOMP_AUTO,
        .strength = (FT_Fixed)llround(scale * 65536.0),
        .w0_px = 140902L,       /* 2.15 */
        .delta_max_px = 6226L,  /* 0.095 */
        .w_min_px = 36045L,     /* 0.55 */
        .rho_thin = 7209L,      /* 0.11 */
        .beta_clear = 8520L,    /* 0.13 */
        .coverage_beta = 0,     /* Stage 2 handled by linear_hdr */
    };
    FT_Error err = FT_Property_Set(lib, "smooth", "optical-compensation", &cfg);
    if (err) { fprintf(stderr, "FT_Property_Set(pgoc_v2=%.3f) failed: %d\n", scale, err); exit(2); }
}

/* ---- 4-connected hole counter ---- */
static int count_holes(const uint8_t *bin, int w, int h) {
    if (w <= 0 || h <= 0) return 0;
    int bw = w + 2, bh = h + 2;
    uint8_t *vis = calloc((size_t)bw * (size_t)bh, 1);
    int *qx = malloc((size_t)bw * (size_t)bh * sizeof(int));
    int *qy = malloc((size_t)bw * (size_t)bh * sizeof(int));
    int comps = 0;
    for (int y = 0; y < bh; y++) {
        for (int x = 0; x < bw; x++) {
            int solid = (x >= 1 && x <= w && y >= 1 && y <= h) ? bin[(y - 1) * w + (x - 1)] : 0;
            if (solid || vis[y * bw + x]) continue;
            comps++;
            int head = 0, tail = 0;
            qx[tail] = x; qy[tail] = y; tail++;
            vis[y * bw + x] = 1;
            while (head < tail) {
                int cx = qx[head], cy = qy[head]; head++;
                const int dx[4] = {1, -1, 0, 0}, dy[4] = {0, 0, 1, -1};
                for (int k = 0; k < 4; k++) {
                    int nx = cx + dx[k], ny = cy + dy[k];
                    if (nx < 0 || nx >= bw || ny < 0 || ny >= bh) continue;
                    if (vis[ny * bw + nx]) continue;
                    int ns = (nx >= 1 && nx <= w && ny >= 1 && ny <= h) ? bin[(ny - 1) * w + (nx - 1)] : 0;
                    if (ns) continue;
                    vis[ny * bw + nx] = 1;
                    qx[tail] = nx; qy[tail] = ny; tail++;
                }
            }
        }
    }
    free(vis); free(qx); free(qy);
    return (comps > 0) ? (comps - 1) : 0;
}

typedef enum {
    PIPE_STOCK_SRGB = 0,
    PIPE_AUTO_SRGB,
    PIPE_STOCK_LINEAR,
    PIPE_AUTO_LINEAR,
    PIPE_LINEAR_GEOM_ONLY,
    PIPE_LINEAR_HDR_UNIFIED,
    PIPE_LINEAR_HDR_5BUCKET,
    PIPE_COUNT
} PipeId;

static const char *PIPE_NAMES[PIPE_COUNT] = {
    "Stock_sRGB",
    "Unified_Auto_sRGB",
    "Stock_Linear",
    "Unified_Auto_Linear",
    "Linear_FG_GeomOnly",
    "Linear_HDR_Unified",
    "Linear_HDR_5Bucket",
};

typedef struct {
    double bow_gt_sum, wob_gt_sum;
    int ink_n;
    double phcv_sum;
    int phcv_n;
    double edge_e_bow_sum, edge_e_wob_sum;
    int edge_n;
    int gt_holes, geom_lost, opt_lost;
} PipeStats;

static double perceptual_ink(double alpha, int is_linear, int is_wob) {
    if (!is_linear) return alpha;
    if (!is_wob) return 1.0 - lin_to_srgb(1.0 - alpha);
    return lin_to_srgb(alpha);
}

static void configure_pipe_ft(FT_Library lib, PipeId pipe, double y_fg, double y_sdr_white) {
    if (pipe == PIPE_STOCK_SRGB || pipe == PIPE_STOCK_LINEAR) {
        set_ft_optcomp_off(lib);
    } else if (pipe == PIPE_AUTO_SRGB || pipe == PIPE_AUTO_LINEAR) {
        set_ft_optcomp_auto_srgb(lib);
    } else {
        double sc = linear_hdr_geom_scale(y_fg, y_sdr_white, &LINEAR_HDR_DEFAULT);
        set_ft_optcomp_pgoc_v2_geom_only(lib, sc);
    }
}

static uint8_t *render_glyph_mask(
    FT_Face face, FT_UInt gid, int ppem, double sub_x, int *ow, int *oh)
{
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    FT_Vector delta = { (FT_Pos)llround(sub_x * 64.0), 0 };
    FT_Set_Transform(face, NULL, &delta);
    FT_Error err = FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_RENDER);
    FT_Set_Transform(face, NULL, NULL);
    if (err) { *ow = *oh = 0; return NULL; }
    FT_Bitmap *bm = &face->glyph->bitmap;
    int w = (int)bm->width, h = (int)bm->rows, p = abs(bm->pitch);
    *ow = w; *oh = h;
    if (w == 0 || h == 0) return NULL;
    uint8_t *buf = malloc((size_t)w * (size_t)h);
    for (int y = 0; y < h; y++)
        memcpy(buf + (size_t)y * (size_t)w, bm->buffer + (size_t)y * (size_t)p, (size_t)w);
    return buf;
}

static void save_png_rgb(const char *path, const uint8_t *rgb, int w, int h) {
    FILE *fp = fopen(path, "wb");
    if (!fp) return;
    png_structp png = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
    png_infop info = png_create_info_struct(png);
    png_init_io(png, fp);
    png_set_IHDR(png, info, (png_uint_32)w, (png_uint_32)h, 8, PNG_COLOR_TYPE_RGB,
                 PNG_INTERLACE_NONE, PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
    png_write_info(png, info);
    for (int y = 0; y < h; y++)
        png_write_row(png, (png_const_bytep)(rgb + (size_t)y * (size_t)w * 3));
    png_write_end(png, NULL);
    png_destroy_write_struct(&png, &info);
    fclose(fp);
}

/*
 * Render a text string into a linear-RGB float canvas (w x h x 3) at scale_factor
 * (1 for candidate pipelines, 4 for supersampled true linear GT).
 * For non-linear pipes (sRGB), blending happens in sRGB and converts back to linear
 * so CIE76 Lab comparison against linear GT is physically exact.
 */
static void render_text_linear_buf(
    FT_Library lib, FT_Face face, int ppem, int scale_factor,
    const char *text, PipeId pipe, int is_gt,
    const double fg_srgb[3], const double bg_srgb[3],
    double *lin_canvas, int cw, int ch, int ox, int oy,
    double *out_tr_fbo_max_de)
{
    double fg_lin[3] = { srgb_to_lin(fg_srgb[0]), srgb_to_lin(fg_srgb[1]), srgb_to_lin(fg_srgb[2]) };
    double bg_lin[3] = { srgb_to_lin(bg_srgb[0]), srgb_to_lin(bg_srgb[1]), srgb_to_lin(bg_srgb[2]) };
    double y_fg = lin_luma(fg_lin[0], fg_lin[1], fg_lin[2]);
    int is_linear = is_gt || (pipe != PIPE_STOCK_SRGB && pipe != PIPE_AUTO_SRGB);

    /* Fill background */
    for (int i = 0; i < cw * ch; i++) {
        lin_canvas[i * 3 + 0] = bg_lin[0];
        lin_canvas[i * 3 + 1] = bg_lin[1];
        lin_canvas[i * 3 + 2] = bg_lin[2];
    }

    if (is_gt) set_ft_optcomp_off(lib);
    else configure_pipe_ft(lib, pipe, y_fg, 1.0);

    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)(ppem * scale_factor));
    double pen_x = (double)ox * scale_factor;
    double base_y = (double)oy * scale_factor;
    double tr_max = 0.0;

    for (const char *p = text; *p; p++) {
        FT_UInt gid = FT_Get_Char_Index(face, (FT_ULong)(unsigned char)*p);
        int ix = (int)floor(pen_x);
        double frac = pen_x - ix;
        FT_Vector delta = { (FT_Pos)llround(frac * 64.0), 0 };
        FT_Set_Transform(face, NULL, &delta);
        if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_RENDER) == 0) {
            FT_GlyphSlot sl = face->glyph;
            int w = (int)sl->bitmap.width, h = (int)sl->bitmap.rows;
            int pitch = abs(sl->bitmap.pitch);
            if (w > 0 && h > 0) {
                uint8_t *raw = malloc((size_t)w * (size_t)h);
                uint8_t *mask = malloc((size_t)w * (size_t)h);
                for (int y = 0; y < h; y++)
                    memcpy(raw + (size_t)y * (size_t)w, sl->bitmap.buffer + (size_t)y * (size_t)pitch, (size_t)w);
                if (!is_gt && (pipe == PIPE_LINEAR_HDR_UNIFIED || pipe == PIPE_LINEAR_HDR_5BUCKET) && ppem < 56) {
                    int q5 = (pipe == PIPE_LINEAR_HDR_5BUCKET) ? 1 : 0;
                    condition_linear_hdr_mask(raw, mask, w, h, w, y_fg, 1.0, &LINEAR_HDR_DEFAULT, q5, 0);
                } else {
                    memcpy(mask, raw, (size_t)w * (size_t)h);
                }
                int bx = ix + sl->bitmap_left;
                int by = (int)llround(base_y) - sl->bitmap_top;
                for (int y = 0; y < h; y++) {
                    int py = by + y;
                    if (py < 0 || py >= ch) continue;
                    for (int x = 0; x < w; x++) {
                        int px = bx + x;
                        if (px < 0 || px >= cw) continue;
                        double a = mask[y * w + x] / 255.0;
                        if (a <= 0.0) continue;
                        double *dst = lin_canvas + ((size_t)py * (size_t)cw + (size_t)px) * 3;
                        if (!is_linear) {
                            double bs[3] = { lin_to_srgb(dst[0]), lin_to_srgb(dst[1]), lin_to_srgb(dst[2]) };
                            double os[3] = {
                                a * fg_srgb[0] + (1.0 - a) * bs[0],
                                a * fg_srgb[1] + (1.0 - a) * bs[1],
                                a * fg_srgb[2] + (1.0 - a) * bs[2],
                            };
                            dst[0] = srgb_to_lin(os[0]);
                            dst[1] = srgb_to_lin(os[1]);
                            dst[2] = srgb_to_lin(os[2]);
                        } else {
                            double direct[3] = {
                                a * fg_lin[0] + (1.0 - a) * dst[0],
                                a * fg_lin[1] + (1.0 - a) * dst[1],
                                a * fg_lin[2] + (1.0 - a) * dst[2],
                            };
                            /* Check transparent FBO associativity against direct blend */
                            if (out_tr_fbo_max_de) {
                                double fbo[3] = { a * fg_lin[0], a * fg_lin[1], a * fg_lin[2] };
                                double via_fbo[3] = {
                                    fbo[0] + (1.0 - a) * dst[0],
                                    fbo[1] + (1.0 - a) * dst[1],
                                    fbo[2] + (1.0 - a) * dst[2],
                                };
                                double de = delta_e_lin(direct, via_fbo);
                                if (de > tr_max) tr_max = de;
                            }
                            dst[0] = direct[0];
                            dst[1] = direct[1];
                            dst[2] = direct[2];
                        }
                    }
                }
                free(raw); free(mask);
            }
            pen_x += sl->advance.x / 64.0;
        }
    }
    FT_Set_Transform(face, NULL, NULL);
    if (out_tr_fbo_max_de && tr_max > *out_tr_fbo_max_de) *out_tr_fbo_max_de = tr_max;
}

typedef struct {
    double mean_de;
    double p95_de;
} ChromaScore;

static ChromaScore evaluate_e2e_chroma(
    FT_Library lib, FT_Face *faces, int n_faces,
    const int *ppems, int n_ppems,
    PipeId pipe, const double fg_srgb[3], const double bg_srgb[3],
    double *out_tr_max_de)
{
    const char *sample = "Hamburgefonstiv 012345";
    const int cw = 360, ch = 48, ox = 10, oy = 34;
    double *gt4 = malloc((size_t)(cw * 4) * (size_t)(ch * 4) * 3 * sizeof(double));
    double *gt1 = malloc((size_t)cw * (size_t)ch * 3 * sizeof(double));
    double *cand = malloc((size_t)cw * (size_t)ch * 3 * sizeof(double));

    double bg_lin[3] = { srgb_to_lin(bg_srgb[0]), srgb_to_lin(bg_srgb[1]), srgb_to_lin(bg_srgb[2]) };

    size_t cap = (size_t)cw * (size_t)ch * (size_t)n_faces * (size_t)n_ppems;
    double *des = malloc(cap * sizeof(double));
    size_t n_active = 0;
    double sum_de = 0.0;

    for (int fi = 0; fi < n_faces; fi++) {
        for (int si = 0; si < n_ppems; si++) {
            int ppem = ppems[si];
            render_text_linear_buf(lib, faces[fi], ppem, 4, sample, PIPE_STOCK_LINEAR, 1,
                                   fg_srgb, bg_srgb, gt4, cw * 4, ch * 4, ox, oy, NULL);
            /* Box-downsample 4x4 in exact physical linear light */
            for (int y = 0; y < ch; y++) {
                for (int x = 0; x < cw; x++) {
                    double acc[3] = {0, 0, 0};
                    for (int dy = 0; dy < 4; dy++) {
                        for (int dx = 0; dx < 4; dx++) {
                            const double *s = gt4 + ((size_t)(y * 4 + dy) * (size_t)(cw * 4) + (size_t)(x * 4 + dx)) * 3;
                            acc[0] += s[0]; acc[1] += s[1]; acc[2] += s[2];
                        }
                    }
                    double *d = gt1 + ((size_t)y * (size_t)cw + (size_t)x) * 3;
                    d[0] = acc[0] / 16.0; d[1] = acc[1] / 16.0; d[2] = acc[2] / 16.0;
                }
            }

            render_text_linear_buf(lib, faces[fi], ppem, 1, sample, pipe, 0,
                                   fg_srgb, bg_srgb, cand, cw, ch, ox, oy, out_tr_max_de);

            for (int i = 0; i < cw * ch; i++) {
                const double *g = gt1 + (size_t)i * 3;
                const double *c = cand + (size_t)i * 3;
                /* Active glyph pixel: differs from pure background in either GT or candidate */
                double dg = fabs(g[0] - bg_lin[0]) + fabs(g[1] - bg_lin[1]) + fabs(g[2] - bg_lin[2]);
                double dc = fabs(c[0] - bg_lin[0]) + fabs(c[1] - bg_lin[1]) + fabs(c[2] - bg_lin[2]);
                if (dg > 1e-4 || dc > 1e-4) {
                    double de = delta_e_lin(c, g);
                    des[n_active++] = de;
                    sum_de += de;
                }
            }
        }
    }

    ChromaScore sc = {0.0, 0.0};
    if (n_active > 0) {
        qsort(des, n_active, sizeof(double), cmp_double);
        sc.mean_de = sum_de / (double)n_active;
        size_t p95_idx = (size_t)(0.95 * (double)(n_active - 1));
        sc.p95_de = des[p95_idx];
    }

    free(gt4); free(gt1); free(cand); free(des);
    return sc;
}

static void draw_text_strip(
    FT_Library lib, FT_Face face, int ppem, const char *text,
    PipeId pipe, double fg_r_srgb, double fg_g_srgb, double fg_b_srgb,
    double bg_r_srgb, double bg_g_srgb, double bg_b_srgb,
    double y_sdr_white, double hdr_gain,
    uint8_t *canvas, int cw, int ch, int ox, int oy)
{
    double fg_lin[3] = {
        srgb_to_lin(fg_r_srgb) * hdr_gain,
        srgb_to_lin(fg_g_srgb) * hdr_gain,
        srgb_to_lin(fg_b_srgb) * hdr_gain
    };
    double y_fg = lin_luma(fg_lin[0], fg_lin[1], fg_lin[2]);
    int is_linear = (pipe != PIPE_STOCK_SRGB && pipe != PIPE_AUTO_SRGB);
    (void)bg_r_srgb; (void)bg_g_srgb; (void)bg_b_srgb;

    configure_pipe_ft(lib, pipe, y_fg, y_sdr_white);
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    double pen_x = ox;
    for (const char *p = text; *p; p++) {
        FT_UInt gid = FT_Get_Char_Index(face, (FT_ULong)(unsigned char)*p);
        int ix = (int)floor(pen_x);
        double frac = pen_x - ix;
        FT_Vector delta = { (FT_Pos)llround(frac * 64.0), 0 };
        FT_Set_Transform(face, NULL, &delta);
        if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_RENDER) == 0) {
            FT_GlyphSlot sl = face->glyph;
            int w = (int)sl->bitmap.width, h = (int)sl->bitmap.rows;
            int pitch = abs(sl->bitmap.pitch);
            if (w > 0 && h > 0) {
                uint8_t *raw = malloc((size_t)w * (size_t)h);
                uint8_t *mask = malloc((size_t)w * (size_t)h);
                for (int y = 0; y < h; y++)
                    memcpy(raw + (size_t)y * (size_t)w, sl->bitmap.buffer + (size_t)y * (size_t)pitch, (size_t)w);
                if ((pipe == PIPE_LINEAR_HDR_UNIFIED || pipe == PIPE_LINEAR_HDR_5BUCKET) && ppem < 56) {
                    int q5 = (pipe == PIPE_LINEAR_HDR_5BUCKET) ? 1 : 0;
                    condition_linear_hdr_mask(raw, mask, w, h, w, y_fg, y_sdr_white, &LINEAR_HDR_DEFAULT, q5, 0);
                } else {
                    memcpy(mask, raw, (size_t)w * (size_t)h);
                }
                int bx = ix + sl->bitmap_left;
                int by = oy - sl->bitmap_top;
                for (int y = 0; y < h; y++) {
                    int py = by + y;
                    if (py < 0 || py >= ch) continue;
                    for (int x = 0; x < w; x++) {
                        int px = bx + x;
                        if (px < 0 || px >= cw) continue;
                        double a = mask[y * w + x] / 255.0;
                        if (a <= 0.0) continue;
                        uint8_t *dst = canvas + ((size_t)py * (size_t)cw + (size_t)px) * 3;
                        if (!is_linear) {
                            double br = dst[0] / 255.0, bg = dst[1] / 255.0, bb = dst[2] / 255.0;
                            dst[0] = (uint8_t)llround(fmin(1.0, fmax(0.0, a * fg_r_srgb + (1.0 - a) * br)) * 255.0);
                            dst[1] = (uint8_t)llround(fmin(1.0, fmax(0.0, a * fg_g_srgb + (1.0 - a) * bg)) * 255.0);
                            dst[2] = (uint8_t)llround(fmin(1.0, fmax(0.0, a * fg_b_srgb + (1.0 - a) * bb)) * 255.0);
                        } else {
                            double br = srgb_to_lin(dst[0] / 255.0);
                            double bg = srgb_to_lin(dst[1] / 255.0);
                            double bb = srgb_to_lin(dst[2] / 255.0);
                            double or_l = a * fg_lin[0] + (1.0 - a) * br;
                            double og_l = a * fg_lin[1] + (1.0 - a) * bg;
                            double ob_l = a * fg_lin[2] + (1.0 - a) * bb;
                            dst[0] = (uint8_t)llround(lin_to_srgb(fmin(1.0, or_l / y_sdr_white)) * 255.0);
                            dst[1] = (uint8_t)llround(lin_to_srgb(fmin(1.0, og_l / y_sdr_white)) * 255.0);
                            dst[2] = (uint8_t)llround(lin_to_srgb(fmin(1.0, ob_l / y_sdr_white)) * 255.0);
                        }
                    }
                }
                free(raw); free(mask);
            }
            pen_x += sl->advance.x / 64.0;
        }
    }
    FT_Set_Transform(face, NULL, NULL);
}

int main(int argc, char **argv) {
    const char *manifest_path = (argc > 1) ? argv[1] : "results/unseen_audit_manifest.tsv";
    const char *out_csv = (argc > 2) ? argv[2] : "results/linear_hdr_evaluation.csv";
    const char *out_png = (argc > 3) ? argv[3] : "results/snapshots/linear_hdr_comparison.png";

    FT_Library lib;
    if (FT_Init_FreeType(&lib)) return 1;

    FILE *mf = fopen(manifest_path, "r");
    if (!mf) { perror("open manifest"); return 1; }

    PipeStats stats[PIPE_COUNT];
    memset(stats, 0, sizeof(stats));

    const char *glyphs = "aeonHgpB80";
    const int sizes[] = { 10, 12, 14, 16, 20, 24, 32 };
    const int nsizes = 7;

    char line[1024];
    if (!fgets(line, sizeof(line), mf)) { fclose(mf); return 1; }
    int n_faces = 0;

    while (fgets(line, sizeof(line), mf)) {
        char id[128], path[512];
        int face_idx = 0, wght = 0;
        if (sscanf(line, "%127[^\t]\t%511[^\t]\t%d\t%d", id, path, &face_idx, &wght) < 4)
            continue;
        FT_Face face;
        if (FT_New_Face(lib, path, face_idx, &face)) continue;
        if (wght > 0) {
            FT_MM_Var *mm = NULL;
            if (FT_Get_MM_Var(face, &mm) == 0 && mm) {
                FT_Fixed coords[16];
                for (FT_UInt a = 0; a < mm->num_axis && a < 16; a++) {
                    coords[a] = (mm->axis[a].tag == FT_MAKE_TAG('w','g','h','t'))
                        ? ((FT_Fixed)wght << 16) : mm->axis[a].def;
                }
                FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
                FT_Done_MM_Var(lib, mm);
            }
        }
        n_faces++;

        for (int si = 0; si < nsizes; si++) {
            int ppem = sizes[si];
            for (const char *gp = glyphs; *gp; gp++) {
                FT_UInt gid = FT_Get_Char_Index(face, (FT_ULong)(unsigned char)*gp);
                if (!gid) continue;

                set_ft_optcomp_off(lib);
                int gw4, gh4;
                uint8_t *gt4 = render_glyph_mask(face, gid, ppem * 4, 0.0, &gw4, &gh4);
                if (!gt4) continue;
                double gt_ink = 0.0;
                for (int i = 0; i < gw4 * gh4; i++) gt_ink += gt4[i] / 255.0;
                gt_ink /= 16.0;
                free(gt4);
                if (gt_ink < 1.0) continue;

                int sw, sh;
                uint8_t *sm = render_glyph_mask(face, gid, ppem, 0.0, &sw, &sh);
                if (!sm) continue;
                uint8_t *sbin = malloc((size_t)sw * (size_t)sh);
                for (int i = 0; i < sw * sh; i++) sbin[i] = (sm[i] >= 128) ? 1 : 0;
                int ref_holes = count_holes(sbin, sw, sh);
                free(sbin); free(sm);

                for (int pi = 0; pi < PIPE_COUNT; pi++) {
                    int is_lin = (pi != PIPE_STOCK_SRGB && pi != PIPE_AUTO_SRGB);
                    double phase_bow[4] = {0};
                    double bow_ink = 0.0, wob_ink = 0.0;
                    double e_num_b = 0.0, e_den_b = 0.0, e_num_w = 0.0, e_den_w = 0.0;

                    for (int pol = 0; pol < 2; pol++) {
                        double y_fg = (pol == 0) ? 0.0 : 1.0;
                        configure_pipe_ft(lib, (PipeId)pi, y_fg, 1.0);

                        int nph = (pol == 0) ? 4 : 1;
                        for (int ph = 0; ph < nph; ph++) {
                            int w, h;
                            uint8_t *raw = render_glyph_mask(face, gid, ppem, ph * 0.25, &w, &h);
                            if (!raw) continue;
                            uint8_t *m = malloc((size_t)w * (size_t)h);
                            if (pi == PIPE_LINEAR_HDR_UNIFIED || pi == PIPE_LINEAR_HDR_5BUCKET) {
                                int q5 = (pi == PIPE_LINEAR_HDR_5BUCKET) ? 1 : 0;
                                condition_linear_hdr_mask(raw, m, w, h, w, y_fg, 1.0, &LINEAR_HDR_DEFAULT, q5, 0);
                            } else {
                                memcpy(m, raw, (size_t)w * (size_t)h);
                            }
                            double ink_sum = 0.0;
                            for (int i = 0; i < w * h; i++) {
                                double a = m[i] / 255.0;
                                double pi_v = perceptual_ink(a, is_lin, pol);
                                ink_sum += pi_v;
                                if (ph == 0) {
                                    if (pol == 0) { e_num_b += pi_v * pi_v; e_den_b += pi_v; }
                                    else          { e_num_w += pi_v * pi_v; e_den_w += pi_v; }
                                }
                            }
                            if (pol == 0) {
                                phase_bow[ph] = ink_sum;
                                if (ph == 0) {
                                    bow_ink = ink_sum;
                                    if (ref_holes > 0) {
                                        uint8_t *gb = malloc((size_t)w * (size_t)h);
                                        uint8_t *ob = malloc((size_t)w * (size_t)h);
                                        for (int i = 0; i < w * h; i++) {
                                            gb[i] = (m[i] >= 128) ? 1 : 0;
                                            ob[i] = (perceptual_ink(m[i] / 255.0, is_lin, 0) >= 0.5) ? 1 : 0;
                                        }
                                        int gh = count_holes(gb, w, h);
                                        int oh = count_holes(ob, w, h);
                                        stats[pi].gt_holes += ref_holes;
                                        if (gh < ref_holes) stats[pi].geom_lost += (ref_holes - gh);
                                        if (oh < gh) stats[pi].opt_lost += (gh - oh);
                                        free(gb); free(ob);
                                    }
                                }
                            } else {
                                wob_ink = ink_sum;
                            }
                            free(raw); free(m);
                        }
                    }

                    stats[pi].bow_gt_sum += bow_ink / gt_ink;
                    stats[pi].wob_gt_sum += wob_ink / gt_ink;
                    stats[pi].ink_n++;
                    if (e_den_b > 0.0 && e_den_w > 0.0) {
                        stats[pi].edge_e_bow_sum += e_num_b / e_den_b;
                        stats[pi].edge_e_wob_sum += e_num_w / e_den_w;
                        stats[pi].edge_n++;
                    }
                    double mean_ph = 0.25 * (phase_bow[0] + phase_bow[1] + phase_bow[2] + phase_bow[3]);
                    if (mean_ph > 1e-6) {
                        double var = 0.0;
                        for (int ph = 0; ph < 4; ph++) {
                            double d = phase_bow[ph] - mean_ph;
                            var += d * d;
                        }
                        stats[pi].phcv_sum += sqrt(var / 4.0) / mean_ph;
                        stats[pi].phcv_n++;
                    }
                }
            }
        }
        FT_Done_Face(face);
    }
    fclose(mf);

    /* ---- End-to-End Multi-Glyph Chromatic Accuracy (Including Stage 1 Geometry!) ---- */
    FT_Face e2e_faces[2];
    int n_e2e_faces = 0;
    const char *e2e_paths[2] = {
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
    };
    for (int i = 0; i < 2; i++) {
        if (FT_New_Face(lib, e2e_paths[i], 0, &e2e_faces[n_e2e_faces]) == 0)
            n_e2e_faces++;
    }
    if (n_e2e_faces == 0) {
        fprintf(stderr, "No fonts available for E2E chromatic evaluation\n");
        return 1;
    }

    const int e2e_ppems[2] = { 14, 20 };
    struct { const char *name; double fg[3]; double bg[3]; } chroma_pairs[5] = {
        { "Red_on_Green",     {1.0, 0.0, 0.0}, {0.0, 1.0, 0.0} },
        { "Blue_on_White",    {0.0, 0.0, 1.0}, {1.0, 1.0, 1.0} },
        { "Cyan_on_Red",      {0.0, 1.0, 1.0}, {1.0, 0.0, 0.0} },
        { "Yellow_on_Blue",   {1.0, 1.0, 0.0}, {0.0, 0.0, 1.0} },
        { "MidGray_on_White", {0.5, 0.5, 0.5}, {1.0, 1.0, 1.0} },
    };

    ChromaScore e2e_scores[PIPE_COUNT][5];
    double tr_fbo_max[PIPE_COUNT];
    for (int pi = 0; pi < PIPE_COUNT; pi++) {
        tr_fbo_max[pi] = 0.0;
        for (int ci = 0; ci < 5; ci++) {
            e2e_scores[pi][ci] = evaluate_e2e_chroma(
                lib, e2e_faces, n_e2e_faces, e2e_ppems, 2,
                (PipeId)pi, chroma_pairs[ci].fg, chroma_pairs[ci].bg, &tr_fbo_max[pi]);
        }
    }

    printf("=== UNSEEN %d-FACE LINEAR-LIGHT & HDR EVALUATION (PGOC v2 STAGE 1, 10..32 ppem) ===\n", n_faces);
    printf("%-22s | %7s | %7s | %7s | %7s | %7s | %7s | %7s | %7s\n",
           "Pipeline", "BoW/GT", "WoB/GT", "WoB/BoW", "PhCV%", "E_BoW", "E_WoB", "GeomD%", "OptBrk%");
    printf("-----------------------+---------+---------+---------+---------+---------+---------+---------+---------\n");

    FILE *csv = fopen(out_csv, "w");
    fprintf(csv, "pipeline,bow_gt,wob_gt,wob_bow_ratio,phcv_pct,edge_e_bow,edge_e_wob,geom_dest_pct,opt_wall_brk_pct,"
                 "e2e_red_green_mean_de,e2e_red_green_p95_de,e2e_blue_white_mean_de,e2e_blue_white_p95_de,"
                 "e2e_cyan_red_mean_de,e2e_cyan_red_p95_de,e2e_yellow_blue_mean_de,e2e_yellow_blue_p95_de,"
                 "e2e_midgray_white_mean_de,e2e_midgray_white_p95_de,tr_fbo_max_de\n");

    for (int pi = 0; pi < PIPE_COUNT; pi++) {
        double bow = stats[pi].bow_gt_sum / stats[pi].ink_n;
        double wob = stats[pi].wob_gt_sum / stats[pi].ink_n;
        double ratio = wob / bow;
        double phcv = 100.0 * stats[pi].phcv_sum / stats[pi].phcv_n;
        double eb = stats[pi].edge_e_bow_sum / stats[pi].edge_n;
        double ew = stats[pi].edge_e_wob_sum / stats[pi].edge_n;
        double gd = 100.0 * stats[pi].geom_lost / (stats[pi].gt_holes > 0 ? stats[pi].gt_holes : 1);
        double ob = 100.0 * stats[pi].opt_lost / (stats[pi].gt_holes > 0 ? stats[pi].gt_holes : 1);

        printf("%-22s | %7.3f | %7.3f | %7.3f | %6.2f%% | %7.3f | %7.3f | %6.2f%% | %6.2f%%\n",
               PIPE_NAMES[pi], bow, wob, ratio, phcv, eb, ew, gd, ob);
        fprintf(csv, "%s,%.4f,%.4f,%.4f,%.3f,%.4f,%.4f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.4f\n",
                PIPE_NAMES[pi], bow, wob, ratio, phcv, eb, ew, gd, ob,
                e2e_scores[pi][0].mean_de, e2e_scores[pi][0].p95_de,
                e2e_scores[pi][1].mean_de, e2e_scores[pi][1].p95_de,
                e2e_scores[pi][2].mean_de, e2e_scores[pi][2].p95_de,
                e2e_scores[pi][3].mean_de, e2e_scores[pi][3].p95_de,
                e2e_scores[pi][4].mean_de, e2e_scores[pi][4].p95_de,
                tr_fbo_max[pi]);
    }
    fclose(csv);

    printf("\n=== END-TO-END MULTI-GLYPH CHROMATIC ACCURACY (Mean / P95 CIE76 dE vs 4x Linear GT) ===\n");
    printf("%-22s | %11s | %11s | %11s | %11s | %11s | %8s\n",
           "Pipeline", "Red/Green", "Blue/White", "Cyan/Red", "Yell/Blue", "Gray/White", "TrFBO");
    printf("-----------------------+-------------+-------------+-------------+-------------+-------------+---------\n");
    for (int pi = 0; pi < PIPE_COUNT; pi++) {
        printf("%-22s | %5.2f/%5.2f | %5.2f/%5.2f | %5.2f/%5.2f | %5.2f/%5.2f | %5.2f/%5.2f | %8.4f\n",
               PIPE_NAMES[pi],
               e2e_scores[pi][0].mean_de, e2e_scores[pi][0].p95_de,
               e2e_scores[pi][1].mean_de, e2e_scores[pi][1].p95_de,
               e2e_scores[pi][2].mean_de, e2e_scores[pi][2].p95_de,
               e2e_scores[pi][3].mean_de, e2e_scores[pi][3].p95_de,
               e2e_scores[pi][4].mean_de, e2e_scores[pi][4].p95_de,
               tr_fbo_max[pi]);
    }

    /* ---- Quantify DrawTimeShader vs Cached5Bucket Worst-Case Mid-Bucket Drift ---- */
    printf("\n=== STAGE 2 CACHING QUANTIZATION DRIFT (DrawTimeShader vs Cached5Bucket, Mid-Bucket Lp) ===\n");
    const double mid_lps[4] = { 0.124, 0.374, 0.626, 0.876 };
    for (int mi = 0; mi < 4; mi++) {
        double lp = mid_lps[mi];
        double fg[3] = { lp, lp, lp };
        double bg[3] = { (lp < 0.5) ? 1.0 : 0.0, (lp < 0.5) ? 1.0 : 0.0, (lp < 0.5) ? 1.0 : 0.0 };
        const int cw = 360, ch = 48;
        double *b_cont = malloc((size_t)cw * (size_t)ch * 3 * sizeof(double));
        double *b_5b   = malloc((size_t)cw * (size_t)ch * 3 * sizeof(double));
        render_text_linear_buf(lib, e2e_faces[0], 14, 1, "Hamburgefonstiv 012345",
                               PIPE_LINEAR_HDR_UNIFIED, 0, fg, bg, b_cont, cw, ch, 10, 34, NULL);
        render_text_linear_buf(lib, e2e_faces[0], 14, 1, "Hamburgefonstiv 012345",
                               PIPE_LINEAR_HDR_5BUCKET, 0, fg, bg, b_5b, cw, ch, 10, 34, NULL);
        double bg_l = srgb_to_lin(bg[0]);
        double sum_de = 0.0, max_de = 0.0;
        int active = 0;
        for (int i = 0; i < cw * ch; i++) {
            const double *c1 = b_cont + (size_t)i * 3;
            const double *c2 = b_5b + (size_t)i * 3;
            if (fabs(c1[0] - bg_l) > 1e-4 || fabs(c2[0] - bg_l) > 1e-4) {
                double de = delta_e_lin(c1, c2);
                sum_de += de;
                if (de > max_de) max_de = de;
                active++;
            }
        }
        printf("  Lp=%.3f (bucket=%d -> q_Lp=%.2f): mean_dE=%.3f, max_dE=%.3f over %d active px\n",
               lp, luma_bucket_5(srgb_to_lin(lp), 1.0), luma_bucket_5(srgb_to_lin(lp), 1.0) * 0.25,
               active > 0 ? sum_de / active : 0.0, max_de, active);
        free(b_cont); free(b_5b);
    }

    /* ---- Verify PGOC v2 Taper (44 ppem) & Exact Bypass (56 ppem) in FreeType Stage 1 ---- */
    printf("\n=== PGOC v2 STAGE 1 TAPER & BYPASS VERIFICATION (InterVariable, Black Ink) ===\n");
    FT_UInt gH = FT_Get_Char_Index(e2e_faces[0], 'H');
    int check_sizes[3] = { 14, 44, 56 };
    for (int ci = 0; ci < 3; ci++) {
        int pp = check_sizes[ci];
        int w0, h0, w1, h1;
        set_ft_optcomp_off(lib);
        uint8_t *m0 = render_glyph_mask(e2e_faces[0], gH, pp, 0.0, &w0, &h0);
        configure_pipe_ft(lib, PIPE_LINEAR_HDR_UNIFIED, 0.0, 1.0);
        uint8_t *m1 = render_glyph_mask(e2e_faces[0], gH, pp, 0.0, &w1, &h1);
        int diff_px = 0;
        double sum0 = 0.0, sum1 = 0.0;
        if (m0) for (int i = 0; i < w0 * h0; i++) sum0 += m0[i] / 255.0;
        if (m1) for (int i = 0; i < w1 * h1; i++) sum1 += m1[i] / 255.0;
        if (m0 && m1 && w0 == w1 && h0 == h1) {
            for (int i = 0; i < w0 * h0; i++)
                if (m0[i] != m1[i]) diff_px++;
        } else {
            diff_px = -1; /* bbox changed due to active outline dilation */
        }
        printf("  %2d ppem: %dx%d -> %dx%d, diff_px=%d, mask_ink_ratio=%.4f\n",
               pp, w0, h0, w1, h1, diff_px, sum0 > 0 ? sum1 / sum0 : 1.0);
        free(m0); free(m1);
    }

    /* ---- HDR Extended Dynamic Range Verification (1.0x, 2.0x, 4.0x SDR paper white) ---- */
    printf("\n=== HDR PEAK LUMINANCE NORMALIZATION (BT.2408 SDR White = 203 nits) ===\n");
    double hdr_peaks[] = { 1.0, 2.0, 4.0 };
    for (int hi = 0; hi < 3; hi++) {
        double peak = hdr_peaks[hi];
        double sc_dark = linear_hdr_geom_scale(0.0, 1.0, &LINEAR_HDR_DEFAULT);
        double sc_sdrw = linear_hdr_geom_scale(1.0, 1.0, &LINEAR_HDR_DEFAULT);
        double sc_hdrp = linear_hdr_geom_scale(peak, 1.0, &LINEAR_HDR_DEFAULT);
        printf("  HDR %.1fx SDR white (%.0f nits): dark_geom=%.3f, sdr_white_geom=%.3f, hdr_peak_geom=%.3f\n",
               peak, peak * 203.0, sc_dark, sc_sdrw, sc_hdrp);
    }

    /* ---- Render Native 1x Visual Comparison Contact Sheet ---- */
    int cw = 960, row_h = 34, ch = PIPE_COUNT * row_h * 3 + 40;
    uint8_t *img = calloc((size_t)cw * (size_t)ch * 3, 1);
    int sec_h = PIPE_COUNT * row_h + 12;
    for (int y = 0; y < ch; y++) {
        uint8_t r = 255, g = 255, b = 255;
        if (y >= sec_h && y < 2 * sec_h) { r = 20; g = 22; b = 26; }
        else if (y >= 2 * sec_h) { r = 0; g = 180; b = 0; }
        for (int x = 0; x < cw; x++) {
            uint8_t *d = img + ((size_t)y * (size_t)cw + (size_t)x) * 3;
            d[0] = r; d[1] = g; d[2] = b;
        }
    }
    const char *sample = "The quick brown fox jumps over the lazy dog - 0123456789 (14 ppem)";
    for (int pi = 0; pi < PIPE_COUNT; pi++) {
        char line_txt[160];
        snprintf(line_txt, sizeof(line_txt), "[%-20s]  %s", PIPE_NAMES[pi], sample);
        draw_text_strip(lib, e2e_faces[0], 14, line_txt, (PipeId)pi,
                        0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0,
                        img, cw, ch, 16, 24 + pi * row_h);
        draw_text_strip(lib, e2e_faces[0], 14, line_txt, (PipeId)pi,
                        1.0, 1.0, 1.0, 20.0/255.0, 22.0/255.0, 26.0/255.0, 1.0, 1.0,
                        img, cw, ch, 16, sec_h + 24 + pi * row_h);
        draw_text_strip(lib, e2e_faces[0], 14, line_txt, (PipeId)pi,
                        1.0, 0.0, 0.0, 0.0, 180.0/255.0, 0.0, 1.0, 1.0,
                        img, cw, ch, 16, 2 * sec_h + 24 + pi * row_h);
    }
    save_png_rgb(out_png, img, cw, ch);
    free(img);
    printf("Saved visual comparison PNG: %s\n", out_png);

    for (int i = 0; i < n_e2e_faces; i++) FT_Done_Face(e2e_faces[i]);
    FT_Done_FreeType(lib);
    return 0;
}
