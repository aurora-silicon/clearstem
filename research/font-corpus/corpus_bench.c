/*
 * Clearstem Generalized Font Rasterization Diagnostic Suite (Hardened Methodology)
 *
 * Evaluates a SHA-256-pinned corpus of fonts (TrueType, CFF/OTF, variable wght
 * axes, and 13 writing systems) using HarfBuzz shaping across 6 dimensions:
 *   1. Normalized ink density stability (ink / ppem^2 across 8..32 ppem)
 *   2. BOTH 10-glyph-average AND worst individual-glyph single-ppem cliffs
 *   3. Exact multi-hole connected-component counter preservation (@ 10,12,14 ppem)
 *   4. Exact bearing + dimension CBox clipping check (0 fudge) + linear advance drift
 *   5. Fractional subpixel contrast-energy swing (E = sum(a^2)/sum(a), dx=0..0.75px)
 *   6. Uncached rasterization performance (us/glyph @ 14 ppem)
 *
 * Explicitly controls no-stem-darkening on ALL 5 FreeType drivers (truetype, cff,
 * type1, t1cid, autofitter) and validates FT_Property_Set() return codes.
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

#include <hb.h>
#include <hb-ft.h>

#define NUM_MODES 4
#define MAX_GLYPHS 24
enum { MODE_NATIVE = 0, MODE_AUTOHINT = 1, MODE_HINTLESS = 2, MODE_CLEARSTEM = 3 };
static const char *MODE_NAMES[NUM_MODES] = { "native", "autohint", "hintless", "clearstem" };

typedef struct {
    const char *script;
    hb_script_t hb_script;
    hb_direction_t hb_dir;
    const char *sample_utf8;     /* Real shaped phrase (contextual forms / ligatures / marks) */
    const char *counters_utf8;   /* Counter-bearing characters/words shaped via HarfBuzz */
} ScriptSpec;

static const ScriptSpec SCRIPTS[] = {
    { "latin",      HB_SCRIPT_LATIN,      HB_DIRECTION_LTR, "HeanogsmRM",         "eoag8Bdp" },
    { "cyrillic",   HB_SCRIPT_CYRILLIC,   HB_DIRECTION_LTR, "НеаногсмРМ",         "еоавфд" },
    { "greek",      HB_SCRIPT_GREEK,      HB_DIRECTION_LTR, "ΗεανογσμΡΜ",         "οαθδφρ" },
    { "arabic",     HB_SCRIPT_ARABIC,     HB_DIRECTION_RTL, "المعرفة والكتابة",   "موهقف" },
    { "hebrew",     HB_SCRIPT_HEBREW,     HB_DIRECTION_RTL, "שלום עולם טוב",      "סםטפ" },
    { "devanagari", HB_SCRIPT_DEVANAGARI, HB_DIRECTION_LTR, "हिन्दी व्याकरण",      "कगपबमव" },
    { "bengali",    HB_SCRIPT_BENGALI,    HB_DIRECTION_LTR, "বাংলা সাহিত্য",       "কবমভ" },
    { "gujarati",   HB_SCRIPT_GUJARATI,   HB_DIRECTION_LTR, "ગુજરાતી ભાષા",       "કપબમ" },
    { "tamil",      HB_SCRIPT_TAMIL,      HB_DIRECTION_LTR, "தமிழ் மொழி",          "கதபம" },
    { "thai",       HB_SCRIPT_THAI,       HB_DIRECTION_LTR, "ภาษาไทยสวยงาม",      "กขดนมอ" },
    { "armenian",   HB_SCRIPT_ARMENIAN,   HB_DIRECTION_LTR, "Հայերեն գիրք",       "աբդօ" },
    { "georgian",   HB_SCRIPT_GEORGIAN,   HB_DIRECTION_LTR, "ქართული ენა",        "აბდო" },
    { "cjk",        HB_SCRIPT_HAN,        HB_DIRECTION_LTR, "永国電愛鬱漢語文字明", "国電日口目明" },
};

static const ScriptSpec *find_script(const char *name) {
    size_t n = sizeof(SCRIPTS) / sizeof(SCRIPTS[0]);
    for (size_t i = 0; i < n; i++) {
        if (strcmp(SCRIPTS[i].script, name) == 0) return &SCRIPTS[i];
    }
    return &SCRIPTS[0];
}

static void check_prop_set(FT_Library lib, const char *mod, const char *prop,
                           const void *val, int required) {
    FT_Error err = FT_Property_Set(lib, mod, prop, val);
    if (err == 0) return;
    if (!required && (err == FT_Err_Missing_Module || err == FT_Err_Missing_Property ||
                      err == FT_Err_Unimplemented_Feature)) {
        return;
    }
    fprintf(stderr, "FATAL: FT_Property_Set(%s, %s) failed with FreeType error 0x%x\n",
            mod, prop, (unsigned)err);
    exit(4);
}

static void set_mode_props(FT_Library lib, int mode, FT_Int32 *out_flags) {
    FT_Bool no_darken = (mode == MODE_CLEARSTEM) ? 0 : 1;
    /* Explicitly control ALL 5 drivers (including autofitter!) and check return codes */
    check_prop_set(lib, "truetype",   "no-stem-darkening", &no_darken, 1);
    check_prop_set(lib, "cff",        "no-stem-darkening", &no_darken, 1);
    check_prop_set(lib, "autofitter", "no-stem-darkening", &no_darken, 1);
    check_prop_set(lib, "type1",      "no-stem-darkening", &no_darken, 0);
    check_prop_set(lib, "t1cid",      "no-stem-darkening", &no_darken, 0);

    switch (mode) {
        case MODE_NATIVE:    *out_flags = FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP; break;
        case MODE_AUTOHINT:  *out_flags = FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT | FT_LOAD_NO_BITMAP; break;
        case MODE_HINTLESS:  *out_flags = FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP; break;
        case MODE_CLEARSTEM: *out_flags = FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP; break;
        default:             *out_flags = FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP; break;
    }
}

/* Shape UTF-8 text via HarfBuzz to obtain unique non-empty glyph IDs (including contextual forms & ligatures) */
static int shape_unique_glyphs(FT_Face face, const ScriptSpec *ss, const char *utf8,
                               FT_UInt *out_gids, int max_gids) {
    FT_Set_Pixel_Sizes(face, 0, 16);
    hb_font_t *hb_font = hb_ft_font_create_referenced(face);
    hb_buffer_t *buf = hb_buffer_create();
    hb_buffer_set_direction(buf, ss->hb_dir);
    hb_buffer_set_script(buf, ss->hb_script);
    hb_buffer_add_utf8(buf, utf8, -1, 0, -1);
    hb_shape(hb_font, buf, NULL, 0);

    unsigned int count = 0;
    hb_glyph_info_t *info = hb_buffer_get_glyph_infos(buf, &count);
    int n = 0;
    for (unsigned int i = 0; i < count && n < max_gids; i++) {
        FT_UInt gi = info[i].codepoint;
        if (gi == 0) continue;
        /* Skip space / empty outline glyphs */
        if (FT_Load_Glyph(face, gi, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP) != 0) continue;
        if (face->glyph->outline.n_points == 0) continue;
        int dup = 0;
        for (int j = 0; j < n; j++) {
            if (out_gids[j] == gi) { dup = 1; break; }
        }
        if (!dup) out_gids[n++] = gi;
    }

    hb_buffer_destroy(buf);
    hb_font_destroy(hb_font);
    return n;
}

/* Count BOTH distinct connected interior counter holes AND total open interior pixel area */
static void count_open_counters(const FT_Bitmap *bm, int *out_holes, int *out_area) {
    *out_holes = 0;
    *out_area = 0;
    int w = (int)bm->width;
    int h = (int)bm->rows;
    if (w <= 2 || h <= 2 || bm->pixel_mode != FT_PIXEL_MODE_GRAY) return;

    int pw = w + 2, ph = h + 2;
    size_t total = (size_t)pw * (size_t)ph;
    uint8_t *vis = calloc(total, 1);
    int *qx = malloc(total * sizeof(int));
    int *qy = malloc(total * sizeof(int));
    if (!vis || !qx || !qy) { free(vis); free(qx); free(qy); return; }

    const int dx[4] = { 1, -1, 0, 0 };
    const int dy[4] = { 0, 0, 1, -1 };

    /* Pass 1: flood-fill exterior open pixels (< 128) from padded border */
    int head = 0, tail = 0;
    vis[0] = 1;
    qx[tail] = 0; qy[tail] = 0; tail++;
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

    /* Pass 2: count distinct 4-connected interior counter components */
    int holes = 0, area = 0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int p_idx = (y + 1) * pw + (x + 1);
            uint8_t cov = bm->buffer[y * abs(bm->pitch) + x];
            if (cov < 128 && !vis[p_idx]) {
                holes++;
                head = 0; tail = 0;
                vis[p_idx] = 2;
                qx[tail] = x; qy[tail] = y; tail++;
                while (head < tail) {
                    int cx = qx[head], cy = qy[head];
                    head++;
                    area++;
                    for (int k = 0; k < 4; k++) {
                        int nx = cx + dx[k], ny = cy + dy[k];
                        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                        int np_idx = (ny + 1) * pw + (nx + 1);
                        if (vis[np_idx]) continue;
                        if (bm->buffer[ny * abs(bm->pitch) + nx] < 128) {
                            vis[np_idx] = 2;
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

/* Exact bearing + dimension CBox check (zero arbitrary pixel fudge):
 * Verifies every non-zero rasterized pixel lies inside the grid-fitted
 * glyph->metrics box [floor(bearingX)..ceil(bearingX+width)] x
 *                    [floor(bearingY-height)..ceil(bearingY)]. */
static int check_exact_bearing_cbox_clip(const FT_GlyphSlot slot) {
    const FT_Bitmap *bm = &slot->bitmap;
    if (bm->width == 0 || bm->rows == 0 || bm->pixel_mode != FT_PIXEL_MODE_GRAY) return 0;

    int min_x = (int)bm->width, max_x = -1, min_y = (int)bm->rows, max_y = -1;
    for (int y = 0; y < (int)bm->rows; y++) {
        const uint8_t *row = bm->buffer + y * abs(bm->pitch);
        for (int x = 0; x < (int)bm->width; x++) {
            if (row[x] > 0) {
                if (x < min_x) min_x = x;
                if (x > max_x) max_x = x;
                if (y < min_y) min_y = y;
                if (y > max_y) max_y = y;
            }
        }
    }
    if (max_x < 0) return 0;

    int bmp_x0 = slot->bitmap_left + min_x;
    int bmp_x1 = slot->bitmap_left + max_x + 1;
    int bmp_y1 = slot->bitmap_top - min_y;
    int bmp_y0 = slot->bitmap_top - (max_y + 1);

    int m_x0 = (int)floor((double)slot->metrics.horiBearingX / 64.0);
    int m_x1 = (int)ceil((double)(slot->metrics.horiBearingX + slot->metrics.width) / 64.0);
    int m_y1 = (int)ceil((double)slot->metrics.horiBearingY / 64.0);
    int m_y0 = (int)floor((double)(slot->metrics.horiBearingY - slot->metrics.height) / 64.0);

    if (bmp_x0 < m_x0 || bmp_x1 > m_x1 || bmp_y0 < m_y0 || bmp_y1 > m_y1) {
        return 1;
    }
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
    printf("Clearstem Hardened Corpus Benchmark (FreeType %d.%d.%d, HarfBuzz %s)\n",
           maj, min, pat, hb_version_string());

    FILE *mf = fopen(argv[1], "r");
    FILE *sum_csv = fopen(argv[2], "w");
    FILE *ppem_csv = fopen(argv[3], "w");
    if (!mf || !sum_csv || !ppem_csv) {
        fprintf(stderr, "Failed to open input/output files\n");
        return 3;
    }

    fprintf(sum_csv,
        "id,label,category,script,driver,has_bytecode,weight,n_shaped_glyphs,mode,"
        "mean_norm_ink,norm_ink_cv_pct,"
        "max_step_pct,worst_step_ppem,cliff_count_10pct,"
        "glyph_max_step_pct,glyph_worst_ppem,glyph_cliff_count_10pct,"
        "counters_preserved_10_pct,counters_preserved_12_pct,counters_preserved_14_pct,"
        "counter_area_ratio_12,adv_drift_max_pct,cbox_clip_count,"
        "subpixel_energy_cv_pct,subpixel_energy_swing_pct,us_per_glyph\n");

    fprintf(ppem_csv,
        "id,category,script,driver,has_bytecode,weight,ppem,"
        "norm_native,norm_autohint,norm_hintless,norm_clearstem\n");

    char line[4096];
    int line_no = 0, faces_done = 0;

    while (fgets(line, sizeof(line), mf)) {
        line_no++;
        if (line_no == 1) continue;
        char *nl = strchr(line, '\n');
        if (nl) *nl = '\0';
        if (line[0] == '\0') continue;

        char *cols[9] = {0};
        char *p = line;
        for (int c = 0; c < 9; c++) {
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
        const ScriptSpec *ss = find_script(script);

        FT_UInt gids[MAX_GLYPHS];
        int ngids = shape_unique_glyphs(face, ss, ss->sample_utf8, gids, 12);
        if (ngids < 4) {
            fprintf(stderr, "WARN: skip %s (only %d shaped glyphs in %s)\n", fid, ngids, script);
            FT_Done_Face(face);
            continue;
        }

        FT_UInt cgids[MAX_GLYPHS];
        int ncgids = shape_unique_glyphs(face, ss, ss->counters_utf8, cgids, 10);

        /* 1. Sweep 8..32 ppem across all 4 modes (track BOTH average and per-glyph norm_ink) */
        const int PP_MIN = 8, PP_MAX = 32;
        const int NP = PP_MAX - PP_MIN + 1;
        double norm_ink[NUM_MODES][32];
        double glyph_norm[NUM_MODES][MAX_GLYPHS][32];
        double adv_drift_max[NUM_MODES] = {0};
        int clip_count[NUM_MODES] = {0};

        for (int m = 0; m < NUM_MODES; m++) {
            FT_Int32 flags = 0;
            set_mode_props(lib, m, &flags);
            FT_Set_Transform(face, NULL, NULL);

            for (int pp = PP_MIN; pp <= PP_MAX; pp++) {
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)pp);
                double inv_area = 1.0 / ((double)pp * (double)pp);
                double sum_ink = 0.0;
                for (int i = 0; i < ngids; i++) {
                    if (FT_Load_Glyph(face, gids[i], flags | FT_LOAD_RENDER) != 0) {
                        glyph_norm[m][i][pp - PP_MIN] = 0.0;
                        continue;
                    }
                    double gink = bitmap_ink_and_energy(&face->glyph->bitmap, NULL);
                    sum_ink += gink;
                    glyph_norm[m][i][pp - PP_MIN] = gink * inv_area;
                    clip_count[m] += check_exact_bearing_cbox_clip(face->glyph);
                    if (pp >= 10 && pp <= 24 && face->glyph->linearHoriAdvance > 0) {
                        double lin_px = (double)face->glyph->linearHoriAdvance / 65536.0;
                        double adv_px = (double)face->glyph->advance.x / 64.0;
                        double drift = fabs(adv_px - lin_px) / lin_px * 100.0;
                        if (drift > adv_drift_max[m]) adv_drift_max[m] = drift;
                    }
                }
                norm_ink[m][pp - PP_MIN] = (sum_ink / ngids) * inv_area;
            }
        }

        for (int pp = PP_MIN; pp <= PP_MAX; pp++) {
            int k = pp - PP_MIN;
            fprintf(ppem_csv, "%s,%s,%s,%s,%d,%d,%d,%.6f,%.6f,%.6f,%.6f\n",
                    fid, cat, script, drv, bytecode, weight, pp,
                    norm_ink[0][k], norm_ink[1][k], norm_ink[2][k], norm_ink[3][k]);
        }

        /* 2. Exact multi-hole counter baseline @ 10, 12, 14 ppem (reference = hintless) */
        const int c_sizes[3] = { 10, 12, 14 };
        int base_holes[3][MAX_GLYPHS];
        int base_total_holes[3] = {0};
        int base_total_area[3] = {0};
        memset(base_holes, 0, sizeof(base_holes));
        {
            FT_Int32 flags = 0;
            set_mode_props(lib, MODE_HINTLESS, &flags);
            for (int si = 0; si < 3; si++) {
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)c_sizes[si]);
                for (int i = 0; i < ncgids; i++) {
                    if (FT_Load_Glyph(face, cgids[i], flags | FT_LOAD_RENDER) == 0) {
                        int h = 0, a = 0;
                        count_open_counters(&face->glyph->bitmap, &h, &a);
                        base_holes[si][i] = h;
                        base_total_holes[si] += h;
                        base_total_area[si] += a;
                    }
                }
            }
        }

        /* 3. Per-mode metrics */
        for (int m = 0; m < NUM_MODES; m++) {
            FT_Int32 flags = 0;
            set_mode_props(lib, m, &flags);

            /* Average normalized ink stability + cliffs */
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
            int worst_pp = PP_MIN, cliffs10 = 0;
            for (int k = 0; k < NP - 1; k++) {
                if (norm_ink[m][k] <= 1e-9) continue;
                double step = fabs(norm_ink[m][k + 1] - norm_ink[m][k]) / norm_ink[m][k] * 100.0;
                if (step > max_step) { max_step = step; worst_pp = PP_MIN + k; }
                if (step >= 10.0) cliffs10++;
            }

            /* Individual-glyph worst discontinuity (no averaging hiding regressions!) */
            double g_max_step = 0.0;
            int g_worst_pp = PP_MIN, g_cliffs10 = 0;
            for (int i = 0; i < ngids; i++) {
                for (int k = 0; k < NP - 1; k++) {
                    double v0 = glyph_norm[m][i][k];
                    double v1 = glyph_norm[m][i][k + 1];
                    if (v0 <= 1e-9) continue;
                    double step = fabs(v1 - v0) / v0 * 100.0;
                    if (step > g_max_step) { g_max_step = step; g_worst_pp = PP_MIN + k; }
                    if (step >= 10.0) g_cliffs10++;
                }
            }

            /* Multi-hole counter preservation @ 10, 12, 14 ppem */
            double pres_pct[3] = { 100.0, 100.0, 100.0 };
            double area_ratio_12 = 1.0;
            for (int si = 0; si < 3; si++) {
                FT_Set_Pixel_Sizes(face, 0, (FT_UInt)c_sizes[si]);
                int kept_holes = 0, mode_area = 0;
                for (int i = 0; i < ncgids; i++) {
                    int bh = base_holes[si][i];
                    if (bh <= 0) continue;
                    if (FT_Load_Glyph(face, cgids[i], flags | FT_LOAD_RENDER) == 0) {
                        int h = 0, a = 0;
                        count_open_counters(&face->glyph->bitmap, &h, &a);
                        kept_holes += (h < bh) ? h : bh;
                        mode_area += a;
                    }
                }
                pres_pct[si] = (base_total_holes[si] > 0)
                    ? (100.0 * kept_holes / base_total_holes[si])
                    : 100.0;
                if (si == 1 && base_total_area[1] > 0) {
                    area_ratio_12 = (double)mode_area / (double)base_total_area[1];
                }
            }

            /* Fractional subpixel contrast-energy variation @ 14 ppem */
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
                "%s,\"%s\",%s,%s,%s,%d,%d,%d,%s,"
                "%.6f,%.3f,%.3f,%d,%d,%.3f,%d,%d,"
                "%.1f,%.1f,%.1f,%.4f,%.3f,%d,"
                "%.3f,%.3f,%.3f\n",
                fid, label, cat, script, drv, bytecode, weight, ngids, MODE_NAMES[m],
                mean, cv_pct,
                max_step, worst_pp, cliffs10,
                g_max_step, g_worst_pp, g_cliffs10,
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
