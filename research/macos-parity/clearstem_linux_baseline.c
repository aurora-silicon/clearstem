/*
 * Clearstem Linux Baseline Optical Dilation & Subpixel Characterization Suite
 *
 * Computes the EXACT same horizontal/vertical stem thickness (w_v, h_h, Δw_v, Δh_h),
 * diagonal/curved thickness, ink delta, interior counter preservation/luminance,
 * and 16-phase fractional origin contrast-energy swing as macos_dilation_sweep.m,
 * across:
 *   - 31 physical sizes: 6..28 ppem (step 1) + 30, 32, 36, 40, 44, 48, 56, 64
 *   - Variable weights wght in {100..900} (Inter Variable, IBM Plex Sans Variable)
 *   - Styles: var_sans, sans_reg, sans_bold, serif, mono, cjk, arabic
 *   - Clearstem strength presets:
 *       0.0 (off — hintless baseline)
 *       0.5 (light — 50% of Clearstem default curve)
 *       1.0 (default — canonical Clearstem 500,325,1000,250,1667,200,2333,0, sy=2/3*sx)
 *       1.5 (strong — 150% of Clearstem default curve, capped at 1.0 px)
 *
 * Compile on Linux:
 *   gcc -O2 -Wall -Wextra clearstem_linux_baseline.c -o .build/clearstem_linux_baseline \
 *       $(pkg-config --cflags --libs freetype2 harfbuzz) -lm
 */

#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_DRIVER_H
#include FT_MODULE_H
#include FT_OUTLINE_H
#include FT_TRUETYPE_TABLES_H
#include FT_MULTIPLE_MASTERS_H

#include <hb.h>
#include <hb-ft.h>

/* 31 physical ppem sizes matching macos_dilation_sweep.m 1:1 */
static const int SWEEP_SIZES[] = {
    6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
    24, 25, 26, 27, 28, 30, 32, 36, 40, 44, 48, 56, 64
};
static const int NUM_SWEEP_SIZES = (int)(sizeof(SWEEP_SIZES) / sizeof(SWEEP_SIZES[0]));

static const int SUBPX_SIZES_16[] = { 12, 14, 16, 24 };
static const int NUM_SUBPX_SIZES_16 = (int)(sizeof(SUBPX_SIZES_16) / sizeof(SUBPX_SIZES_16[0]));
static const int SUBPX_SIZES_8[] = { 10, 18, 20, 32 };
static const int NUM_SUBPX_SIZES_8 = (int)(sizeof(SUBPX_SIZES_8) / sizeof(SUBPX_SIZES_8[0]));

static const int WGHT_SWEEP[] = { 100, 200, 300, 400, 500, 600, 700, 800, 900 };
static const int NUM_WGHT_SWEEP = (int)(sizeof(WGHT_SWEEP) / sizeof(WGHT_SWEEP[0]));

/* Canonical Clearstem darkening parameters (frozen baseline) */
static const int CLEARSTEM_PARAMS[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };

typedef struct {
    const char *name;
    double strength;
    int scale_100;
} PresetSpec;

static const PresetSpec PRESETS[] = {
    { "off",     0.0,   0 },
    { "light",   0.5,  50 },
    { "default", 1.0, 100 },
    { "strong",  1.5, 150 },
};
static const int NUM_PRESETS = (int)(sizeof(PRESETS) / sizeof(PRESETS[0]));

typedef struct {
    const char *id;
    const char *style;
    const char *script;
    const char *path;
    int face_index;
    int sweep_wght;
} CorpusFont;

typedef struct {
    int width;
    int height;
    int origin_x;
    int origin_y;
    uint8_t *cov;
} CoverageBmp;

typedef struct {
    int x0, y0, x1, y1;
    int valid;
} BBox;

typedef enum {
    MEAS_VERT_I = 0,
    MEAS_VERT_H,
    MEAS_VERT_T,
    MEAS_VERT_L,
    MEAS_VERT_n,
    MEAS_HORIZ_HYPHEN,
    MEAS_HORIZ_UNDER,
    MEAS_HORIZ_EQUAL,
    MEAS_HORIZ_H_BAR,
    MEAS_HORIZ_E,
    MEAS_HORIZ_T_BAR,
    MEAS_HORIZ_L_BAR,
    MEAS_CURVED_o_V,
    MEAS_CURVED_o_H,
    MEAS_DIAG_v,
    MEAS_DIAG_x,
    MEAS_COUNTER_e,
    MEAS_COUNTER_a,
    MEAS_COUNTER_o,
    MEAS_COUNTER_g,
    MEAS_COUNTER_8,
    MEAS_COUNTER_B,
    MEAS_COUNT
} LatinMeasureKind;

typedef struct {
    LatinMeasureKind kind;
    uint32_t codepoint;
    const char *tag;
    const char *orientation;
} LatinMeasureSpec;

static const LatinMeasureSpec LATIN_SPECS[MEAS_COUNT] = {
    { MEAS_VERT_I,       'I', "I",     "vertical"   },
    { MEAS_VERT_H,       'H', "H",     "vertical"   },
    { MEAS_VERT_T,       'T', "T",     "vertical"   },
    { MEAS_VERT_L,       'L', "L",     "vertical"   },
    { MEAS_VERT_n,       'n', "n",     "vertical"   },
    { MEAS_HORIZ_HYPHEN, '-', "-",     "horizontal" },
    { MEAS_HORIZ_UNDER,  '_', "_",     "horizontal" },
    { MEAS_HORIZ_EQUAL,  '=', "=",     "horizontal" },
    { MEAS_HORIZ_H_BAR,  'H', "H_bar", "horizontal" },
    { MEAS_HORIZ_E,      'E', "E",     "horizontal" },
    { MEAS_HORIZ_T_BAR,  'T', "T_bar", "horizontal" },
    { MEAS_HORIZ_L_BAR,  'L', "L_bar", "horizontal" },
    { MEAS_CURVED_o_V,   'o', "o_v",   "curved_v"   },
    { MEAS_CURVED_o_H,   'o', "o_h",   "curved_h"   },
    { MEAS_DIAG_v,       'v', "v",     "diagonal"   },
    { MEAS_DIAG_x,       'x', "x",     "diagonal"   },
    { MEAS_COUNTER_e,    'e', "e",     "counter"    },
    { MEAS_COUNTER_a,    'a', "a",     "counter"    },
    { MEAS_COUNTER_o,    'o', "o",     "counter"    },
    { MEAS_COUNTER_g,    'g', "g",     "counter"    },
    { MEAS_COUNTER_8,    '8', "8",     "counter"    },
    { MEAS_COUNTER_B,    'B', "B",     "counter"    },
};

/* ---------------- Clearstem exact darkening math (mirrors ttgload.c & darken.rs) ---------------- */

static int estimate_stem_width_per_1000(FT_Face face, int wght_override) {
    int weight = 400;
    TT_OS2 *os2 = (TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    if (os2 && os2->version != 0xFFFFU && os2->usWeightClass >= 100 && os2->usWeightClass <= 1000) {
        weight = (int)os2->usWeightClass;
    }
    if (wght_override >= 100 && wght_override <= 1000) {
        weight = wght_override;
    }
    if (weight < 100) weight = 100;
    if (weight > 900) weight = 900;
    return 40 + (weight * 35) / 400;
}

static void clearstem_compute_darkening_26_6(FT_Face face, int wght_override, int ppem,
                                             int n_contours, int scale_100,
                                             FT_Pos *out_sx, FT_Pos *out_sy) {
    *out_sx = 0;
    *out_sy = 0;
    if (ppem < 4 || scale_100 <= 0) return;

    int x1 = CLEARSTEM_PARAMS[0], y1 = CLEARSTEM_PARAMS[1];
    int x2 = CLEARSTEM_PARAMS[2], y2 = CLEARSTEM_PARAMS[3];
    int x3 = CLEARSTEM_PARAMS[4], y3 = CLEARSTEM_PARAMS[5];
    int x4 = CLEARSTEM_PARAMS[6], y4 = CLEARSTEM_PARAMS[7];

    int stem_per_1000 = estimate_stem_width_per_1000(face, wght_override);
    long scaled_stem = (long)stem_per_1000 * (long)ppem;
    long y_mpx = 0;

    if (scaled_stem < (long)x1) {
        y_mpx = (long)y1;
    } else if (scaled_stem < (long)x2) {
        y_mpx = (x2 > x1) ? (long)y1 + ((scaled_stem - x1) * (long)(y2 - y1)) / (long)(x2 - x1) : (long)y2;
    } else if (scaled_stem < (long)x3) {
        y_mpx = (x3 > x2) ? (long)y2 + ((scaled_stem - x2) * (long)(y3 - y2)) / (long)(x3 - x2) : (long)y3;
    } else if (scaled_stem < (long)x4) {
        y_mpx = (x4 > x3) ? (long)y3 + ((scaled_stem - x3) * (long)(y4 - y3)) / (long)(x4 - x3) : (long)y4;
    } else {
        y_mpx = (long)y4;
    }

    if (y_mpx <= 0) return;

    if (n_contours > 6) {
        y_mpx = (y_mpx * 6) / n_contours;
    }

    FT_Pos amount = (FT_Pos)((y_mpx * 64 + 500) / 1000);
    amount = (amount * scale_100 + 50) / 100;
    if (amount > 64) amount = 64;

    *out_sx = amount;
    *out_sy = (amount * 2 + 1) / 3;
}

/* ---------------- FreeType rendering onto fixed canvas ---------------- */

static CoverageBmp render_ft_glyph(FT_Face face, FT_UInt gid, int ppem,
                                   int wght_override, int scale_100, double dx,
                                   double *out_theo_sx, double *out_theo_sy) {
    int pad = (int)ceil((double)ppem * 1.5) + 16;
    if (pad < 28) pad = 28;
    int W = pad * 2;
    int H = pad * 2;
    int origin_x = pad / 2;
    int origin_y = (pad * 3) / 2; /* Baseline in top-down buffer coordinates */

    uint8_t *cov = (uint8_t *)calloc((size_t)W * (size_t)H, 1);
    CoverageBmp out = { W, H, origin_x, origin_y, cov };
    if (out_theo_sx) *out_theo_sx = 0.0;
    if (out_theo_sy) *out_theo_sy = 0.0;

    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP) != 0) {
        return out;
    }

    FT_GlyphSlot slot = face->glyph;
    if (slot->format == FT_GLYPH_FORMAT_OUTLINE && slot->outline.n_points > 0) {
        if (scale_100 > 0 && FT_Outline_Get_Orientation(&slot->outline) != FT_ORIENTATION_NONE) {
            FT_Pos sx = 0, sy = 0;
            clearstem_compute_darkening_26_6(face, wght_override, ppem,
                                             slot->outline.n_contours, scale_100, &sx, &sy);
            if (out_theo_sx) *out_theo_sx = (double)sx / 64.0;
            if (out_theo_sy) *out_theo_sy = (double)sy / 64.0;
            if (sx > 0 || sy > 0) {
                FT_Outline_EmboldenXY(&slot->outline, sx, sy);
            }
        }
        if (fabs(dx) > 1e-6) {
            FT_Pos shift_x = (FT_Pos)llround(dx * 64.0);
            FT_Outline_Translate(&slot->outline, shift_x, 0);
        }
        if (FT_Render_Glyph(slot, FT_RENDER_MODE_NORMAL) == 0) {
            const FT_Bitmap *bm = &slot->bitmap;
            if (bm->pixel_mode == FT_PIXEL_MODE_GRAY && bm->buffer) {
                int pitch = abs(bm->pitch);
                int dst_x0 = origin_x + slot->bitmap_left;
                int dst_y0 = origin_y - slot->bitmap_top;
                for (int y = 0; y < (int)bm->rows; y++) {
                    int dy = dst_y0 + y;
                    if (dy < 0 || dy >= H) continue;
                    const uint8_t *src = bm->buffer + (size_t)y * (size_t)pitch;
                    uint8_t *dst = cov + (size_t)dy * (size_t)W;
                    for (int x = 0; x < (int)bm->width; x++) {
                        int dxi = dst_x0 + x;
                        if (dxi >= 0 && dxi < W) dst[dxi] = src[x];
                    }
                }
            }
        }
    }
    return out;
}

static int apply_var_wght(FT_Face face, int wght) {
    if (wght <= 0) return 0;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return 0;

    int applied = 0;
    FT_Fixed *coords = (FT_Fixed *)calloc(mm->num_axis, sizeof(FT_Fixed));
    for (FT_UInt i = 0; i < mm->num_axis; i++) {
        coords[i] = mm->axis[i].def;
        if (mm->axis[i].tag == FT_MAKE_TAG('w', 'g', 'h', 't')) {
            FT_Fixed req = (FT_Fixed)wght << 16;
            if (req >= mm->axis[i].minimum && req <= mm->axis[i].maximum) {
                coords[i] = req;
                applied = 1;
            }
        }
    }
    if (applied) {
        FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
    }
    free(coords);
    FT_Done_MM_Var(face->glyph->library, mm);
    return applied;
}

/* ---------------- Identical Geometric Measurement Engine (1:1 with macos_dilation_sweep.m) ---------------- */

static BBox compute_bbox(const CoverageBmp *b) {
    BBox bb = { b->width, b->height, -1, -1, 0 };
    for (int y = 0; y < b->height; y++) {
        const uint8_t *row = b->cov + (size_t)y * (size_t)b->width;
        for (int x = 0; x < b->width; x++) {
            if (row[x] > 0) {
                if (x < bb.x0) bb.x0 = x;
                if (x > bb.x1) bb.x1 = x;
                if (y < bb.y0) bb.y0 = y;
                if (y > bb.y1) bb.y1 = y;
            }
        }
    }
    if (bb.x1 >= bb.x0 && bb.y1 >= bb.y0) bb.valid = 1;
    return bb;
}

static double bmp_ink_energy_com(const CoverageBmp *b, double *out_energy, double *out_xcom) {
    double s = 0.0, s2 = 0.0, sx = 0.0;
    for (int y = 0; y < b->height; y++) {
        const uint8_t *row = b->cov + (size_t)y * (size_t)b->width;
        for (int x = 0; x < b->width; x++) {
            double a = row[x] / 255.0;
            if (a > 0.0) {
                s += a;
                s2 += a * a;
                sx += (double)(x - b->origin_x) * a;
            }
        }
    }
    if (out_energy) *out_energy = (s > 1e-6) ? (s2 / s) : 0.0;
    if (out_xcom)   *out_xcom   = (s > 1e-6) ? (sx / s) : 0.0;
    return s;
}

static uint64_t hash_bitmap_fnv1a(const CoverageBmp *b) {
    uint64_t h = 14695981039346656037ULL;
    size_t n = (size_t)b->width * (size_t)b->height;
    for (size_t i = 0; i < n; i++) {
        h ^= (uint64_t)b->cov[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static void measure_counters(const CoverageBmp *b, int *out_holes, int *out_area, double *out_lum) {
    int w = b->width, h = b->height;
    size_t total = (size_t)w * (size_t)h;
    uint8_t *vis = (uint8_t *)calloc(total, 1);
    int *qx = (int *)malloc(total * sizeof(int));
    int *qy = (int *)malloc(total * sizeof(int));
    if (!vis || !qx || !qy) {
        free(vis); free(qx); free(qy);
        *out_holes = 0; *out_area = 0; *out_lum = 0.0;
        return;
    }

    const int dx[4] = { 1, -1, 0, 0 };
    const int dy[4] = { 0, 0, 1, -1 };

    int head = 0, tail = 0;
    for (int x = 0; x < w; x++) {
        int top = x;
        int bot = (h - 1) * w + x;
        if (!vis[top] && b->cov[top] < 128) { vis[top] = 1; qx[tail] = x; qy[tail] = 0; tail++; }
        if (!vis[bot] && b->cov[bot] < 128) { vis[bot] = 1; qx[tail] = x; qy[tail] = h - 1; tail++; }
    }
    for (int y = 1; y < h - 1; y++) {
        int left = y * w;
        int right = y * w + (w - 1);
        if (!vis[left] && b->cov[left] < 128) { vis[left] = 1; qx[tail] = 0; qy[tail] = y; tail++; }
        if (!vis[right] && b->cov[right] < 128) { vis[right] = 1; qx[tail] = w - 1; qy[tail] = y; tail++; }
    }

    while (head < tail) {
        int x = qx[head], y = qy[head];
        head++;
        for (int k = 0; k < 4; k++) {
            int nx = x + dx[k], ny = y + dy[k];
            if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
            int idx = ny * w + nx;
            if (!vis[idx] && b->cov[idx] < 128) {
                vis[idx] = 1;
                qx[tail] = nx; qy[tail] = ny; tail++;
            }
        }
    }

    int holes = 0, area = 0;
    double lum = 0.0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int idx = y * w + x;
            if (!vis[idx] && b->cov[idx] < 128) {
                holes++;
                head = 0; tail = 0;
                vis[idx] = 2;
                qx[tail] = x; qy[tail] = y; tail++;
                while (head < tail) {
                    int cx = qx[head], cy = qy[head];
                    head++;
                    int cidx = cy * w + cx;
                    area++;
                    lum += 1.0 - (double)b->cov[cidx] / 255.0;
                    for (int k = 0; k < 4; k++) {
                        int nx = cx + dx[k], ny = cy + dy[k];
                        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                        int nidx = ny * w + nx;
                        if (!vis[nidx] && b->cov[nidx] < 128) {
                            vis[nidx] = 2;
                            qx[tail] = nx; qy[tail] = ny; tail++;
                        }
                    }
                }
            }
        }
    }

    free(vis); free(qx); free(qy);
    *out_holes = holes;
    *out_area = area;
    *out_lum = lum;
}

static int clamp_int(int v, int lo, int hi) {
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

static double slice_vertical_band(const CoverageBmp *b, const BBox *bb,
                                  double f_lo, double f_hi, int n_stems, int *valid) {
    if (!bb->valid || n_stems <= 0) {
        if (valid) *valid = 0;
        return 0.0;
    }
    int bh = bb->y1 - bb->y0 + 1;
    int ry0 = clamp_int(bb->y0 + (int)lround(f_lo * (double)(bh - 1)), bb->y0, bb->y1);
    int ry1 = clamp_int(bb->y0 + (int)lround(f_hi * (double)(bh - 1)), bb->y0, bb->y1);
    if (ry1 < ry0) { int t = ry0; ry0 = ry1; ry1 = t; }

    double sum = 0.0;
    int count = 0;
    for (int y = ry0; y <= ry1; y++) {
        const uint8_t *row = b->cov + (size_t)y * (size_t)b->width;
        double rsum = 0.0;
        for (int x = 0; x < b->width; x++) rsum += (double)row[x] / 255.0;
        sum += rsum;
        count++;
    }
    if (valid) *valid = (count > 0 && sum > 1e-6) ? 1 : 0;
    return (count > 0) ? (sum / (double)count / (double)n_stems) : 0.0;
}

static double slice_horizontal_band(const CoverageBmp *b, const CoverageBmp *base_b,
                                    const BBox *bb, double f_xlo, double f_xhi,
                                    int y_start, int y_end, int n_bars,
                                    bool avoid_stems, int *valid) {
    if (!bb->valid || n_bars <= 0) {
        if (valid) *valid = 0;
        return 0.0;
    }
    int bw = bb->x1 - bb->x0 + 1;
    int bh = bb->y1 - bb->y0 + 1;
    int cx0 = clamp_int(bb->x0 + (int)lround(f_xlo * (double)(bw - 1)), bb->x0, bb->x1);
    int cx1 = clamp_int(bb->x0 + (int)lround(f_xhi * (double)(bw - 1)), bb->x0, bb->x1);
    if (cx1 < cx0) { int t = cx0; cx0 = cx1; cx1 = t; }

    if (y_start < 0) y_start = 0;
    if (y_end >= b->height) y_end = b->height - 1;
    if (y_end < y_start) {
        if (valid) *valid = 0;
        return 0.0;
    }

    double min_full = 1e9;
    if (avoid_stems) {
        for (int x = cx0; x <= cx1; x++) {
            double csum = 0.0;
            for (int y = 0; y < base_b->height; y++) {
                csum += (double)base_b->cov[(size_t)y * (size_t)base_b->width + (size_t)x] / 255.0;
            }
            if (csum > 0.05 && csum < min_full) min_full = csum;
        }
        if (min_full > 0.68 * (double)bh) {
            if (valid) *valid = 0;
            return 0.0;
        }
    }

    double sum = 0.0;
    int count = 0;
    for (int x = cx0; x <= cx1; x++) {
        if (avoid_stems) {
            /* Require at least 1 full pixel horizontal clearance from any vertical stem
             * so stem dilation never bleeds into the horizontal bar cross-section. */
            if (x - 1 < bb->x0 || x + 1 > bb->x1) continue;
            double full_l = 0.0, full_c = 0.0, full_r = 0.0;
            for (int y = 0; y < base_b->height; y++) {
                const uint8_t *row = base_b->cov + (size_t)y * (size_t)base_b->width;
                full_l += (double)row[x - 1] / 255.0;
                full_c += (double)row[x]     / 255.0;
                full_r += (double)row[x + 1] / 255.0;
            }
            double thresh = min_full * 1.25 + 0.15;
            if (full_c <= 0.05 || full_c > thresh || full_l > thresh || full_r > thresh) continue;
        }
        double csum = 0.0;
        for (int y = y_start; y <= y_end; y++) {
            csum += (double)b->cov[(size_t)y * (size_t)b->width + (size_t)x] / 255.0;
        }
        sum += csum;
        count++;
    }
    if (valid) *valid = (count > 0 && sum > 1e-6) ? 1 : 0;
    return (count > 0) ? (sum / (double)count / (double)n_bars) : 0.0;
}

static double measure_latin_feature(LatinMeasureKind kind,
                                    const CoverageBmp *b, const CoverageBmp *base_b,
                                    const BBox *bb, int *valid) {
    int bh = bb->valid ? (bb->y1 - bb->y0 + 1) : 0;
    int bw = bb->valid ? (bb->x1 - bb->x0 + 1) : 0;
    int v1 = 0, v2 = 0;
    double a = 0.0, c = 0.0;

    switch (kind) {
        case MEAS_VERT_I:
            return slice_vertical_band(b, bb, 0.35, 0.65, 1, valid);
        case MEAS_VERT_H: {
            a = slice_vertical_band(b, bb, 0.20, 0.35, 2, &v1);
            c = slice_vertical_band(b, bb, 0.65, 0.80, 2, &v2);
            if (v1 && v2) { *valid = 1; return 0.5 * (a + c); }
            if (v1) { *valid = 1; return a; }
            if (v2) { *valid = 1; return c; }
            *valid = 0; return 0.0;
        }
        case MEAS_VERT_T:
            return slice_vertical_band(b, bb, 0.55, 0.78, 1, valid);
        case MEAS_VERT_L:
            return slice_vertical_band(b, bb, 0.22, 0.55, 1, valid);
        case MEAS_VERT_n:
            return slice_vertical_band(b, bb, 0.55, 0.78, 2, valid);

        case MEAS_HORIZ_HYPHEN:
            return slice_horizontal_band(b, base_b, bb, 0.30, 0.70, 0, b->height - 1, 1, false, valid);
        case MEAS_HORIZ_UNDER:
            return slice_horizontal_band(b, base_b, bb, 0.30, 0.70, 0, b->height - 1, 1, false, valid);
        case MEAS_HORIZ_EQUAL:
            return slice_horizontal_band(b, base_b, bb, 0.30, 0.70, 0, b->height - 1, 2, false, valid);
        case MEAS_HORIZ_H_BAR:
            if (bw < 4) { *valid = 0; return 0.0; }
            return slice_horizontal_band(b, base_b, bb, 0.32, 0.68, 0, b->height - 1, 1, true, valid);
        case MEAS_HORIZ_E:
            if (bw < 4) { *valid = 0; return 0.0; }
            return slice_horizontal_band(b, base_b, bb, 0.44, 0.68, 0, b->height - 1, 3, true, valid);
        case MEAS_HORIZ_T_BAR: {
            if (bw < 10 || bh < 6) { *valid = 0; return 0.0; }
            int y_top_end = bb->y0 + (int)lround(0.36 * (double)(bh - 1));
            a = slice_horizontal_band(b, base_b, bb, 0.24, 0.34, 0, y_top_end, 1, true, &v1);
            c = slice_horizontal_band(b, base_b, bb, 0.66, 0.76, 0, y_top_end, 1, true, &v2);
            if (v1 && v2) { *valid = 1; return 0.5 * (a + c); }
            if (v1) { *valid = 1; return a; }
            if (v2) { *valid = 1; return c; }
            *valid = 0; return 0.0;
        }
        case MEAS_HORIZ_L_BAR: {
            if (bw < 4 || bh < 4) { *valid = 0; return 0.0; }
            int y_bot_start = bb->y0 + (int)lround(0.58 * (double)(bh - 1));
            return slice_horizontal_band(b, base_b, bb, 0.45, 0.78, y_bot_start, b->height - 1, 1, true, valid);
        }

        case MEAS_CURVED_o_V:
            return slice_vertical_band(b, bb, 0.42, 0.58, 2, valid);
        case MEAS_CURVED_o_H:
            return slice_horizontal_band(b, base_b, bb, 0.42, 0.58, 0, b->height - 1, 2, false, valid);
        case MEAS_DIAG_v:
            return slice_vertical_band(b, bb, 0.25, 0.55, 2, valid);
        case MEAS_DIAG_x: {
            a = slice_vertical_band(b, bb, 0.15, 0.30, 2, &v1);
            c = slice_vertical_band(b, bb, 0.70, 0.85, 2, &v2);
            if (v1 && v2) { *valid = 1; return 0.5 * (a + c); }
            if (v1) { *valid = 1; return a; }
            if (v2) { *valid = 1; return c; }
            *valid = 0; return 0.0;
        }

        case MEAS_COUNTER_e:
        case MEAS_COUNTER_a:
        case MEAS_COUNTER_o:
        case MEAS_COUNTER_g:
        case MEAS_COUNTER_8:
        case MEAS_COUNTER_B:
            *valid = bb->valid;
            return 0.0;

        default:
            *valid = 0;
            return 0.0;
    }
}

static int shape_unique_hb_glyphs(FT_Face face, const char *script, const char *utf8,
                                  FT_UInt *out_gids, int max_gids) {
    FT_Set_Pixel_Sizes(face, 0, 16);
    hb_font_t *hb_font = hb_ft_font_create_referenced(face);
    hb_buffer_t *buf = hb_buffer_create();
    if (strcmp(script, "arabic") == 0) {
        hb_buffer_set_direction(buf, HB_DIRECTION_RTL);
        hb_buffer_set_script(buf, HB_SCRIPT_ARABIC);
    } else {
        hb_buffer_set_direction(buf, HB_DIRECTION_LTR);
        hb_buffer_set_script(buf, HB_SCRIPT_HAN);
    }
    hb_buffer_add_utf8(buf, utf8, -1, 0, -1);
    hb_shape(hb_font, buf, NULL, 0);

    unsigned int count = 0;
    hb_glyph_info_t *info = hb_buffer_get_glyph_infos(buf, &count);
    int n = 0;
    for (unsigned int i = 0; i < count && n < max_gids; i++) {
        FT_UInt gi = info[i].codepoint;
        if (gi == 0) continue;
        if (FT_Load_Glyph(face, gi, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP) != 0) continue;
        if (face->glyph->outline.n_points == 0) continue;
        int dup = 0;
        for (int j = 0; j < n; j++) if (out_gids[j] == gi) { dup = 1; break; }
        if (!dup) out_gids[n++] = gi;
    }
    hb_buffer_destroy(buf);
    hb_font_destroy(hb_font);
    return n;
}

static bool is_in_list(int v, const int *arr, int n) {
    for (int i = 0; i < n; i++) if (arr[i] == v) return true;
    return false;
}

static int ensure_dir(const char *path) {
    struct stat st;
    if (stat(path, &st) == 0 && S_ISDIR(st.st_mode)) return 1;
    if (mkdir(path, 0755) == 0) return 1;
    return errno == EEXIST;
}

static int file_exists(const char *path) {
    struct stat st;
    return (stat(path, &st) == 0 && S_ISREG(st.st_mode));
}

int main(int argc, char **argv) {
    const char *out_dir = "results";
    const char *repo_plex = "../ibm-plex/.fonts/IBMPlexSans-Variable-GoogleFonts.ttf";
    if (argc >= 2) out_dir = argv[1];
    if (argc >= 3) repo_plex = argv[2];

    if (!ensure_dir(out_dir)) {
        fprintf(stderr, "Failed to create output directory: %s\n", out_dir);
        return 1;
    }

    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) {
        fprintf(stderr, "FT_Init_FreeType failed\n");
        return 1;
    }

    /* Disable FreeType's built-in driver darkening so we apply Clearstem's exact curve cleanly */
    FT_Bool no_darken = 1;
    FT_Property_Set(lib, "cff",        "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "autofitter", "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "type1",      "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "t1cid",      "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "truetype",   "no-stem-darkening", &no_darken);

    FT_Int ft_maj = 0, ft_min = 0, ft_patch = 0;
    FT_Library_Version(lib, &ft_maj, &ft_min, &ft_patch);
    printf("Clearstem Linux Baseline Suite (FreeType %d.%d.%d)\n", ft_maj, ft_min, ft_patch);

    const CorpusFont CORPUS[] = {
        { "inter_var",      "var_sans",  "latin",  "/usr/share/fonts/inter/InterVariable.ttf", 0, 1 },
        { "ibm_plex_var",   "var_sans",  "latin",  repo_plex, 0, 1 },
        { "noto_sans_reg",  "sans_reg",  "latin",  "/usr/share/fonts/noto/NotoSans-Regular.ttf", 0, 0 },
        { "noto_sans_bold", "sans_bold", "latin",  "/usr/share/fonts/noto/NotoSans-Bold.ttf", 0, 0 },
        { "noto_serif_reg", "serif",     "latin",  "/usr/share/fonts/noto/NotoSerif-Regular.ttf", 0, 0 },
        { "jetbrains_mono", "mono",      "latin",  "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf", 0, 0 },
        { "noto_cjk_jp",    "cjk",       "cjk",    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0, 0 },
        { "noto_arabic",    "arabic",    "arabic", "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf", 0, 0 },
    };
    const int n_corpus = (int)(sizeof(CORPUS) / sizeof(CORPUS[0]));

    char path_buf[1024];
    snprintf(path_buf, sizeof(path_buf), "%s/clearstem_dilation_baseline.csv", out_dir);
    FILE *f_dil = fopen(path_buf, "w");
    snprintf(path_buf, sizeof(path_buf), "%s/clearstem_stem_hv_baseline.csv", out_dir);
    FILE *f_hv = fopen(path_buf, "w");
    snprintf(path_buf, sizeof(path_buf), "%s/clearstem_subpixel_baseline.csv", out_dir);
    FILE *f_sub = fopen(path_buf, "w");

    if (!f_dil || !f_hv || !f_sub) {
        fprintf(stderr, "Failed to open CSV outputs in %s\n", out_dir);
        return 2;
    }

    fprintf(f_dil,
        "engine,preset,strength,font_id,style,script,postscript_name,units_per_em,wght,ppem,"
        "theo_sx_px,theo_sy_px,"
        "w_v_base,w_v_cur,delta_wv_px,delta_wv_edge_px,"
        "h_h_base,h_h_cur,delta_hh_px,delta_hh_edge_px,hv_ratio,"
        "diag_base,diag_cur,delta_diag_px,"
        "ink_base,ink_cur,delta_ink_px,delta_ink_pct,"
        "holes_base,holes_cur,counter_area_base,counter_area_cur,"
        "counter_lum_base,counter_lum_cur,counter_lum_ratio\n");

    fprintf(f_hv,
        "preset,strength,font_id,style,script,wght,ppem,"
        "glyph_tag,orientation,n_contours,measure_valid,theo_sx_px,theo_sy_px,"
        "w_base,w_cur,delta_w_px,delta_edge_px,"
        "ink_base,ink_cur,delta_ink_px,delta_ink_pct,"
        "holes_base,holes_cur,counter_area_base,counter_area_cur,"
        "counter_lum_base,counter_lum_cur\n");

    fprintf(f_sub,
        "preset,strength,font_id,style,wght,ppem,glyph_tag,pos_mode,"
        "n_phases,dx_idx,dx,x_com,x_com_err,energy,ink,bitmap_hash,"
        "phase_energy_swing_pct,phase_ink_swing_pct,phase_distinct_hashes,phase_max_com_err\n");

    for (int fi = 0; fi < n_corpus; fi++) {
        const CorpusFont *cf = &CORPUS[fi];
        if (!file_exists(cf->path)) {
            printf("  Skipping missing font: %s (%s)\n", cf->id, cf->path);
            continue;
        }
        FT_Face face = NULL;
        if (FT_New_Face(lib, cf->path, cf->face_index, &face) != 0) {
            fprintf(stderr, "WARNING: FT_New_Face failed for %s\n", cf->path);
            continue;
        }
        char ps_buf[128];
        {
            const char *ps_raw = FT_Get_Postscript_Name(face);
            if (!ps_raw || !ps_raw[0]) ps_raw = cf->id;
            size_t j = 0;
            for (size_t k = 0; ps_raw[k] && j + 1 < sizeof(ps_buf); k++) {
                unsigned char ch = (unsigned char)ps_raw[k];
                if (ch >= 0x20 && ch <= 0x7E && ch != ',') ps_buf[j++] = (char)ch;
            }
            ps_buf[j] = '\0';
            if (ps_buf[0] == '\0') snprintf(ps_buf, sizeof(ps_buf), "%s", cf->id);
        }
        const char *ps = ps_buf;
        bool is_latin = (strcmp(cf->script, "latin") == 0);

        int wghts[16];
        int n_wghts = 0;
        if (cf->sweep_wght) {
            for (int wi = 0; wi < NUM_WGHT_SWEEP; wi++) {
                if (apply_var_wght(face, WGHT_SWEEP[wi])) {
                    wghts[n_wghts++] = WGHT_SWEEP[wi];
                }
            }
            if (n_wghts == 0) { wghts[0] = 400; n_wghts = 1; }
        } else {
            TT_OS2 *os2 = (TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
            int w = (os2 && os2->version != 0xFFFFU && os2->usWeightClass >= 100 && os2->usWeightClass <= 1000)
                ? (int)os2->usWeightClass : 400;
            wghts[0] = w;
            n_wghts = 1;
        }

        printf("  Sweeping %-15s (%s/%s, PS=%s, upem=%u, %d wght(s))\n",
               cf->id, cf->style, cf->script, ps, face->units_per_EM, n_wghts);

        for (int wi = 0; wi < n_wghts; wi++) {
            int wght = wghts[wi];
            if (cf->sweep_wght) apply_var_wght(face, wght);

            for (int si = 0; si < NUM_SWEEP_SIZES; si++) {
                int ppem = SWEEP_SIZES[si];
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);

                if (is_latin) {
                    FT_UInt gids[MEAS_COUNT];
                    for (int mi = 0; mi < MEAS_COUNT; mi++) {
                        gids[mi] = FT_Get_Char_Index(face, LATIN_SPECS[mi].codepoint);
                    }

                    /* Render baseline (strength=0.0) first once per (font, wght, ppem) */
                    CoverageBmp bmp_base[MEAS_COUNT];
                    BBox bb_base[MEAS_COUNT];
                    int n_cont[MEAS_COUNT];
                    bool rendered_base[MEAS_COUNT];
                    memset(rendered_base, 0, sizeof(rendered_base));
                    memset(n_cont, 0, sizeof(n_cont));

                    for (int mi = 0; mi < MEAS_COUNT; mi++) {
                        if (gids[mi] == 0) continue;
                        int reuse = -1;
                        for (int prev = 0; prev < mi; prev++) {
                            if (rendered_base[prev] && gids[prev] == gids[mi]) { reuse = prev; break; }
                        }
                        if (reuse < 0) {
                            bmp_base[mi] = render_ft_glyph(face, gids[mi], ppem, wght, 0, 0.0, NULL, NULL);
                            bb_base[mi] = compute_bbox(&bmp_base[mi]);
                            n_cont[mi] = face->glyph->outline.n_contours;
                            rendered_base[mi] = true;
                        } else {
                            n_cont[mi] = n_cont[reuse];
                        }
                    }

                    /* Sweep all 4 Clearstem strength presets: 0.0, 0.5, 1.0, 1.5 */
                    for (int pi = 0; pi < NUM_PRESETS; pi++) {
                        const PresetSpec *pr = &PRESETS[pi];
                        CoverageBmp bmp_cur[MEAS_COUNT];
                        double theo_sx[MEAS_COUNT], theo_sy[MEAS_COUNT];
                        bool rendered_cur[MEAS_COUNT];
                        memset(rendered_cur, 0, sizeof(rendered_cur));
                        memset(theo_sx, 0, sizeof(theo_sx));
                        memset(theo_sy, 0, sizeof(theo_sy));

                        double wv_b_sum = 0.0, wv_c_sum = 0.0; int wv_n = 0;
                        double hh_b_sum = 0.0, hh_c_sum = 0.0; int hh_n = 0;
                        double dg_b_sum = 0.0, dg_c_sum = 0.0; int dg_n = 0;
                        double ik_b_sum = 0.0, ik_c_sum = 0.0; int ik_n = 0;
                        int h_b_tot = 0, h_c_tot = 0, a_b_tot = 0, a_c_tot = 0;
                        double l_b_tot = 0.0, l_c_tot = 0.0;

                        FT_Pos sx_nom = 0, sy_nom = 0;
                        clearstem_compute_darkening_26_6(face, wght, ppem, 2, pr->scale_100, &sx_nom, &sy_nom);

                        for (int mi = 0; mi < MEAS_COUNT; mi++) {
                            if (gids[mi] == 0) continue;
                            int reuse = -1;
                            for (int prev = 0; prev < mi; prev++) {
                                if (rendered_base[prev] && gids[prev] == gids[mi]) { reuse = prev; break; }
                            }
                            const CoverageBmp *b0 = (reuse >= 0) ? &bmp_base[reuse] : &bmp_base[mi];
                            const BBox *bb = (reuse >= 0) ? &bb_base[reuse] : &bb_base[mi];
                            const CoverageBmp *bc = NULL;
                            double tsx = 0.0, tsy = 0.0;

                            if (pi == 0) {
                                bc = b0;
                            } else if (reuse >= 0 && rendered_cur[reuse]) {
                                bc = &bmp_cur[reuse];
                                tsx = theo_sx[reuse];
                                tsy = theo_sy[reuse];
                            } else {
                                bmp_cur[mi] = render_ft_glyph(face, gids[mi], ppem, wght, pr->scale_100, 0.0, &tsx, &tsy);
                                theo_sx[mi] = tsx;
                                theo_sy[mi] = tsy;
                                rendered_cur[mi] = true;
                                bc = &bmp_cur[mi];
                            }

                            int v0 = 0, v1 = 0;
                            double w0 = measure_latin_feature(LATIN_SPECS[mi].kind, b0, b0, bb, &v0);
                            double w1 = measure_latin_feature(LATIN_SPECS[mi].kind, bc, b0, bb, &v1);
                            int valid = (v0 && v1) ? 1 : 0;

                            double i0 = bmp_ink_energy_com(b0, NULL, NULL);
                            double i1 = bmp_ink_energy_com(bc, NULL, NULL);
                            double di = i1 - i0;
                            double di_pct = (i0 > 1e-6) ? (100.0 * di / i0) : 0.0;

                            int h0 = 0, h1 = 0, a0 = 0, a1 = 0;
                            double l0 = 0.0, l1 = 0.0;
                            if (strcmp(LATIN_SPECS[mi].orientation, "counter") == 0) {
                                measure_counters(b0, &h0, &a0, &l0);
                                measure_counters(bc, &h1, &a1, &l1);
                                h_b_tot += h0; h_c_tot += h1;
                                a_b_tot += a0; a_c_tot += a1;
                                l_b_tot += l0; l_c_tot += l1;
                            }

                            if (reuse < 0 && i0 > 1e-6) {
                                ik_b_sum += i0; ik_c_sum += i1; ik_n++;
                            }

                            if (valid) {
                                if (strcmp(LATIN_SPECS[mi].orientation, "vertical") == 0) {
                                    wv_b_sum += w0; wv_c_sum += w1; wv_n++;
                                } else if (strcmp(LATIN_SPECS[mi].orientation, "horizontal") == 0) {
                                    hh_b_sum += w0; hh_c_sum += w1; hh_n++;
                                } else if (strcmp(LATIN_SPECS[mi].orientation, "diagonal") == 0) {
                                    dg_b_sum += w0; dg_c_sum += w1; dg_n++;
                                }
                            }

                            double dw = valid ? (w1 - w0) : 0.0;
                            fprintf(f_hv,
                                "%s,%.2f,%s,%s,%s,%d,%d,"
                                "%s,%s,%d,%d,%.6f,%.6f,"
                                "%.6f,%.6f,%.6f,%.6f,"
                                "%.6f,%.6f,%.6f,%.4f,"
                                "%d,%d,%d,%d,%.4f,%.4f\n",
                                pr->name, pr->strength, cf->id, cf->style, cf->script, wght, ppem,
                                LATIN_SPECS[mi].tag, LATIN_SPECS[mi].orientation, n_cont[mi], valid, tsx, tsy,
                                w0, w1, dw, 0.5 * dw,
                                i0, i1, di, di_pct,
                                h0, h1, a0, a1, l0, l1);
                        }

                        for (int mi = 0; mi < MEAS_COUNT; mi++) {
                            if (rendered_cur[mi]) free(bmp_cur[mi].cov);
                        }

                        double wv_b = wv_n > 0 ? wv_b_sum / (double)wv_n : 0.0;
                        double wv_c = wv_n > 0 ? wv_c_sum / (double)wv_n : 0.0;
                        double dwv  = wv_c - wv_b;
                        double hh_b = hh_n > 0 ? hh_b_sum / (double)hh_n : 0.0;
                        double hh_c = hh_n > 0 ? hh_c_sum / (double)hh_n : 0.0;
                        double dhh  = hh_c - hh_b;
                        double hv_rat = (fabs(dwv) > 1e-5) ? (dhh / dwv) : 0.0;
                        double dg_b = dg_n > 0 ? dg_b_sum / (double)dg_n : 0.0;
                        double dg_c = dg_n > 0 ? dg_c_sum / (double)dg_n : 0.0;
                        double ddg  = dg_c - dg_b;
                        double ik_b = ik_n > 0 ? ik_b_sum / (double)ik_n : 0.0;
                        double ik_c = ik_n > 0 ? ik_c_sum / (double)ik_n : 0.0;
                        double dik  = ik_c - ik_b;
                        double dik_pct = (ik_b > 1e-6) ? (100.0 * dik / ik_b) : 0.0;
                        double l_rat = (l_b_tot > 1e-6) ? (l_c_tot / l_b_tot) : 0.0;

                        fprintf(f_dil,
                            "clearstem_ft,%s,%.2f,%s,%s,%s,%s,%u,%d,%d,"
                            "%.6f,%.6f,"
                            "%.6f,%.6f,%.6f,%.6f,"
                            "%.6f,%.6f,%.6f,%.6f,%.5f,"
                            "%.6f,%.6f,%.6f,"
                            "%.6f,%.6f,%.6f,%.4f,"
                            "%d,%d,%d,%d,%.4f,%.4f,%.5f\n",
                            pr->name, pr->strength, cf->id, cf->style, cf->script, ps,
                            face->units_per_EM, wght, ppem,
                            (double)sx_nom / 64.0, (double)sy_nom / 64.0,
                            wv_b, wv_c, dwv, 0.5 * dwv,
                            hh_b, hh_c, dhh, 0.5 * dhh, hv_rat,
                            dg_b, dg_c, ddg,
                            ik_b, ik_c, dik, dik_pct,
                            h_b_tot, h_c_tot, a_b_tot, a_c_tot,
                            l_b_tot, l_c_tot, l_rat);
                    }

                    for (int mi = 0; mi < MEAS_COUNT; mi++) {
                        if (rendered_base[mi]) free(bmp_base[mi].cov);
                    }
                } else {
                    /* CJK / Arabic multilingual sweep */
                    const char *phrase = (strcmp(cf->script, "cjk") == 0)
                        ? "永国電愛鬱漢語文字明"
                        : "المعرفة والكتابة";
                    FT_UInt ml_gids[16];
                    int n_ml = shape_unique_hb_glyphs(face, cf->script, phrase, ml_gids, 16);
                    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);

                    for (int pi = 0; pi < NUM_PRESETS; pi++) {
                        const PresetSpec *pr = &PRESETS[pi];
                        double ik_b_sum = 0.0, ik_c_sum = 0.0;
                        int h_b_tot = 0, h_c_tot = 0, a_b_tot = 0, a_c_tot = 0;
                        double l_b_tot = 0.0, l_c_tot = 0.0;
                        double sx_sum = 0.0, sy_sum = 0.0;

                        for (int gi = 0; gi < n_ml; gi++) {
                            double tsx = 0.0, tsy = 0.0;
                            CoverageBmp b0 = render_ft_glyph(face, ml_gids[gi], ppem, wght, 0, 0.0, NULL, NULL);
                            CoverageBmp bc = render_ft_glyph(face, ml_gids[gi], ppem, wght, pr->scale_100, 0.0, &tsx, &tsy);
                            sx_sum += tsx; sy_sum += tsy;
                            ik_b_sum += bmp_ink_energy_com(&b0, NULL, NULL);
                            ik_c_sum += bmp_ink_energy_com(&bc, NULL, NULL);
                            int h0 = 0, h1 = 0, a0 = 0, a1 = 0;
                            double l0 = 0.0, l1 = 0.0;
                            measure_counters(&b0, &h0, &a0, &l0);
                            measure_counters(&bc, &h1, &a1, &l1);
                            h_b_tot += h0; h_c_tot += h1;
                            a_b_tot += a0; a_c_tot += a1;
                            l_b_tot += l0; l_c_tot += l1;
                            free(b0.cov); free(bc.cov);
                        }
                        double ik_b = n_ml > 0 ? ik_b_sum / (double)n_ml : 0.0;
                        double ik_c = n_ml > 0 ? ik_c_sum / (double)n_ml : 0.0;
                        double dik = ik_c - ik_b;
                        double dik_pct = (ik_b > 1e-6) ? (100.0 * dik / ik_b) : 0.0;
                        double l_rat = (l_b_tot > 1e-6) ? (l_c_tot / l_b_tot) : 0.0;

                        fprintf(f_dil,
                            "clearstem_ft,%s,%.2f,%s,%s,%s,%s,%u,%d,%d,"
                            "%.6f,%.6f,"
                            "0,0,0,0,0,0,0,0,0,0,0,0,"
                            "%.6f,%.6f,%.6f,%.4f,"
                            "%d,%d,%d,%d,%.4f,%.4f,%.5f\n",
                            pr->name, pr->strength, cf->id, cf->style, cf->script, ps,
                            face->units_per_EM, wght, ppem,
                            n_ml > 0 ? sx_sum / (double)n_ml : 0.0,
                            n_ml > 0 ? sy_sum / (double)n_ml : 0.0,
                            ik_b, ik_c, dik, dik_pct,
                            h_b_tot, h_c_tot, a_b_tot, a_c_tot,
                            l_b_tot, l_c_tot, l_rat);
                    }
                }

                /* Fractional glyph origin sweep matching macos_dilation_sweep.m */
                int n_phases = 0;
                if (is_latin && wght == 400 &&
                    (strcmp(cf->id, "inter_var") == 0 || strcmp(cf->id, "noto_sans_reg") == 0 ||
                     strcmp(cf->id, "noto_serif_reg") == 0 || strcmp(cf->id, "jetbrains_mono") == 0)) {
                    if (is_in_list(ppem, SUBPX_SIZES_16, NUM_SUBPX_SIZES_16)) n_phases = 16;
                    else if (is_in_list(ppem, SUBPX_SIZES_8, NUM_SUBPX_SIZES_8)) n_phases = 8;
                }
                if (n_phases > 0) {
                    const uint32_t SUB_CPS[5] = { 'I', 'H', 'n', 'e', 'o' };
                    const char *SUB_TAGS[5] = { "I", "H", "n", "e", "o" };
                    const int SUB_PRESETS[2] = { 0, 2 }; /* off (0.0) and default (1.0) */
                    const char *POS_MODES[3] = { "unquantized", "quant_4", "integer" };

                    for (int gi = 0; gi < 5; gi++) {
                        FT_UInt gid = FT_Get_Char_Index(face, SUB_CPS[gi]);
                        if (gid == 0) continue;
                        for (int spi = 0; spi < 2; spi++) {
                            const PresetSpec *pr = &PRESETS[SUB_PRESETS[spi]];
                            for (int pm = 0; pm < 3; pm++) {
                                double xcom[16], energy[16], ink[16];
                                uint64_t hashes[16];
                                for (int ph = 0; ph < n_phases; ph++) {
                                    double dx = (double)ph / (double)n_phases;
                                    double dx_eff = dx;
                                    if (pm == 1) dx_eff = floor(dx * 4.0 + 0.5) / 4.0;
                                    else if (pm == 2) dx_eff = floor(dx + 0.5);
                                    CoverageBmp b = render_ft_glyph(face, gid, ppem, wght, pr->scale_100, dx_eff, NULL, NULL);
                                    ink[ph] = bmp_ink_energy_com(&b, &energy[ph], &xcom[ph]);
                                    hashes[ph] = hash_bitmap_fnv1a(&b);
                                    free(b.cov);
                                }
                                double e_min = energy[0], e_max = energy[0];
                                double i_min = ink[0], i_max = ink[0];
                                double max_com_err = 0.0;
                                int distinct = 0;
                                for (int ph = 0; ph < n_phases; ph++) {
                                    if (energy[ph] < e_min) e_min = energy[ph];
                                    if (energy[ph] > e_max) e_max = energy[ph];
                                    if (ink[ph] < i_min) i_min = ink[ph];
                                    if (ink[ph] > i_max) i_max = ink[ph];
                                    double dx = (double)ph / (double)n_phases;
                                    double cerr = fabs((xcom[ph] - xcom[0]) - dx);
                                    if (cerr > max_com_err) max_com_err = cerr;
                                    int seen = 0;
                                    for (int pj = 0; pj < ph; pj++) {
                                        if (hashes[pj] == hashes[ph]) { seen = 1; break; }
                                    }
                                    if (!seen) distinct++;
                                }
                                double e_swing = (e_max > 1e-6) ? (100.0 * (e_max - e_min) / e_max) : 0.0;
                                double i_swing = (i_max > 1e-6) ? (100.0 * (i_max - i_min) / i_max) : 0.0;
                                for (int ph = 0; ph < n_phases; ph++) {
                                    double dx = (double)ph / (double)n_phases;
                                    double cerr = (xcom[ph] - xcom[0]) - dx;
                                    fprintf(f_sub,
                                        "%s,%.2f,%s,%s,%d,%d,%s,%s,%d,%d,%.6f,"
                                        "%.6f,%.6f,%.6f,%.6f,%016llx,"
                                        "%.4f,%.4f,%d,%.6f\n",
                                        pr->name, pr->strength, cf->id, cf->style, wght, ppem,
                                        SUB_TAGS[gi], POS_MODES[pm], n_phases, ph, dx,
                                        xcom[ph], cerr, energy[ph], ink[ph], (unsigned long long)hashes[ph],
                                        e_swing, i_swing, distinct, max_com_err);
                                }
                            }
                        }
                    }
                }
            }
        }

        FT_Done_Face(face);
    }

    fclose(f_dil);
    fclose(f_hv);
    fclose(f_sub);
    FT_Done_FreeType(lib);

    printf("Wrote Linux Clearstem baseline CSVs to %s/\n", out_dir);
    return 0;
}
