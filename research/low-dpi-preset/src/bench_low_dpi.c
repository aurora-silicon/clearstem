#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_DRIVER_H
#include FT_LCD_FILTER_H
#include FT_OUTLINE_H
#include FT_GLYPH_H
#include <hb.h>
#include <hb-ft.h>

typedef struct {
    const char *name;
    const char *path;
    const char *sample_utf8;
    int is_rtl;
    const char *script_label;
} font_spec_t;

static const font_spec_t FONTS[] = {
    {
        "Adwaita Sans",
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        "Hamburgefonstiv aeog08 125% Niri Noctalia",
        0,
        "Latin"
    },
    {
        "Noto Serif",
        "/usr/share/fonts/noto/NotoSerif-Regular.ttf",
        "Hamburgefonstiv aeog08 Typography 142 PPI",
        0,
        "Latin"
    },
    {
        "JetBrainsMono Nerd Font",
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "fn main() { let x = 0x8a; /* != >= */ }",
        0,
        "Latin/Mono"
    },
    {
        "Noto Sans Arabic",
        "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
        "\xd8\xa7\xd9\x84\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85 \xd8\xb9\xd9\x84\xd9\x8a\xd9\x83\xd9\x85 \xd8\xa7\xd9\x84\xd8\xb9\xd8\xb1\xd8\xa8\xd9\x8a\xd8\xa9 \xd9\x85\xd9\x87\xd8\xb9\xd9\x81\xd9\x82",
        1,
        "Arabic"
    },
};
#define NUM_FONTS (sizeof(FONTS) / sizeof(FONTS[0]))

static const double PPEMS[] = { 13.33, 15.0, 16.67, 17.5, 18.33, 20.0 };
#define NUM_PPEMS (sizeof(PPEMS) / sizeof(PPEMS[0]))

static uint64_t fnv1a_bitmap(const FT_Bitmap *bm) {
    uint64_t h = 14695981039346656037ULL;
    unsigned int y, x;
    int stride = bm->pitch < 0 ? -bm->pitch : bm->pitch;
    for (y = 0; y < bm->rows; y++) {
        const unsigned char *row = bm->buffer + (size_t)y * (size_t)stride;
        for (x = 0; x < bm->width; x++) {
            h ^= row[x];
            h *= 1099511628211ULL;
        }
    }
    return h;
}

static double bitmap_ink_sum(const FT_Bitmap *bm) {
    double sum = 0.0;
    unsigned int y, x;
    int stride = bm->pitch < 0 ? -bm->pitch : bm->pitch;
    for (y = 0; y < bm->rows; y++) {
        const unsigned char *row = bm->buffer + (size_t)y * (size_t)stride;
        for (x = 0; x < bm->width; x++) {
            sum += row[x] / 255.0;
        }
    }
    if (bm->pixel_mode == FT_PIXEL_MODE_LCD)
        sum /= 3.0;
    return sum;
}

/* Measure horizontal-bar sharpness (vertical edge gradient energy ratio:
 * fraction of active vertical transitions with steep step > 0.75) and
 * peak-to-mean contrast of non-zero pixels. */
static void analyze_gray_bitmap(const FT_Bitmap *bm,
                                double *out_ink,
                                double *out_mean_nonzero,
                                double *out_horiz_sharpness,
                                double *out_vert_sharpness,
                                double *out_full_cov_frac) {
    int w = (int)bm->width;
    int h = (int)bm->rows;
    int stride = bm->pitch < 0 ? -bm->pitch : bm->pitch;
    double ink = 0.0;
    int nz = 0, full = 0;
    double vy_sum = 0.0, vy_sq = 0.0;
    double vx_sum = 0.0, vx_sq = 0.0;

    for (int y = 0; y < h; y++) {
        const unsigned char *row = bm->buffer + (size_t)y * (size_t)stride;
        for (int x = 0; x < w; x++) {
            double v = row[x] / 255.0;
            ink += v;
            if (row[x] > 0) nz++;
            if (row[x] >= 240) full++;

            double up = (y > 0) ? (bm->buffer[(size_t)(y - 1) * (size_t)stride + x] / 255.0) : 0.0;
            double lf = (x > 0) ? (row[x - 1] / 255.0) : 0.0;
            double dy = fabs(v - up);
            double dx = fabs(v - lf);
            vy_sum += dy;
            vy_sq += dy * dy;
            vx_sum += dx;
            vx_sq += dx * dx;
        }
    }
    /* Bottom & right boundary transitions */
    if (h > 0) {
        const unsigned char *last = bm->buffer + (size_t)(h - 1) * (size_t)stride;
        for (int x = 0; x < w; x++) {
            double v = last[x] / 255.0;
            vy_sum += v;
            vy_sq += v * v;
        }
    }
    if (w > 0) {
        for (int y = 0; y < h; y++) {
            double v = bm->buffer[(size_t)y * (size_t)stride + (w - 1)] / 255.0;
            vx_sum += v;
            vx_sq += v * v;
        }
    }

    *out_ink = ink;
    *out_mean_nonzero = nz > 0 ? (ink / nz) : 0.0;
    /* Ratio sum(d^2)/sum(d) in [0,1]: 1.0 = razor-sharp 0->1 binary edge, 0.5 = 2px fuzzy edge */
    *out_horiz_sharpness = vy_sum > 1e-9 ? (vy_sq / vy_sum) : 0.0;
    *out_vert_sharpness = vx_sum > 1e-9 ? (vx_sq / vx_sum) : 0.0;
    *out_full_cov_frac = nz > 0 ? ((double)full / (double)nz) : 0.0;
}

/* Measure LCD chromatic fringing and effective luminance sharpness */
static void analyze_lcd_bitmap(const FT_Bitmap *bm,
                               double *out_ink,
                               double *out_fringe_mean,
                               double *out_fringe_max,
                               double *out_vert_sharpness,
                               double *out_horiz_sharpness) {
    int pw = (int)(bm->width / 3);
    int h = (int)bm->rows;
    int stride = bm->pitch < 0 ? -bm->pitch : bm->pitch;
    double ink = 0.0;
    double fringe_sum = 0.0;
    double fringe_max = 0.0;
    int active_px = 0;
    double vy_sum = 0.0, vy_sq = 0.0;
    double vx_sum = 0.0, vx_sq = 0.0;

    for (int y = 0; y < h; y++) {
        const unsigned char *row = bm->buffer + (size_t)y * (size_t)stride;
        for (int x = 0; x < pw; x++) {
            double r = row[x * 3 + 0] / 255.0;
            double g = row[x * 3 + 1] / 255.0;
            double b = row[x * 3 + 2] / 255.0;
            double lum = (r + g + b) / 3.0;
            ink += lum;
            if (r > 0.0 || g > 0.0 || b > 0.0) {
                double fr = fmax(fmax(fabs(r - g), fabs(g - b)), fabs(r - b));
                fringe_sum += fr;
                if (fr > fringe_max) fringe_max = fr;
                active_px++;
            }
            /* Subpixel-resolution vertical edge sharpness (3x horizontal grid) */
            for (int c = 0; c < 3; c++) {
                int sx = x * 3 + c;
                double v = row[sx] / 255.0;
                double lf = (sx > 0) ? (row[sx - 1] / 255.0) : 0.0;
                double dx = fabs(v - lf);
                vx_sum += dx;
                vx_sq += dx * dx;
            }
            double up = 0.0;
            if (y > 0) {
                const unsigned char *urow = bm->buffer + (size_t)(y - 1) * (size_t)stride;
                up = (urow[x * 3 + 0] + urow[x * 3 + 1] + urow[x * 3 + 2]) / (3.0 * 255.0);
            }
            double dy = fabs(lum - up);
            vy_sum += dy;
            vy_sq += dy * dy;
        }
    }

    *out_ink = ink;
    *out_fringe_mean = active_px > 0 ? (fringe_sum / active_px) : 0.0;
    *out_fringe_max = fringe_max;
    *out_horiz_sharpness = vy_sum > 1e-9 ? (vy_sq / vy_sum) : 0.0;
    *out_vert_sharpness = vx_sum > 1e-9 ? (vx_sq / vx_sum) : 0.0;
}

static void set_ft_props(FT_Library lib,
                         FT_Bool af_no_darken,
                         FT_Bool tt_no_darken,
                         const FT_Int params[8]) {
    FT_Property_Set(lib, "autofitter", "no-stem-darkening", &af_no_darken);
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &tt_no_darken);
    FT_Property_Set(lib, "autofitter", "darkening-parameters", params);
    FT_Property_Set(lib, "truetype", "darkening-parameters", params);
}

static void run_active_path_audit(FILE *out) {
    static const FT_Int DEFAULT_PARAMS[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };
    fprintf(out, "font,script,hint_mode,render_mode,af_darken,tt_darken,ink_sum,delta_vs_off_pct,bitmap_hash,active_driver\n");

    struct { const char *name; FT_Int32 flags; } modes[] = {
        { "hintnone",   FT_LOAD_NO_HINTING },
        { "hintslight", FT_LOAD_TARGET_LIGHT },
        { "hintfull",   FT_LOAD_DEFAULT },
    };
    struct { const char *name; FT_Render_Mode rmode; FT_Int32 extra_flag; } rmodes[] = {
        { "gray", FT_RENDER_MODE_NORMAL, 0 },
        { "lcd",  FT_RENDER_MODE_LCD,    FT_LOAD_TARGET_LCD },
    };

    for (size_t fi = 0; fi < NUM_FONTS; fi++) {
        FT_Library lib;
        FT_Face face;
        FT_Init_FreeType(&lib);
        FT_Library_SetLcdFilter(lib, FT_LCD_FILTER_DEFAULT);
        if (FT_New_Face(lib, FONTS[fi].path, 0, &face) != 0) {
            fprintf(stderr, "Failed to open %s\n", FONTS[fi].path);
            FT_Done_FreeType(lib);
            continue;
        }
        /* Pick representative glyph: 'e' for Latin, U+0645 (meem) for Arabic */
        FT_ULong cp = FONTS[fi].is_rtl ? 0x0645 : 'e';
        FT_UInt gid = FT_Get_Char_Index(face, cp);
        /* 16.67 ppem = 10pt @ 125% (120 DPI) */
        FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(16.67 * 64.0), 72, 72);

        for (size_t mi = 0; mi < 3; mi++) {
            for (size_t ri = 0; ri < 2; ri++) {
                /* Note: FT_LOAD_TARGET_LIGHT and FT_LOAD_TARGET_LCD share the target bits!
                 * In FreeType, FT_LOAD_TARGET_LIGHT overrides LCD target, then FT_Render_Glyph(LCD) renders LCD.
                 */
                FT_Int32 lf = modes[mi].flags;
                if (ri == 1 && mi == 2) lf |= FT_LOAD_TARGET_LCD;

                double base_ink = 0.0;
                uint64_t base_hash = 0;
                uint64_t af_hash = 0, tt_hash = 0;

                for (int combo = 0; combo < 4; combo++) {
                    int af_on = (combo & 1) != 0;
                    int tt_on = (combo & 2) != 0;
                    set_ft_props(lib, af_on ? 0 : 1, tt_on ? 0 : 1, DEFAULT_PARAMS);

                    FT_Load_Glyph(face, gid, lf);
                    FT_Render_Glyph(face->glyph, rmodes[ri].rmode);
                    double ink = bitmap_ink_sum(&face->glyph->bitmap);
                    uint64_t h = fnv1a_bitmap(&face->glyph->bitmap);

                    if (combo == 0) { base_ink = ink; base_hash = h; }
                    if (combo == 1) af_hash = h;
                    if (combo == 2) tt_hash = h;

                    const char *active = "none";
                    if (combo == 0) active = "baseline_off";
                    else if (combo == 1) active = (h != base_hash) ? "autofitter_active" : "no_effect";
                    else if (combo == 2) active = (h != base_hash) ? "truetype_active" : "no_effect";
                    else {
                        if (h != base_hash && h == af_hash && tt_hash == base_hash) active = "autofitter_only_no_double";
                        else if (h != base_hash && h == tt_hash && af_hash == base_hash) active = "truetype_only_no_double";
                        else if (h == base_hash) active = "neither_active";
                        else active = "BOTH_ACTIVE_DOUBLE_COMPENSATION";
                    }

                    double dpct = base_ink > 1e-9 ? ((ink - base_ink) / base_ink * 100.0) : 0.0;
                    fprintf(out, "%s,%s,%s,%s,%d,%d,%.4f,%+.2f,%016llx,%s\n",
                            FONTS[fi].name, FONTS[fi].script_label,
                            modes[mi].name, rmodes[ri].name,
                            af_on, tt_on, ink, dpct,
                            (unsigned long long)h, active);
                }
            }
        }
        FT_Done_Face(face);
        FT_Done_FreeType(lib);
    }
}

/* Measure full shaped string metrics & rendering across ppem and presets */
static void run_preset_comparison(FILE *out) {
    static const FT_Int PARAMS_DEFAULT[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };
    static const FT_Int PARAMS_LIGHT[8]   = { 500, 250, 1000, 175, 1667, 125, 2333, 0 };

    fprintf(out,
            "font,script,ppem,config,hint_mode,aa_mode,darkening,mean_ink_per_glyph,"
            "mean_nonzero_cov,full_cov_frac,horiz_sharpness,vert_sharpness,"
            "phase_ink_cv_pct,lcd_fringe_mean,lcd_fringe_max,"
            "max_x_adv_err_vs_unhinted_px,sum_x_adv_err_vs_unhinted_px\n");

    struct {
        const char *name;
        const char *hint_label;
        const char *aa_label;
        const char *dark_label;
        FT_Int32 load_flags;
        FT_Render_Mode rmode;
        FT_LcdFilter lcd_filter;
        FT_Bool af_no_darken;
        FT_Bool tt_no_darken;
        const FT_Int *params;
    } configs[] = {
        { "stock_hintnone_gray",         "hintnone",   "gray",     "off",        FT_LOAD_NO_HINTING,   FT_RENDER_MODE_NORMAL, FT_LCD_FILTER_NONE,    1, 1, PARAMS_DEFAULT },
        { "stock_hintslight_gray",       "hintslight", "gray",     "off",        FT_LOAD_TARGET_LIGHT, FT_RENDER_MODE_NORMAL, FT_LCD_FILTER_NONE,    1, 1, PARAMS_DEFAULT },
        { "hintnone_tt_default_gray",    "hintnone",   "gray",     "tt_default", FT_LOAD_NO_HINTING,   FT_RENDER_MODE_NORMAL, FT_LCD_FILTER_NONE,    1, 0, PARAMS_DEFAULT },
        { "hintnone_tt_light_gray",      "hintnone",   "gray",     "tt_light",   FT_LOAD_NO_HINTING,   FT_RENDER_MODE_NORMAL, FT_LCD_FILTER_NONE,    1, 0, PARAMS_LIGHT   },
        { "hintslight_af_default_gray",  "hintslight", "gray",     "af_default", FT_LOAD_TARGET_LIGHT, FT_RENDER_MODE_NORMAL, FT_LCD_FILTER_NONE,    0, 0, PARAMS_DEFAULT },
        { "hintslight_af_light_gray",    "hintslight", "gray",     "af_light",   FT_LOAD_TARGET_LIGHT, FT_RENDER_MODE_NORMAL, FT_LCD_FILTER_NONE,    0, 0, PARAMS_LIGHT   },
        { "stock_hintslight_lcd_def",    "hintslight", "lcd_def",  "off",        FT_LOAD_TARGET_LIGHT, FT_RENDER_MODE_LCD,    FT_LCD_FILTER_DEFAULT, 1, 1, PARAMS_DEFAULT },
        { "hintslight_af_def_lcd_def",   "hintslight", "lcd_def",  "af_default", FT_LOAD_TARGET_LIGHT, FT_RENDER_MODE_LCD,    FT_LCD_FILTER_DEFAULT, 0, 0, PARAMS_DEFAULT },
        { "hintslight_af_light_lcd_lgt", "hintslight", "lcd_lgt",  "af_light",   FT_LOAD_TARGET_LIGHT, FT_RENDER_MODE_LCD,    FT_LCD_FILTER_LIGHT,   0, 0, PARAMS_LIGHT   },
        { "hintnone_tt_def_lcd_def",     "hintnone",   "lcd_def",  "tt_default", FT_LOAD_NO_HINTING,   FT_RENDER_MODE_LCD,    FT_LCD_FILTER_DEFAULT, 1, 0, PARAMS_DEFAULT },
        { "hintnone_tt_light_lcd_lgt",   "hintnone",   "lcd_lgt",  "tt_light",   FT_LOAD_NO_HINTING,   FT_RENDER_MODE_LCD,    FT_LCD_FILTER_LIGHT,   1, 0, PARAMS_LIGHT   },
    };
    size_t n_cfg = sizeof(configs) / sizeof(configs[0]);

    for (size_t fi = 0; fi < NUM_FONTS; fi++) {
        FT_Library lib;
        FT_Face face;
        FT_Init_FreeType(&lib);
        if (FT_New_Face(lib, FONTS[fi].path, 0, &face) != 0) {
            FT_Done_FreeType(lib);
            continue;
        }

        for (size_t pi = 0; pi < NUM_PPEMS; pi++) {
            double ppem = PPEMS[pi];
            FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);

            /* Shape sample text with HarfBuzz using unhinted design metrics */
            hb_font_t *hb_font = hb_ft_font_create_referenced(face);
            hb_ft_font_set_load_flags(hb_font, FT_LOAD_NO_HINTING);
            hb_buffer_t *buf = hb_buffer_create();
            hb_buffer_add_utf8(buf, FONTS[fi].sample_utf8, -1, 0, -1);
            hb_buffer_guess_segment_properties(buf);
            hb_shape(hb_font, buf, NULL, 0);

            unsigned int n_glyphs = 0;
            hb_glyph_info_t *ginfo = hb_buffer_get_glyph_infos(buf, &n_glyphs);

            /* Record exact unrounded linear horizontal advances */
            double *ref_adv = calloc(n_glyphs, sizeof(double));
            for (unsigned int g = 0; g < n_glyphs; g++) {
                FT_Load_Glyph(face, ginfo[g].codepoint, FT_LOAD_NO_HINTING);
                ref_adv[g] = face->glyph->linearHoriAdvance / 65536.0;
            }

            for (size_t ci = 0; ci < n_cfg; ci++) {
                FT_Library clib;
                FT_Face cface;
                FT_Init_FreeType(&clib);
                set_ft_props(clib, configs[ci].af_no_darken, configs[ci].tt_no_darken, configs[ci].params);
                FT_Library_SetLcdFilter(clib, configs[ci].lcd_filter);
                if (FT_New_Face(clib, FONTS[fi].path, 0, &cface) != 0) {
                    FT_Done_FreeType(clib);
                    continue;
                }
                FT_Set_Char_Size(cface, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);

                double tot_ink = 0.0, tot_mnz = 0.0, tot_full = 0.0;
                double tot_hs = 0.0, tot_vs = 0.0;
                double tot_fmean = 0.0, max_fmax = 0.0;
                int rendered = 0;
                double max_adv_err = 0.0, sum_adv_err = 0.0;

                for (unsigned int g = 0; g < n_glyphs; g++) {
                    FT_UInt gid = ginfo[g].codepoint;
                    FT_Load_Glyph(cface, gid, configs[ci].load_flags);

                    /* Compare linearHoriAdvance (unrounded layout advance) vs ref_adv.
                     * Note: linearHoriAdvance is what Cairo/Pango/HarfBuzz use with HINT_METRICS_OFF! */
                    double lin_adv = cface->glyph->linearHoriAdvance / 65536.0;
                    double err = fabs(lin_adv - ref_adv[g]);
                    if (err > max_adv_err) max_adv_err = err;
                    sum_adv_err += err;

                    FT_Render_Glyph(cface->glyph, configs[ci].rmode);
                    if (cface->glyph->bitmap.width == 0 || cface->glyph->bitmap.rows == 0)
                        continue;

                    if (configs[ci].rmode == FT_RENDER_MODE_NORMAL) {
                        double ink, mnz, hs, vs, fc;
                        analyze_gray_bitmap(&cface->glyph->bitmap, &ink, &mnz, &hs, &vs, &fc);
                        tot_ink += ink;
                        tot_mnz += mnz;
                        tot_full += fc;
                        tot_hs += hs;
                        tot_vs += vs;
                    } else {
                        double ink, fm, fx, vs, hs;
                        analyze_lcd_bitmap(&cface->glyph->bitmap, &ink, &fm, &fx, &vs, &hs);
                        tot_ink += ink;
                        tot_hs += hs;
                        tot_vs += vs;
                        tot_fmean += fm;
                        if (fx > max_fmax) max_fmax = fx;
                    }
                    rendered++;
                }

                /* Measure subpixel phase stability (CV of ink across 8 fractional X phases)
                 * on representative glyph ('e' or Arabic meem) */
                FT_ULong rep_cp = FONTS[fi].is_rtl ? 0x0645 : 'e';
                FT_UInt rep_gid = FT_Get_Char_Index(cface, rep_cp);
                double phase_inks[8];
                double pmean = 0.0;
                for (int ph = 0; ph < 8; ph++) {
                    FT_Vector delta = { (FT_Pos)(ph * 8), 0 };
                    FT_Set_Transform(cface, NULL, &delta);
                    FT_Load_Glyph(cface, rep_gid, configs[ci].load_flags);
                    FT_Render_Glyph(cface->glyph, configs[ci].rmode);
                    phase_inks[ph] = bitmap_ink_sum(&cface->glyph->bitmap);
                    pmean += phase_inks[ph];
                }
                FT_Set_Transform(cface, NULL, NULL);
                pmean /= 8.0;
                double pvar = 0.0;
                for (int ph = 0; ph < 8; ph++) {
                    double d = phase_inks[ph] - pmean;
                    pvar += d * d;
                }
                double pcv = pmean > 1e-9 ? (sqrt(pvar / 8.0) / pmean * 100.0) : 0.0;

                FT_Done_Face(cface);
                FT_Done_FreeType(clib);

                double denom = rendered > 0 ? (double)rendered : 1.0;
                fprintf(out, "%s,%s,%.2f,%s,%s,%s,%s,%.3f,%.4f,%.4f,%.4f,%.4f,%.3f,%.4f,%.4f,%.6f,%.6f\n",
                        FONTS[fi].name, FONTS[fi].script_label, ppem,
                        configs[ci].name, configs[ci].hint_label,
                        configs[ci].aa_label, configs[ci].dark_label,
                        tot_ink / denom,
                        tot_mnz / denom,
                        tot_full / denom,
                        tot_hs / denom,
                        tot_vs / denom,
                        pcv,
                        tot_fmean / denom,
                        max_fmax,
                        max_adv_err,
                        sum_adv_err);
            }

            free(ref_adv);
            hb_buffer_destroy(buf);
            hb_font_destroy(hb_font);
        }

        FT_Done_Face(face);
        FT_Done_FreeType(lib);
    }
}

/* Measure counter preservation on closed-counter glyphs (e, a, o, g, 0, 8, Arabic meem/ha/qaf) */
static void run_counter_audit(FILE *out) {
    static const FT_Int PARAMS_DEFAULT[8] = { 500, 325, 1000, 250, 1667, 200, 2333, 0 };
    static const FT_Int PARAMS_LIGHT[8]   = { 500, 250, 1000, 175, 1667, 125, 2333, 0 };
    fprintf(out, "font,ppem,glyph_cp,config,min_interior_cov,open_interior_px,ink_sum\n");

    struct { const char *name; FT_Int32 lf; FT_Bool af_nd; FT_Bool tt_nd; const FT_Int *p; } cfgs[] = {
        { "stock_hintnone",        FT_LOAD_NO_HINTING,   1, 1, PARAMS_DEFAULT },
        { "hintnone_tt_default",   FT_LOAD_NO_HINTING,   1, 0, PARAMS_DEFAULT },
        { "hintnone_tt_light",     FT_LOAD_NO_HINTING,   1, 0, PARAMS_LIGHT   },
        { "hintslight_af_default", FT_LOAD_TARGET_LIGHT, 0, 0, PARAMS_DEFAULT },
        { "hintslight_af_light",   FT_LOAD_TARGET_LIGHT, 0, 0, PARAMS_LIGHT   },
    };

    for (size_t fi = 0; fi < NUM_FONTS; fi++) {
        FT_Library lib;
        FT_Face face;
        FT_Init_FreeType(&lib);
        if (FT_New_Face(lib, FONTS[fi].path, 0, &face) != 0) {
            FT_Done_FreeType(lib);
            continue;
        }
        FT_ULong cps_latin[] = { 'e', 'a', 'o', 'g', '0', '8' };
        FT_ULong cps_arab[]  = { 0x0645, 0x0647, 0x0642, 0x0641 };
        const FT_ULong *cps = FONTS[fi].is_rtl ? cps_arab : cps_latin;
        size_t ncps = FONTS[fi].is_rtl ? 4 : 6;

        for (size_t pi = 0; pi < NUM_PPEMS; pi++) {
            double ppem = PPEMS[pi];
            FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);
            for (size_t gi = 0; gi < ncps; gi++) {
                FT_UInt gid = FT_Get_Char_Index(face, cps[gi]);
                if (!gid) continue;
                for (size_t ci = 0; ci < 5; ci++) {
                    FT_Library clib;
                    FT_Face cface;
                    FT_Init_FreeType(&clib);
                    set_ft_props(clib, cfgs[ci].af_nd, cfgs[ci].tt_nd, cfgs[ci].p);
                    if (FT_New_Face(clib, FONTS[fi].path, 0, &cface) != 0) {
                        FT_Done_FreeType(clib);
                        continue;
                    }
                    FT_Set_Char_Size(cface, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);
                    FT_UInt cgid = FT_Get_Char_Index(cface, cps[gi]);
                    FT_Load_Glyph(cface, cgid, cfgs[ci].lf);
                    FT_Render_Glyph(cface->glyph, FT_RENDER_MODE_NORMAL);
                    FT_Bitmap *bm = &cface->glyph->bitmap;
                    int w = (int)bm->width, h = (int)bm->rows;
                    int stride = bm->pitch < 0 ? -bm->pitch : bm->pitch;
                    /* Flood-fill exterior background (< 128) from borders to find interior counter pixels */
                    unsigned char *vis = calloc((size_t)(w * h + 1), 1);
                    int *qx = malloc((size_t)(w * h + 1) * sizeof(int));
                    int *qy = malloc((size_t)(w * h + 1) * sizeof(int));
                    int qh = 0, qt = 0;
                    for (int y = 0; y < h; y++) {
                        for (int x = 0; x < w; x++) {
                            if (x == 0 || y == 0 || x == w - 1 || y == h - 1) {
                                if (bm->buffer[(size_t)y * stride + x] < 128 && !vis[y * w + x]) {
                                    vis[y * w + x] = 1;
                                    qx[qt] = x; qy[qt] = y; qt++;
                                }
                            }
                        }
                    }
                    const int dx[4] = {1, -1, 0, 0}, dy[4] = {0, 0, 1, -1};
                    while (qh < qt) {
                        int cx = qx[qh], cy = qy[qh]; qh++;
                        for (int d = 0; d < 4; d++) {
                            int nx = cx + dx[d], ny = cy + dy[d];
                            if (nx >= 0 && nx < w && ny >= 0 && ny < h && !vis[ny * w + nx]) {
                                if (bm->buffer[(size_t)ny * stride + nx] < 128) {
                                    vis[ny * w + nx] = 1;
                                    qx[qt] = nx; qy[qt] = ny; qt++;
                                }
                            }
                        }
                    }
                    int open_px = 0;
                    int min_cov = 255;
                    for (int y = 1; y < h - 1; y++) {
                        for (int x = 1; x < w - 1; x++) {
                            unsigned char v = bm->buffer[(size_t)y * stride + x];
                            if (!vis[y * w + x] && v < 128) {
                                open_px++;
                                if (v < min_cov) min_cov = v;
                            }
                        }
                    }
                    fprintf(out, "%s,%.2f,U+%04lX,%s,%.3f,%d,%.3f\n",
                            FONTS[fi].name, ppem, (unsigned long)cps[gi],
                            cfgs[ci].name,
                            open_px > 0 ? (min_cov / 255.0) : 1.0,
                            open_px, bitmap_ink_sum(bm));
                    free(vis); free(qx); free(qy);
                    FT_Done_Face(cface);
                    FT_Done_FreeType(clib);
                }
            }
        }
        FT_Done_Face(face);
        FT_Done_FreeType(lib);
    }
}

int main(int argc, char **argv) {
    const char *outdir = argc > 1 ? argv[1] : ".";
    char path[512];

    snprintf(path, sizeof(path), "%s/active_path_audit.csv", outdir);
    FILE *f1 = fopen(path, "w");
    run_active_path_audit(f1);
    fclose(f1);

    snprintf(path, sizeof(path), "%s/preset_comparison.csv", outdir);
    FILE *f2 = fopen(path, "w");
    run_preset_comparison(f2);
    fclose(f2);

    snprintf(path, sizeof(path), "%s/counter_audit.csv", outdir);
    FILE *f3 = fopen(path, "w");
    run_counter_audit(f3);
    fclose(f3);

    printf("Wrote active_path_audit.csv, preset_comparison.csv, counter_audit.csv to %s\n", outdir);
    return 0;
}
