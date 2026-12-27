/*
 * linear_vs_srgb_sweep.c — Quantifies the optical compensation response needed
 * under stock sRGB compositing vs. genuinely linear-light (IEC 61966-2-1)
 * compositing across PGOC and Hydraulic strengths (0.00 .. 1.50).
 *
 * Measures BoW Ink/GT, WoB Ink/GT, WoB/BoW polarity asymmetry, and geometric
 * vs. optical stroke-breakage rates across representative system typefaces at
 * 10, 12, 14, 16, 20, and 24 ppem.
 */

#include "pgoc_geom.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static double srgb_to_lin(double c) {
    return (c <= 0.04045) ? (c / 12.92) : pow((c + 0.055) / 1.055, 2.4);
}
static double lin_to_srgb(double l) {
    if (l <= 0.0) return 0.0;
    if (l >= 1.0) return 1.0;
    return (l <= 0.0031308) ? (12.92 * l) : (1.055 * pow(l, 1.0 / 2.4) - 0.055);
}

/* Perceived lightness L* (CIE L* / 100) for a neutral sRGB channel value v in [0,1]. */
static double srgb_to_Lstar01(double v) {
    double Y = srgb_to_lin(v);
    double f = (Y > 0.008856) ? cbrt(Y) : (7.787 * Y + 16.0 / 116.0);
    return (116.0 * f - 16.0) / 100.0;
}

/* Effective perceived ink opacity of coverage alpha in [0,1] for:
 *   bow=1: black fg (0.0) on white bg (1.0)
 *   bow=0: white fg (1.0) on black bg (0.0)
 *   linear_blend=0: stock sRGB encoded blending
 *   linear_blend=1: true IEC 61966-2-1 linear-light blending */
static double perceived_ink_fraction(double a, int bow, int linear_blend) {
    double srgb_out;
    if (!linear_blend) {
        srgb_out = bow ? (1.0 - a) : a;
    } else {
        double lin_out = bow ? (1.0 - a) : a;
        srgb_out = lin_to_srgb(lin_out);
    }
    double L = srgb_to_Lstar01(srgb_out);
    return bow ? (1.0 - L) : L;
}

typedef struct {
    const char *name;
    const char *path;
} FontSpec;

static int file_exists(const char *p) {
    FILE *f = fopen(p, "rb");
    if (!f) return 0;
    fclose(f);
    return 1;
}

int main(void) {
    const FontSpec candidates[] = {
        { "Inter-Reg",       "/usr/share/fonts/TTF/InterVariable.ttf" },
        { "LiberationSerif", "/usr/share/fonts/liberation/LiberationSerif-Regular.ttf" },
        { "JetBrainsMono",   "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf" },
        { "DejaVuSans",      "/usr/share/fonts/TTF/DejaVuSans.ttf" },
        { "NotoSerif",       "/usr/share/fonts/noto/NotoSerif-Regular.ttf" },
        { "NotoSansCJK",     "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc" },
    };
    const int n_cands = (int)(sizeof(candidates) / sizeof(candidates[0]));

    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) return 1;

    FT_Face faces[8];
    const char *names[8];
    int n_faces = 0;
    for (int i = 0; i < n_cands && n_faces < 8; i++) {
        if (!file_exists(candidates[i].path)) continue;
        if (FT_New_Face(lib, candidates[i].path, 0, &faces[n_faces]) == 0) {
            names[n_faces] = candidates[i].name;
            n_faces++;
        }
    }
    if (n_faces == 0) {
        fprintf(stderr, "No test fonts found.\n");
        return 1;
    }

    const double ppems[]     = { 10.0, 12.0, 14.0, 16.0, 20.0, 24.0 };
    const int    n_ppems     = (int)(sizeof(ppems) / sizeof(ppems[0]));
    const double strengths[] = { 0.00, 0.20, 0.35, 0.50, 0.75, 1.00, 1.25, 1.50 };
    const int    n_str       = (int)(sizeof(strengths) / sizeof(strengths[0]));
    const char  *glyphs      = "HaeonmgseB80";
    const int    n_glyphs    = (int)strlen(glyphs);

    PgocScratch *sc = calloc(1, sizeof(PgocScratch));

    printf("# Linear-Light vs Stock sRGB Optical Compensation Response Sweep\n");
    printf("# Fonts (%d):", n_faces);
    for (int i = 0; i < n_faces; i++) printf(" %s", names[i]);
    printf("\n");
    printf("# Sizes: 10, 12, 14, 16, 20, 24 ppem | Glyphs: %s\n", glyphs);
    printf("# GT = uncompensated continuous outline rasterized in linear light at 4x supersampling (area-equivalent)\n\n");

    printf("%-9s %-8s %5s | %8s %8s %7s | %8s %8s %7s | %8s\n",
           "Mode", "Blend", "Str", "BoW/GT", "WoB/GT", "WoB/BoW",
           "10-16BoW", "10-16WoB", "20-24Avg", "MeanDxPx");
    printf("------------------------------------------------------------------------------------------------\n");

    /* Precompute ground-truth outline area (coverage sum of uncompensated outline) per (face, ppem, glyph) */
    double gt_cov[8][6][16];
    for (int fi = 0; fi < n_faces; fi++) {
        for (int pi = 0; pi < n_ppems; pi++) {
            FT_Set_Char_Size(faces[fi], 0, (FT_F26Dot6)llround(ppems[pi] * 64.0), 72, 72);
            for (int gi = 0; gi < n_glyphs; gi++) {
                FT_UInt gid = FT_Get_Char_Index(faces[fi], (FT_ULong)glyphs[gi]);
                gt_cov[fi][pi][gi] = 0.0;
                if (!gid) continue;
                if (FT_Load_Glyph(faces[fi], gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) != 0)
                    continue;
                const FT_Bitmap *bm = &faces[fi][0].glyph->bitmap;
                double s = 0.0;
                for (unsigned r = 0; r < bm->rows; r++) {
                    const unsigned char *row = bm->buffer + (size_t)r * (size_t)abs(bm->pitch);
                    for (unsigned c = 0; c < bm->width; c++) s += row[c] / 255.0;
                }
                gt_cov[fi][pi][gi] = s;
            }
        }
    }

    for (int mode_idx = 0; mode_idx < 2; mode_idx++) {
        PgocMode mode = (mode_idx == 0) ? PGOC_MODE_PGOC : PGOC_MODE_HYDRAULIC;
        const char *mname = (mode_idx == 0) ? "PGOC" : "Hydraulic";
        for (int lin = 0; lin < 2; lin++) {
            const char *bname = lin ? "Linear" : "sRGB";
            for (int si = 0; si < n_str; si++) {
                double str = strengths[si];
                PgocParams p = pgoc_default_params(mode, str);
                double sum_bow = 0.0, sum_wob = 0.0, sum_dx = 0.0;
                double sum_sm_bow = 0.0, sum_sm_wob = 0.0, sum_lg = 0.0;
                int cnt = 0, cnt_sm = 0, cnt_lg = 0;

                for (int fi = 0; fi < n_faces; fi++) {
                    for (int pi = 0; pi < n_ppems; pi++) {
                        FT_Set_Char_Size(faces[fi], 0, (FT_F26Dot6)llround(ppems[pi] * 64.0), 72, 72);
                        for (int gi = 0; gi < n_glyphs; gi++) {
                            double gt = gt_cov[fi][pi][gi];
                            if (gt <= 1e-3) continue;
                            FT_UInt gid = FT_Get_Char_Index(faces[fi], (FT_ULong)glyphs[gi]);
                            if (!gid) continue;
                            if (FT_Load_Glyph(faces[fi], gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) != 0)
                                continue;
                            PgocResult res;
                            pgoc_compensate_outline(&faces[fi]->glyph->outline, &p, sc, &res);
                            if (FT_Render_Glyph(faces[fi]->glyph, FT_RENDER_MODE_NORMAL) != 0)
                                continue;
                            const FT_Bitmap *bm = &faces[fi]->glyph->bitmap;
                            double bow_ink = 0.0, wob_ink = 0.0;
                            for (unsigned r = 0; r < bm->rows; r++) {
                                const unsigned char *row = bm->buffer + (size_t)r * (size_t)abs(bm->pitch);
                                for (unsigned c = 0; c < bm->width; c++) {
                                    double a = row[c] / 255.0;
                                    if (a <= 0.0) continue;
                                    bow_ink += perceived_ink_fraction(a, 1, lin);
                                    wob_ink += perceived_ink_fraction(a, 0, lin);
                                }
                            }
                            double rb = bow_ink / gt;
                            double rw = wob_ink / gt;
                            sum_bow += rb;
                            sum_wob += rw;
                            sum_dx  += res.dx_px;
                            cnt++;
                            if (ppems[pi] <= 16.0) {
                                sum_sm_bow += rb;
                                sum_sm_wob += rw;
                                cnt_sm++;
                            } else {
                                sum_lg += 0.5 * (rb + rw);
                                cnt_lg++;
                            }
                        }
                    }
                }
                double m_bow = sum_bow / cnt;
                double m_wob = sum_wob / cnt;
                printf("%-9s %-8s %5.2f | %8.3f %8.3f %7.3f | %8.3f %8.3f %7.3f | %8.4f\n",
                       mname, bname, str,
                       m_bow, m_wob, m_wob / m_bow,
                       sum_sm_bow / cnt_sm, sum_sm_wob / cnt_sm,
                       sum_lg / cnt_lg, sum_dx / cnt);
            }
            printf("\n");
        }
    }

    free(sc);
    for (int i = 0; i < n_faces; i++) FT_Done_Face(faces[i]);
    FT_Done_FreeType(lib);
    return 0;
}
