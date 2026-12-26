/*
 * Clearstem Generalized Font Rasterization Diagnostic Suite
 *
 * Evaluates a corpus of fonts (TrueType, CFF/OTF, variable wght axes, and
 * multiple writing systems) across 6 quantitative dimensions:
 *   1. Normalized ink density stability (ink / ppem^2 across 8..32 ppem)
 *   2. Abrupt stem-width / normalized-ink transitions (max single-ppem jump)
 *   3. Counter closure at small sizes (BFS interior-hole preservation @ 10,12,14 ppem)
 *   4. Glyph metric consistency (advance drift vs linearHoriAdvance + CBox clipping)
 *   5. Fractional positioning sensitivity (0.00, 0.25, 0.50, 0.75 px phase sweep @ 14 ppem)
 *   6. Uncached rasterization performance (us/glyph @ 14 ppem)
 *
 * Compares 4 FreeType rendering paths per face:
 *   - native    : FT_LOAD_DEFAULT
 *   - autohint  : FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT
 *   - hintless  : FT_LOAD_NO_HINTING
 *   - clearstem : FT_LOAD_NO_HINTING + truetype/cff no-stem-darkening=0
 */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <time.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_DRIVER_H
#include FT_MODULE_H
#include FT_TRUETYPE_TABLES_H
#include FT_MULTIPLE_MASTERS_H
#include FT_FONT_FORMATS_H

#define NUM_MODES 4
enum { MODE_NATIVE = 0, MODE_AUTOHINT = 1, MODE_HINTLESS = 2, MODE_CLEARSTEM = 3 };
static const char *MODE_NAMES[NUM_MODES] = { "native", "autohint", "hintless", "clearstem" };

typedef struct {
    const char *script;
    uint32_t sample[12];
    int n_sample;
    uint32_t counters[10];
    int n_counters;
} ScriptSet;

static const ScriptSet SCRIPTS[] = {
    { "latin",      { 'H','e','a','n','o','g','s','m','R','M' }, 10,
                    { 'e','o','a','g','8','B','d','p' }, 8 },
    { "cyrillic",   { 0x041D,0x0435,0x0430,0x043D,0x043E,0x0433,0x0441,0x043C,0x0420,0x041C }, 10,
                    { 0x0435,0x043E,0x0430,0x0432,0x0444,0x0434 }, 6 },
    { "greek",      { 0x0397,0x03B5,0x03B1,0x03BD,0x03BF,0x03B3,0x03C3,0x03BC,0x03A1,0x039C }, 10,
                    { 0x03BF,0x03B1,0x03B8,0x03B4,0x03C6,0x03C1 }, 6 },
    { "arabic",     { 0x0627,0x0628,0x062A,0x062D,0x0633,0x0639,0x0641,0x0642,0x0645,0x0648 }, 10,
                    { 0x0645,0x0648,0x0647,0x0642,0x0641 }, 5 },
    { "hebrew",     { 0x05D0,0x05D1,0x05D2,0x05D3,0x05D4,0x05D8,0x05DC,0x05DE,0x05E1,0x05E9 }, 10,
                    { 0x05E1,0x05DD,0x05D8,0x05E4 }, 4 },
    { "devanagari", { 0x0915,0x0917,0x091A,0x091F,0x0924,0x0928,0x092A,0x092C,0x092E,0x0935 }, 10,
                    { 0x0915,0x0917,0x092A,0x092C,0x092E,0x0935 }, 6 },
    { "bengali",    { 0x0995,0x0997,0x099A,0x09A4,0x09A8,0x09AA,0x09AC,0x09AD,0x09AE,0x09B8 }, 10,
                    { 0x0995,0x09AC,0x09AE,0x09AD }, 4 },
    { "gujarati",   { 0x0A95,0x0A97,0x0A9A,0x0AA4,0x0AA8,0x0AAA,0x0AAC,0x0AAE,0x0AB0,0x0AB8 }, 10,
                    { 0x0A95,0x0AAA,0x0AAC,0x0AAE }, 4 },
    { "tamil",      { 0x0B95,0x0B9A,0x0B9F,0x0BA4,0x0BA8,0x0BAA,0x0BAE,0x0BAF,0x0BB0,0x0BB5 }, 10,
                    { 0x0B95,0x0BA4,0x0BAA,0x0BAE }, 4 },
    { "thai",       { 0x0E01,0x0E02,0x0E04,0x0E07,0x0E14,0x0E17,0x0E19,0x0E1B,0x0E21,0x0E2D }, 10,
                    { 0x0E01,0x0E02,0x0E14,0x0E19,0x0E21,0x0E2D }, 6 },
    { "armenian",   { 0x0561,0x0562,0x0563,0x0564,0x0565,0x056F,0x0574,0x0576,0x057D,0x0585 }, 10,
                    { 0x0561,0x0562,0x0564,0x0585 }, 4 },
    { "georgian",   { 0x10D0,0x10D1,0x10D2,0x10D3,0x10D4,0x10D7,0x10DB,0x10DC,0x10DD,0x10E1 }, 10,
                    { 0x10D0,0x10D1,0x10D3,0x10DD }, 4 },
    { "cjk",        { 0x6C38,0x56FD,0x96FB,0x611B,0x9B31,0x6F22,0x8A9E,0x6587,0x5B57,0x660E }, 10,
                    { 0x56FD,0x96FB,0x65E5,0x53E3,0x76EE,0x660E }, 6 },
};

static const ScriptSet *find_script(const char *name) {
    size_t n = sizeof(SCRIPTS) / sizeof(SCRIPTS[0]);
    for (size_t i = 0; i < n; i++) {
        if (strcmp(SCRIPTS[i].script, name) == 0) return &SCRIPTS[i];
    }
    return &SCRIPTS[0];
}

static void set_mode_props(FT_Library lib, int mode, FT_Int32 *out_flags) {
    FT_Bool no_darken = (mode == MODE_CLEARSTEM) ? 0 : 1;
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "cff",      "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "type1",    "no-stem-darkening", &no_darken);
    FT_Property_Set(lib, "t1cid",    "no-stem-darkening", &no_darken);

    switch (mode) {
        case MODE_NATIVE:    *out_flags = FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP; break;
        case MODE_AUTOHINT:  *out_flags = FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT | FT_LOAD_NO_BITMAP; break;
        case MODE_HINTLESS:  *out_flags = FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP; break;
        case MODE_CLEARSTEM: *out_flags = FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP; break;
        default:             *out_flags = FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP; break;
    }
}

/* Count interior open counter pixels (coverage < 128 not reachable from outside border) */
static int count_open_counter_pixels(const FT_Bitmap *bm) {
    int w = (int)bm->width;
    int h = (int)bm->rows;
    if (w <= 2 || h <= 2 || bm->pixel_mode != FT_PIXEL_MODE_GRAY) return 0;

    int pw = w + 2, ph = h + 2;
    size_t total = (size_t)pw * (size_t)ph;
    uint8_t *vis = calloc(total, 1);
    int *qx = malloc(total * sizeof(int));
    int *qy = malloc(total * sizeof(int));
    if (!vis || !qx || !qy) { free(vis); free(qx); free(qy); return 0; }

    int head = 0, tail = 0;
    vis[0] = 1;
    qx[tail] = 0; qy[tail] = 0; tail++;

    const int dx[4] = { 1, -1, 0, 0 };
    const int dy[4] = { 0, 0, 1, -1 };

    while (head < tail) {
        int x = qx[head], y = qy[head];
        head++;
        for (int k = 0; k < 4; k++) {
            int nx = x + dx[k], ny = y + dy[k];
            if (nx < 0 || ny < 0 || nx >= pw || ny >= ph) continue;
            int idx = ny * pw + nx;
            if (vis[idx]) continue;
            uint8_t cov = 0;
            if (nx >= 1 && nx <= w && ny >= 1 && ny <= h) {
                cov = bm->buffer[(ny - 1) * abs(bm->pitch) + (nx - 1)];
            }
            if (cov < 128) {
                vis[idx] = 1;
                qx[tail] = nx; qy[tail] = ny; tail++;
            }
        }
    }

    int interior = 0;
    for (int y = 0; y < h; y++) {
        const uint8_t *row = bm->buffer + y * abs(bm->pitch);
        for (int x = 0; x < w; x++) {
            if (row[x] < 128 && !vis[(y + 1) * pw + (x + 1)]) {
                interior++;
            }
        }
    }

    free(vis); free(qx); free(qy);
    return interior;
}

static double bitmap_ink_and_energy(const FT_Bitmap *bm, double *out_energy) {
    double sum = 0.0, sum_sq = 0.0;
    int w = (int)bm->width, h = (int)bm->rows;
    if (bm->pixel_mode != FT_PIXEL_MODE_GRAY) {
        if (out_energy) *out_energy = 0.0;
        return 0.0;
    }
    for (int y = 0; y < h; y++) {
        const uint8_t *row = bm->buffer + y * abs(bm->pitch);
        for (int x = 0; x < w; x++) {
            double a = row[x] / 255.0;
            sum += a;
            sum_sq += a * a;
        }
    }
    if (out_energy) *out_energy = (sum > 1e-6) ? (sum_sq / sum) : 0.0;
    return sum;
}

static int check_bitmap_clip(const FT_GlyphSlot slot) {
    const FT_Bitmap *bm = &slot->bitmap;
    if (bm->width == 0 || bm->rows == 0) return 0;
    int m_w = (int)((slot->metrics.width + 63) >> 6);
    int m_h = (int)((slot->metrics.height + 63) >> 6);
    /* Allow 2px rasterizer anti-aliasing/floor+ceil margin */
    if ((int)bm->width > m_w + 2 || (int)bm->rows > m_h + 2) return 1;
    return 0;
}

static double now_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1e6 + (double)ts.tv_nsec * 1e-3;
}

static int detect_weight(FT_Face face, int wght_override) {
    if (wght_override > 0) return wght_override;
    TT_OS2 *os2 = (TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    if (os2 && os2->usWeightClass >= 100 && os2->usWeightClass <= 1000) {
        return (int)os2->usWeightClass;
    }
    return (face->style_flags & FT_STYLE_FLAG_BOLD) ? 700 : 400;
}

static int has_tt_bytecode(FT_Face face) {
    FT_ULong len = 0;
    if (FT_Load_Sfnt_Table(face, FT_MAKE_TAG('f','p','g','m'), 0, NULL, &len) == 0 && len > 0)
        return 1;
    if (FT_Load_Sfnt_Table(face, FT_MAKE_TAG('p','r','e','p'), 0, NULL, &len) == 0 && len > 0)
        return 1;
    return 0;
}

static void apply_wght_axis(FT_Face face, int wght_override) {
    if (wght_override <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed *coords = calloc(mm->num_axis, sizeof(FT_Fixed));
    if (!coords) { FT_Done_MM_Var(face->glyph->library, mm); return; }
    for (FT_UInt i = 0; i < mm->num_axis; i++) {
        coords[i] = mm->axis[i].def;
        if (mm->axis[i].tag == FT_MAKE_TAG('w','g','h','t')) {
            FT_Fixed v = (FT_Fixed)(wght_override << 16);
            if (v < mm->axis[i].minimum) v = mm->axis[i].minimum;
            if (v > mm->axis[i].maximum) v = mm->axis[i].maximum;
            coords[i] = v;
        }
    }
    FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
    free(coords);
    FT_Done_MM_Var(face->glyph->library, mm);
}

int main(int argc, char **argv) {
    if (argc < 4) {
        fprintf(stderr, "usage: %s manifest.tsv summary.csv ppem.csv\n", argv[0]);
        return 1;
    }

    FT_Library lib;
    if (FT_Init_FreeType(&lib) != 0) return 2;

    FT_Int maj, min, pat;
    FT_Library_Version(lib, &maj, &min, &pat);
    printf("Clearstem Corpus Benchmark (FreeType %d.%d.%d)\n", maj, min, pat);

    FILE *mf = fopen(argv[1], "r");
    FILE *sum_csv = fopen(argv[2], "w");
    FILE *ppem_csv = fopen(argv[3], "w");
    if (!mf || !sum_csv || !ppem_csv) {
        fprintf(stderr, "Failed to open input/output files\n");
        return 3;
    }

    fprintf(sum_csv,
        "id,label,category,script,driver,has_bytecode,weight,mode,"
        "mean_norm_ink,norm_ink_cv_pct,max_step_pct,worst_step_ppem,cliff_count_10pct,"
        "counters_preserved_10_pct,counters_preserved_12_pct,counters_preserved_14_pct,"
        "counter_area_ratio_12,adv_drift_max_pct,cbox_clip_count,"
        "subpixel_energy_cv_pct,subpixel_energy_swing_pct,us_per_glyph\n");

    fprintf(ppem_csv,
        "id,category,script,driver,has_bytecode,weight,ppem,"
        "norm_native,norm_autohint,norm_hintless,norm_clearstem\n");

    char line[2048];
    int line_no = 0, faces_done = 0;

    while (fgets(line, sizeof(line), mf)) {
        line_no++;
        if (line_no == 1) continue; /* header */
        char *nl = strchr(line, '\n');
        if (nl) *nl = '\0';
        if (line[0] == '\0') continue;

        char *cols[7] = {0};
        char *p = line;
        for (int c = 0; c < 7; c++) {
            cols[c] = p;
            char *tab = strchr(p, '\t');
            if (tab) { *tab = '\0'; p = tab + 1; }
            else break;
        }
        if (!cols[0] || !cols[1] || !cols[5] || !cols[6]) continue;

        const char *fid      = cols[0];
        const char *fpath    = cols[1];
        long        fidx     = strtol(cols[2], NULL, 10);
        int         wght_ovr = (int)strtol(cols[3], NULL, 10);
        const char *cat      = cols[4];
        const char *script   = cols[5];
        const char *label    = cols[6];

        FT_Face face = NULL;
        if (FT_New_Face(lib, fpath, fidx, &face) != 0) {
            fprintf(stderr, "WARN: skip %s (%s)\n", fid, fpath);
            continue;
        }
        apply_wght_axis(face, wght_ovr);

        const char *drv = FT_Get_Font_Format(face);
        if (!drv) drv = "unknown";
        int bytecode = has_tt_bytecode(face);
        int weight = detect_weight(face, wght_ovr);
        const ScriptSet *ss = find_script(script);

        /* Resolve available glyph indices in this face */
        FT_UInt gids[12];
        int ngids = 0;
        for (int i = 0; i < ss->n_sample; i++) {
            FT_UInt gi = FT_Get_Char_Index(face, ss->sample[i]);
            if (gi != 0) gids[ngids++] = gi;
        }
        if (ngids < 4) {
            fprintf(stderr, "WARN: skip %s (only %d/%d glyphs in script %s)\n",
                    fid, ngids, ss->n_sample, script);
            FT_Done_Face(face);
            continue;
        }

        FT_UInt cgids[10];
        int ncgids = 0;
        for (int i = 0; i < ss->n_counters; i++) {
            FT_UInt gi = FT_Get_Char_Index(face, ss->counters[i]);
            if (gi != 0) cgids[ncgids++] = gi;
        }

        /* 1. Sweep 8..32 ppem across all 4 modes */
        const int PP_MIN = 8, PP_MAX = 32;
        const int NP = PP_MAX - PP_MIN + 1;
        double norm_ink[NUM_MODES][32];
        double adv_drift_max[NUM_MODES] = {0};
        int clip_count[NUM_MODES] = {0};

        for (int m = 0; m < NUM_MODES; m++) {
            FT_Int32 flags = 0;
            set_mode_props(lib, m, &flags);
            FT_Set_Transform(face, NULL, NULL);

            for (int pp = PP_MIN; pp <= PP_MAX; pp++) {
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)pp);
                double sum_ink = 0.0;
                for (int i = 0; i < ngids; i++) {
                    if (FT_Load_Glyph(face, gids[i], flags | FT_LOAD_RENDER) != 0) continue;
                    sum_ink += bitmap_ink_and_energy(&face->glyph->bitmap, NULL);
                    clip_count[m] += check_bitmap_clip(face->glyph);
                    if (pp >= 10 && pp <= 24 && face->glyph->linearHoriAdvance > 0) {
                        double lin_px = (double)face->glyph->linearHoriAdvance / 65536.0;
                        double adv_px = (double)face->glyph->advance.x / 64.0;
                        double drift = fabs(adv_px - lin_px) / lin_px * 100.0;
                        if (drift > adv_drift_max[m]) adv_drift_max[m] = drift;
                    }
                }
                norm_ink[m][pp - PP_MIN] = (sum_ink / ngids) / ((double)pp * (double)pp);
            }
        }

        for (int pp = PP_MIN; pp <= PP_MAX; pp++) {
            int k = pp - PP_MIN;
            fprintf(ppem_csv, "%s,%s,%s,%s,%d,%d,%d,%.6f,%.6f,%.6f,%.6f\n",
                    fid, cat, script, drv, bytecode, weight, pp,
                    norm_ink[0][k], norm_ink[1][k], norm_ink[2][k], norm_ink[3][k]);
        }

        /* 2. Counter closure at 10, 12, 14 ppem (reference = hintless open counters) */
        const int c_sizes[3] = { 10, 12, 14 };
        int base_open_cnt[3][10];
        int base_open_area[3] = {0};
        memset(base_open_cnt, 0, sizeof(base_open_cnt));
        {
            FT_Int32 flags = 0;
            set_mode_props(lib, MODE_HINTLESS, &flags);
            for (int si = 0; si < 3; si++) {
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)c_sizes[si]);
                for (int i = 0; i < ncgids; i++) {
                    if (FT_Load_Glyph(face, cgids[i], flags | FT_LOAD_RENDER) == 0) {
                        int op = count_open_counter_pixels(&face->glyph->bitmap);
                        base_open_cnt[si][i] = op;
                        base_open_area[si] += op;
                    }
                }
            }
        }

        /* 3. Per-mode metrics: stability, counters, fractional subpixel sensitivity, perf */
        for (int m = 0; m < NUM_MODES; m++) {
            FT_Int32 flags = 0;
            set_mode_props(lib, m, &flags);

            /* Stability & max step jump */
            double mean = 0.0;
            for (int k = 0; k < NP; k++) mean += norm_ink[m][k];
            mean /= NP;
            double var = 0.0;
            for (int k = 0; k < NP; k++) {
                double d = norm_ink[m][k] - mean;
                var += d * d;
            }
            double cv_pct = (mean > 1e-9) ? (sqrt(var / NP) / mean * 100.0) : 0.0;

            double max_step = 0.0;
            int worst_pp = PP_MIN;
            int cliffs10 = 0;
            for (int k = 0; k < NP - 1; k++) {
                if (norm_ink[m][k] <= 1e-9) continue;
                double step = fabs(norm_ink[m][k + 1] - norm_ink[m][k]) / norm_ink[m][k] * 100.0;
                if (step > max_step) {
                    max_step = step;
                    worst_pp = PP_MIN + k;
                }
                if (step >= 10.0) cliffs10++;
            }

            /* Counter closure @ 10, 12, 14 ppem */
            double pres_pct[3] = { 100.0, 100.0, 100.0 };
            double area_ratio_12 = 1.0;
            for (int si = 0; si < 3; si++) {
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)c_sizes[si]);
                int base_has = 0, mode_has = 0, mode_area = 0;
                for (int i = 0; i < ncgids; i++) {
                    if (base_open_cnt[si][i] <= 0) continue;
                    base_has++;
                    if (FT_Load_Glyph(face, cgids[i], flags | FT_LOAD_RENDER) == 0) {
                        int op = count_open_counter_pixels(&face->glyph->bitmap);
                        if (op > 0) mode_has++;
                        mode_area += op;
                    }
                }
                pres_pct[si] = (base_has > 0) ? (100.0 * mode_has / base_has) : 100.0;
                if (si == 1 && base_open_area[1] > 0) {
                    area_ratio_12 = (double)mode_area / (double)base_open_area[1];
                }
            }

            /* Fractional subpixel positioning sensitivity @ 14 ppem:
             * Measure effective contrast energy E = sum(a^2)/sum(a) variance and
             * peak-to-trough swing across dx = 0.00, 0.25, 0.50, 0.75 px.
             * Thin 1px-snapped stems shimmer severely when shifted by 0.5 px. */
            FT_Set_Pixel_Sizes(face, 0, 14);
            const FT_Pos shifts[4] = { 0, 16, 32, 48 };
            double sum_ecv = 0.0, sum_eswing = 0.0;
            for (int i = 0; i < ngids; i++) {
                double energies[4];
                for (int s = 0; s < 4; s++) {
                    FT_Vector delta = { shifts[s], 0 };
                    FT_Set_Transform(face, NULL, &delta);
                    if (FT_Load_Glyph(face, gids[i], flags | FT_LOAD_RENDER) == 0) {
                        bitmap_ink_and_energy(&face->glyph->bitmap, &energies[s]);
                    } else {
                        energies[s] = 0.0;
                    }
                }
                double emean = 0.25 * (energies[0] + energies[1] + energies[2] + energies[3]);
                double evar = 0.0, emin = energies[0], emax = energies[0];
                for (int s = 0; s < 4; s++) {
                    double d = energies[s] - emean;
                    evar += d * d;
                    if (energies[s] < emin) emin = energies[s];
                    if (energies[s] > emax) emax = energies[s];
                }
                if (emean > 1e-6) sum_ecv += sqrt(evar / 4.0) / emean * 100.0;
                if (emax > 1e-6) sum_eswing += (emax - emin) / emax * 100.0;
            }
            FT_Set_Transform(face, NULL, NULL);
            double subpx_e_cv = sum_ecv / ngids;
            double subpx_e_swing = sum_eswing / ngids;

            /* Uncached rasterization performance @ 14 ppem */
            const int ITERS = 120;
            FT_Set_Pixel_Sizes(face, 0, 14);
            double t0 = now_us();
            for (int it = 0; it < ITERS; it++) {
                for (int i = 0; i < ngids; i++) {
                    FT_Load_Glyph(face, gids[i], flags | FT_LOAD_RENDER);
                }
            }
            double t1 = now_us();
            double us_per_glyph = (t1 - t0) / (double)(ITERS * ngids);

            fprintf(sum_csv,
                "%s,\"%s\",%s,%s,%s,%d,%d,%s,"
                "%.6f,%.3f,%.3f,%d,%d,"
                "%.1f,%.1f,%.1f,%.4f,%.3f,%d,"
                "%.3f,%.3f,%.3f\n",
                fid, label, cat, script, drv, bytecode, weight, MODE_NAMES[m],
                mean, cv_pct, max_step, worst_pp, cliffs10,
                pres_pct[0], pres_pct[1], pres_pct[2],
                area_ratio_12, adv_drift_max[m], clip_count[m],
                subpx_e_cv, subpx_e_swing, us_per_glyph);
        }

        faces_done++;
        FT_Done_Face(face);
    }

    fclose(mf);
    fclose(sum_csv);
    fclose(ppem_csv);
    FT_Done_FreeType(lib);
    printf("Evaluated %d font faces/instances across 4 modes (%d total rows).\n",
           faces_done, faces_done * NUM_MODES);
    return 0;
}
