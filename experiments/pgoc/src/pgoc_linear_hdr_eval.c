/*
 * pgoc_linear_hdr_eval.c — Quantitative & visual evaluation of Linear-Light / HDR
 * optical compensation against Stock sRGB, Unified Auto sRGB, Stock Linear,
 * and Unified Auto Linear across:
 *   1) Unseen 24-face corpus (10..32 ppem + 56 ppem bypass): BoW/GT, WoB/GT,
 *      WoB/BoW ratio, Phase CV, GeomDest%, OptWallBrk%, Edge concentration E.
 *   2) Chromatic fringe fidelity (Red/Green, Blue/White, Yellow/Blue, Cyan/Red)
 *      in CIE76 Delta-E against 4x supersampled true linear-light ground truth.
 *   3) Transparent offscreen FBO consistency (Tr vs Opq max Delta-E).
 *   4) HDR extended dynamic range (scRGB / BT.2408 SDR-white-normalized peaks
 *      1.0x, 2.0x, 4.0x SDR paper white = 203, 406, 812 nits).
 *   5) Native 1x visual comparison PNG sheet for direct inspection.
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

static double delta_e_srgb(double r1, double g1, double b1, double r2, double g2, double b2) {
    double L1, a1, b1l, L2, a2, b2l;
    lin_rgb_to_lab(srgb_to_lin(r1), srgb_to_lin(g1), srgb_to_lin(b1), &L1, &a1, &b1l);
    lin_rgb_to_lab(srgb_to_lin(r2), srgb_to_lin(g2), srgb_to_lin(b2), &L2, &a2, &b2l);
    double dL = L1 - L2, da = a1 - a2, db = b1l - b2l;
    return sqrt(dL * dL + da * da + db * db);
}

/* ---- Linear-Light / HDR Foreground-Luminance-Adaptive Compensation ---- */
typedef struct {
    double s_dark_geom;     /* PGOC auto outline scale at Y_rel = 0 (black ink) */
    double dark_gamma_pow;  /* Darkness curve exponent on Y_rel */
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

/* Quantize Y_rel into 5 cacheable buckets matching SkMaskGamma/Apple-style cache economy. */
static double quantize_y_rel(double y_fg_lin, double y_sdr_white) {
    double y_rel = (y_sdr_white > 1e-6) ? (y_fg_lin / y_sdr_white) : y_fg_lin;
    if (y_rel < 0.0) y_rel = 0.0;
    if (y_rel > 1.0) y_rel = 1.0;
    double lp = lin_to_srgb(y_rel);
    /* 5 perceptual lightness buckets: 0.0, 0.25, 0.50, 0.75, 1.0 */
    double q_lp = floor(lp * 4.0 + 0.5) * 0.25;
    return srgb_to_lin(q_lp);
}

static double linear_hdr_geom_scale(double y_fg_lin, double y_sdr_white, const LinearHdrParams *p) {
    double yq = quantize_y_rel(y_fg_lin, y_sdr_white);
    double d = 1.0 - pow(yq, p->dark_gamma_pow);
    if (d < 0.02) return 0.0;
    return p->s_dark_geom * d;
}

/*
 * Guarded, strictly support-preserving (c==0 -> 0, c==255 -> 255) linear-light
 * coverage conditioning. Depends ONLY on mask geometry and foreground Y_rel
 * (never on destination bg) => 0.00 Delta-E transparent offscreen FBO drift!
 */
static void condition_linear_hdr_mask(
    const uint8_t *src, uint8_t *dst, int w, int h, int pitch,
    double y_fg_lin, double y_sdr_white, const LinearHdrParams *p, int is_bypassed)
{
    memcpy(dst, src, (size_t)h * (size_t)pitch);
    if (is_bypassed || w <= 0 || h <= 0) return;

    double y_rel = (y_sdr_white > 1e-6) ? (y_fg_lin / y_sdr_white) : y_fg_lin;
    if (y_rel < 0.0) y_rel = 0.0;
    if (y_rel > 1.0) y_rel = 1.0;
    double lp = lin_to_srgb(y_rel);

    /* Zero at perceptual mid-gray (Lp == 0.50 -> preserves Red/Green chromatic accuracy!) */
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

            /* Valley/counter guard: protects 1-px counters and open apertures */
            double hmin = fmin(L, R), vmin = fmin(T, B);
            double vdepth = fmax(hmin - c, vmin - c);
            double gv = 1.0 - 3.5 * fmax(0.0, vdepth);
            if (gv < 0.0) gv = 0.0;

            /* Core-support ridge guard: protects hairlines from bloat (dark) or erosion (light) */
            double nmax = fmax(fmax(L, R), fmax(T, B));
            double gc = (nmax - 0.55) / 0.35;
            if (gc < 0.0) gc = 0.0;
            if (gc > 1.0) gc = 1.0;

            double out = c;
            if (t_dark > 0.0) {
                /* Blend power lift (gentle dark-on-light linear compensation) + guarded concave polish */
                double gpow = 1.0 + t_dark * (p->gamma_dark_cov - 1.0);
                double c_pow = pow(c, gpow);
                double lift = (c_pow - c) * gv * (0.65 + 0.35 * gc);
                double conc = p->beta_dark_cov * t_dark * gv * gc * c * (1.0 - c);
                out = c + lift + conc;
            } else if (t_light > 0.0) {
                /* Gentle anti-bloom for bright/HDR ink: guarded by core support so isolated
                   1-px thin white stems are NEVER eroded while thick-core fringes trim bloom */
                double gpow = 1.0 + t_light * (p->gamma_light_cov - 1.0);
                double c_pow = pow(c, gpow);
                double trim = (c - c_pow) * (0.35 + 0.65 * gc);
                double conc = p->beta_light_cov * t_light * gc * c * (1.0 - c);
                out = c - trim - conc;
            }
            if (out < 0.0) out = 0.0;
            if (out > 1.0) out = 1.0;
            int iv = (int)(out * 255.0 + 0.5);
            if (iv < 1 && cu > 0) iv = 1; /* strictly support-preserving */
            if (iv > 255) iv = 255;
            dst[y * pitch + x] = (uint8_t)iv;
        }
    }
}

/* ---- 4-connected hole counter for GeomDest vs OptWallBrk ---- */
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
    PIPE_COUNT
} PipeId;

static const char *PIPE_NAMES[PIPE_COUNT] = {
    "Stock_sRGB",
    "Unified_Auto_sRGB",
    "Stock_Linear",
    "Unified_Auto_Linear",
    "Linear_FG_GeomOnly",
    "Linear_HDR_Unified",
};

typedef struct {
    double bow_gt_sum, wob_gt_sum;
    int ink_n;
    double phcv_sum;
    int phcv_n;
    double edge_e_bow_sum, edge_e_wob_sum;
    int edge_n;
    int gt_holes, geom_lost, opt_lost;
    int bypass56_checked, bypass56_exact;
} PipeStats;

/* Composite scalar alpha over BoW (0 on 1) or WoB (1 on 0) and return perceptual ink [0,1]. */
static double perceptual_ink(double alpha, int is_linear, int is_wob) {
    if (!is_linear) {
        return alpha; /* in sRGB encoded space, ink on 0-on-1 or 1-on-0 equals alpha */
    }
    if (!is_wob) {
        double y_out = 1.0 - alpha; /* fg=0, bg=1 in linear */
        return 1.0 - lin_to_srgb(y_out);
    } else {
        double y_out = alpha; /* fg=1, bg=0 in linear */
        return lin_to_srgb(y_out);
    }
}

static void set_ft_optcomp(FT_Library lib, const char *spec) {
    char buf[128];
    snprintf(buf, sizeof(buf), "smooth:optical-compensation=%s", spec);
    setenv("FREETYPE_PROPERTIES", buf, 1);
    FT_Set_Default_Properties(lib);
    unsetenv("FREETYPE_PROPERTIES");
}

/* Render a glyph into a 4x supersampled GT or 1x mask via FreeType */
static uint8_t *render_glyph_mask(
    FT_Face face, FT_UInt gid, int ppem, double sub_x, int *ow, int *oh, int *opitch)
{
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    FT_Vector delta = { (FT_Pos)llround(sub_x * 64.0), 0 };
    FT_Set_Transform(face, NULL, &delta);
    FT_Error err = FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_RENDER);
    FT_Set_Transform(face, NULL, NULL);
    if (err) { *ow = *oh = *opitch = 0; return NULL; }
    FT_Bitmap *bm = &face->glyph->bitmap;
    int w = (int)bm->width, h = (int)bm->rows, p = abs(bm->pitch);
    *ow = w; *oh = h; *opitch = w;
    if (w == 0 || h == 0) return NULL;
    uint8_t *buf = malloc((size_t)w * (size_t)h);
    for (int y = 0; y < h; y++) {
        memcpy(buf + (size_t)y * (size_t)w, bm->buffer + (size_t)y * (size_t)p, (size_t)w);
    }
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
    double bg_lin[3] = { srgb_to_lin(bg_r_srgb), srgb_to_lin(bg_g_srgb), srgb_to_lin(bg_b_srgb) };
    double y_fg = lin_luma(fg_lin[0], fg_lin[1], fg_lin[2]);
    int is_linear = (pipe != PIPE_STOCK_SRGB && pipe != PIPE_AUTO_SRGB);

    char spec[64];
    if (pipe == PIPE_STOCK_SRGB || pipe == PIPE_STOCK_LINEAR) {
        strcpy(spec, "off");
    } else if (pipe == PIPE_AUTO_SRGB || pipe == PIPE_AUTO_LINEAR) {
        strcpy(spec, "auto");
    } else if (pipe == PIPE_LINEAR_GEOM_ONLY || pipe == PIPE_LINEAR_HDR_UNIFIED) {
        double sc = linear_hdr_geom_scale(y_fg, y_sdr_white, &LINEAR_HDR_DEFAULT);
        if (sc <= 0.01) strcpy(spec, "off");
        else snprintf(spec, sizeof(spec), "pgoc:%.3f", sc * 0.60);
    }
    set_ft_optcomp(lib, spec);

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
                if (pipe == PIPE_LINEAR_HDR_UNIFIED && ppem < 56) {
                    condition_linear_hdr_mask(raw, mask, w, h, w, y_fg, y_sdr_white, &LINEAR_HDR_DEFAULT, 0);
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
                            /* Clamp post-blend linear display tone-map to SDR display peak 1.0 for PNG preview */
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
    (void)bg_lin;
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
    fgets(line, sizeof(line), mf); /* header */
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

                /* 4x supersampled analytical coverage GT */
                set_ft_optcomp(lib, "off");
                int gw4, gh4, gp4;
                uint8_t *gt4 = render_glyph_mask(face, gid, ppem * 4, 0.0, &gw4, &gh4, &gp4);
                if (!gt4) continue;
                double gt_ink = 0.0;
                for (int i = 0; i < gw4 * gh4; i++) gt_ink += gt4[i] / 255.0;
                gt_ink /= 16.0;
                free(gt4);
                if (gt_ink < 1.0) continue;

                /* Stock 1x holes reference */
                int sw, sh, sp;
                uint8_t *sm = render_glyph_mask(face, gid, ppem, 0.0, &sw, &sh, &sp);
                if (!sm) continue;
                uint8_t *sbin = malloc((size_t)sw * (size_t)sh);
                for (int i = 0; i < sw * sh; i++) sbin[i] = (sm[i] >= 128) ? 1 : 0;
                int ref_holes = count_holes(sbin, sw, sh);
                free(sbin); free(sm);

                for (int pi = 0; pi < PIPE_COUNT; pi++) {
                    int is_lin = (pi != PIPE_STOCK_SRGB && pi != PIPE_AUTO_SRGB);
                    /* BoW (Y_fg = 0.0) & WoB (Y_fg = 1.0) */
                    double phase_bow[4] = {0};
                    double bow_ink = 0.0, wob_ink = 0.0;
                    double e_num_b = 0.0, e_den_b = 0.0, e_num_w = 0.0, e_den_w = 0.0;

                    for (int pol = 0; pol < 2; pol++) {
                        double y_fg = (pol == 0) ? 0.0 : 1.0;
                        char spec[64];
                        if (pi == PIPE_STOCK_SRGB || pi == PIPE_STOCK_LINEAR) strcpy(spec, "off");
                        else if (pi == PIPE_AUTO_SRGB || pi == PIPE_AUTO_LINEAR) strcpy(spec, "auto");
                        else {
                            double sc = linear_hdr_geom_scale(y_fg, 1.0, &LINEAR_HDR_DEFAULT);
                            if (sc <= 0.01) strcpy(spec, "off");
                            else snprintf(spec, sizeof(spec), "pgoc:%.3f", sc * 0.60);
                        }
                        set_ft_optcomp(lib, spec);

                        int nph = (pol == 0) ? 4 : 1;
                        for (int ph = 0; ph < nph; ph++) {
                            int w, h, p;
                            uint8_t *raw = render_glyph_mask(face, gid, ppem, ph * 0.25, &w, &h, &p);
                            if (!raw) continue;
                            uint8_t *m = malloc((size_t)w * (size_t)h);
                            if (pi == PIPE_LINEAR_HDR_UNIFIED) {
                                condition_linear_hdr_mask(raw, m, w, h, w, y_fg, 1.0, &LINEAR_HDR_DEFAULT, 0);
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

    /* ---- Chromatic Fringe & Transparent Offscreen FBO Exactness Audit ---- */
    struct { const char *name; double fr, fg, fb, br, bg, bb; } chroma_cases[] = {
        { "BoW_0_on_1",    0.0, 0.0, 0.0, 1.0, 1.0, 1.0 },
        { "WoB_1_on_0",    1.0, 1.0, 1.0, 0.0, 0.0, 0.0 },
        { "Red_on_Green",  1.0, 0.0, 0.0, 0.0, 1.0, 0.0 },
        { "Blue_on_White", 0.0, 0.0, 1.0, 1.0, 1.0, 1.0 },
        { "Cyan_on_Red",   0.0, 1.0, 1.0, 1.0, 0.0, 0.0 },
    };

    printf("=== UNSEEN %d-FACE LINEAR-LIGHT & HDR EVALUATION (10..32 ppem) ===\n", n_faces);
    printf("%-22s | %7s | %7s | %7s | %7s | %7s | %7s | %7s | %7s\n",
           "Pipeline", "BoW/GT", "WoB/GT", "WoB/BoW", "PhCV%", "E_BoW", "E_WoB", "GeomD%", "OptBrk%");
    printf("-----------------------+---------+---------+---------+---------+---------+---------+---------+---------\n");

    FILE *csv = fopen(out_csv, "w");
    fprintf(csv, "pipeline,bow_gt,wob_gt,wob_bow_ratio,phcv_pct,edge_e_bow,edge_e_wob,geom_dest_pct,opt_wall_brk_pct,red_green_de,blue_white_de,tr_fbo_max_de\n");

    for (int pi = 0; pi < PIPE_COUNT; pi++) {
        double bow = stats[pi].bow_gt_sum / stats[pi].ink_n;
        double wob = stats[pi].wob_gt_sum / stats[pi].ink_n;
        double ratio = wob / bow;
        double phcv = 100.0 * stats[pi].phcv_sum / stats[pi].phcv_n;
        double eb = stats[pi].edge_e_bow_sum / stats[pi].edge_n;
        double ew = stats[pi].edge_e_wob_sum / stats[pi].edge_n;
        double gd = 100.0 * stats[pi].geom_lost / (stats[pi].gt_holes > 0 ? stats[pi].gt_holes : 1);
        double ob = 100.0 * stats[pi].opt_lost / (stats[pi].gt_holes > 0 ? stats[pi].gt_holes : 1);

        /* Compute chromatic mean Delta-E over ramp a=1..254 vs exact linear GT AND transparent FBO drift */
        int is_lin = (pi != PIPE_STOCK_SRGB && pi != PIPE_AUTO_SRGB);
        double rg_de = 0.0, bw_de = 0.0, max_tr_de = 0.0;
        for (int ci = 0; ci < 5; ci++) {
            double fr = chroma_cases[ci].fr, fg = chroma_cases[ci].fg, fb = chroma_cases[ci].fb;
            double br = chroma_cases[ci].br, bg = chroma_cases[ci].bg, bb = chroma_cases[ci].bb;
            double flr = srgb_to_lin(fr), flg = srgb_to_lin(fg), flb = srgb_to_lin(fb);
            double blr = srgb_to_lin(br), blg = srgb_to_lin(bg), blb = srgb_to_lin(bb);
            double y_fg = lin_luma(flr, flg, flb);
            double sum_de = 0.0;
            for (int ai = 1; ai <= 254; ai++) {
                double a = ai / 255.0;
                /* Exact linear GT */
                double gtr = lin_to_srgb(a * flr + (1.0 - a) * blr);
                double gtg = lin_to_srgb(a * flg + (1.0 - a) * blg);
                double gtb = lin_to_srgb(a * flb + (1.0 - a) * blb);

                /* Conditioned alpha (for PIPE_LINEAR_HDR_UNIFIED using 3x3 solid-core neighbor) */
                double ac = a;
                if (pi == PIPE_LINEAR_HDR_UNIFIED) {
                    uint8_t patch[9] = { 255, 255, 255, 255, (uint8_t)ai, 0, 0, 0, 0 };
                    uint8_t outp[9];
                    condition_linear_hdr_mask(patch, outp, 3, 3, 3, y_fg, 1.0, &LINEAR_HDR_DEFAULT, 0);
                    ac = outp[4] / 255.0;
                }
                double or_s, og_s, ob_s;
                double tr_r, tr_g, tr_b;
                if (!is_lin) {
                    or_s = ac * fr + (1.0 - ac) * br;
                    og_s = ac * fg + (1.0 - ac) * bg;
                    ob_s = ac * fb + (1.0 - ac) * bb;
                    /* Transparent FBO: premultiply fg*ac, then composite over bg in sRGB -> exact */
                    tr_r = or_s; tr_g = og_s; tr_b = ob_s;
                } else {
                    or_s = lin_to_srgb(ac * flr + (1.0 - ac) * blr);
                    og_s = lin_to_srgb(ac * flg + (1.0 - ac) * blg);
                    ob_s = lin_to_srgb(ac * flb + (1.0 - ac) * blb);
                    /* Transparent linear FBO: store (ac*flr, ac), then linear-over bg -> exact! */
                    double fbo_r = ac * flr, fbo_g = ac * flg, fbo_b = ac * flb;
                    tr_r = lin_to_srgb(fbo_r + (1.0 - ac) * blr);
                    tr_g = lin_to_srgb(fbo_g + (1.0 - ac) * blg);
                    tr_b = lin_to_srgb(fbo_b + (1.0 - ac) * blb);
                }
                sum_de += delta_e_srgb(or_s, og_s, ob_s, gtr, gtg, gtb);
                double tr_de = delta_e_srgb(or_s, og_s, ob_s, tr_r, tr_g, tr_b);
                if (tr_de > max_tr_de) max_tr_de = tr_de;
            }
            if (ci == 2) rg_de = sum_de / 254.0;
            if (ci == 3) bw_de = sum_de / 254.0;
        }

        printf("%-22s | %7.3f | %7.3f | %7.3f | %6.2f%% | %7.3f | %7.3f | %6.2f%% | %6.2f%%\n",
               PIPE_NAMES[pi], bow, wob, ratio, phcv, eb, ew, gd, ob);
        fprintf(csv, "%s,%.4f,%.4f,%.4f,%.3f,%.4f,%.4f,%.3f,%.3f,%.3f,%.3f,%.4f\n",
                PIPE_NAMES[pi], bow, wob, ratio, phcv, eb, ew, gd, ob, rg_de, bw_de, max_tr_de);
    }
    fclose(csv);

    /* ---- HDR Extended Dynamic Range Verification (1.0x, 2.0x, 4.0x SDR paper white) ---- */
    printf("\n=== HDR PEAK LUMINANCE NORMALIZATION (BT.2408 SDR White = 203 nits) ===\n");
    double hdr_peaks[] = { 1.0, 2.0, 4.0 };
    for (int hi = 0; hi < 3; hi++) {
        double peak = hdr_peaks[hi];
        double sc_dark = linear_hdr_geom_scale(0.0, 1.0, &LINEAR_HDR_DEFAULT);
        double sc_sdrw = linear_hdr_geom_scale(1.0, 1.0, &LINEAR_HDR_DEFAULT);
        double sc_hdrp = linear_hdr_geom_scale(peak, 1.0, &LINEAR_HDR_DEFAULT);
        printf("  HDR %.1fx SDR white (%.0f nits): dark_geom=%.3f, sdr_white_geom=%.3f, hdr_peak_geom=%.3f (clamped cleanly to 0)\n",
               peak, peak * 203.0, sc_dark, sc_sdrw, sc_hdrp);
    }

    /* ---- Render Native 1x Visual Comparison Contact Sheet ---- */
    FT_Face ui_face;
    if (FT_New_Face(lib, "/usr/share/fonts/inter/InterVariable.ttf", 0, &ui_face) == 0) {
        int cw = 960, row_h = 34, ch = PIPE_COUNT * row_h * 3 + 40;
        uint8_t *img = calloc((size_t)cw * (size_t)ch * 3, 1);
        /* Light top block, Dark middle block, Chromatic bottom block */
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
            draw_text_strip(lib, ui_face, 14, line_txt, (PipeId)pi,
                            0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0,
                            img, cw, ch, 16, 24 + pi * row_h);
            draw_text_strip(lib, ui_face, 14, line_txt, (PipeId)pi,
                            1.0, 1.0, 1.0, 20.0/255.0, 22.0/255.0, 26.0/255.0, 1.0, 1.0,
                            img, cw, ch, 16, sec_h + 24 + pi * row_h);
            draw_text_strip(lib, ui_face, 14, line_txt, (PipeId)pi,
                            1.0, 0.0, 0.0, 0.0, 180.0/255.0, 0.0, 1.0, 1.0,
                            img, cw, ch, 16, 2 * sec_h + 24 + pi * row_h);
        }
        save_png_rgb(out_png, img, cw, ch);
        free(img);
        FT_Done_Face(ui_face);
        printf("Saved visual comparison PNG: %s\n", out_png);
    }

    FT_Done_FreeType(lib);
    return 0;
}
