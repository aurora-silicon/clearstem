/*
 * generate_blind_stimuli.c — HarfBuzz + FreeType 2.15.0 native-1x stimulus generator
 * and independent non-circular objective perceptual audit (SSIM vs 4x supersampled GT,
 * RMS edge acutance, polarity parity, ink fidelity).
 *
 * Methods rendered (blinded via SHA-like FNV1a opaque IDs in manifest; unblinded only in key_sealed.json):
 *   M0: stock        (optcomp=off, stock sRGB)
 *   M1: coretext     (shipping Clearstem v2: TT/CFF darkening + SkMaskGamma(1.8, 0.25))
 *   M2: pgoc_035     (geometry-only PGOC strength=0.35, stock sRGB)
 *   M3: unified_auto (frozen candidate: smooth:optical-compensation=auto, stock sRGB)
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

#include <hb.h>
#include <hb-ft.h>
#include <png.h>

typedef enum {
    M_STOCK = 0,
    M_CORETEXT,
    M_PGOC_035,
    M_UNIFIED_AUTO,
    M_COUNT
} MethodId;

static const char *METHOD_NAMES[M_COUNT] = {
    "stock", "coretext", "pgoc_035", "unified_auto"
};

typedef struct {
    const char *id;
    const char *label;
    const char *font_path;
    int face_index;
    int wght;
    int ppem;
    int is_dark;
    uint8_t fg[3];
    uint8_t bg[3];
    const char *lines[4];
    int n_lines;
} Scenario;

static const Scenario SCENARIOS[] = {
    {
        "ui_light", "Light UI (Inter 14px)",
        "/usr/share/fonts/inter/InterVariable.ttf", 0, 400, 14, 0,
        {17, 19, 24}, {255, 255, 255},
        {
            "Settings  Appearance  Typography  Accessibility",
            "Automatic font smoothing preserves stem clarity and open counters",
            "without heavy emboldening across standard and HiDPI displays.",
            "Status: Enabled  |  Scale: 100%  |  0123456789  (v2.4)"
        }, 4
    },
    {
        "ui_dark", "Dark UI (Inter 14px)",
        "/usr/share/fonts/inter/InterVariable.ttf", 0, 400, 14, 1,
        {236, 239, 244}, {20, 23, 28},
        {
            "Settings  Appearance  Typography  Accessibility",
            "Automatic font smoothing preserves stem clarity and open counters",
            "without dark-mode white bloom across standard and HiDPI displays.",
            "Status: Enabled  |  Scale: 100%  |  0123456789  (v2.4)"
        }, 4
    },
    {
        "serif_book", "Editorial Serif (Source Serif 4 CFF, 15px)",
        "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 0, 0, 15, 0,
        {24, 24, 24}, {251, 250, 247},
        {
            "Typography exists to honor content. Good digital rendering keeps",
            "hairline serifs crisp, counters breathing, and rhythm even across",
            "paragraphs of sustained prose - never smearing delicate finials",
            "or inflating weight beyond the type designer's original intent."
        }, 4
    },
    {
        "code_dark", "Code Editor (JetBrains Mono 13px Dark)",
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf", 0, 0, 13, 1,
        {230, 237, 243}, {13, 17, 23},
        {
            "pub fn polish_mask(buf: &mut [u8], w: usize, auth: u8) {",
            "    if auth == 0 || w < 2 { return; } // exact 0-px pad",
            "    let gv = (1.0 - 3.5 * vdepth).max(0.0); // valley guard",
            "    let idx = (y * stride + x) & 0xffff; // -> [0..255]"
        }, 4
    },
    {
        "thin_light", "Thin Weight (Inter 200, 14px Light)",
        "/usr/share/fonts/inter/InterVariable.ttf", 0, 200, 14, 0,
        {24, 28, 36}, {255, 255, 255},
        {
            "Ultra-light and Thin typefaces reveal over-aggressive dilation:",
            "hairline stems should stay refined, delicate, and proportionate",
            "rather than collapsing into Regular weight at 14 pixels.",
            "ABCDEFGHIJKLM  abcdefghijklm  0123456789"
        }, 4
    },
    {
        "cjk_mixed", "Dense CJK + Kana (Noto Sans CJK 14px)",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0, 0, 14, 0,
        {20, 20, 24}, {255, 255, 255},
        {
            "憂鬱な朝の霧が晴れて、静かな図書館に光が差し込む。",
            "漢字の画数が多い文字（響・鬱・鑿・鷹・薔薇）でも、",
            "内部の空間が潰れずに自然な視認性を保つことが重要。",
            "日本語とEnglish 12345の混植テスト（標準・明瞭）"
        }, 4
    },
    {
        "small_diacritics", "Small Captions & Diacritics (Inter 11px)",
        "/usr/share/fonts/inter/InterVariable.ttf", 0, 400, 11, 0,
        {30, 34, 42}, {255, 255, 255},
        {
            "Résumé, naïve, façade, über, jalapeño, Ångström, Zürich, Łódź",
            "Small 11px captions test detached dots (i j : ; ! ?) and accents:",
            "é è ê ë  á à â ä  í ì î ï  ó ò ô ö  ú ù û ü  ñ ç ß ø æ",
            "Footnotes, timestamps (12:34:56), and compact badges stay crisp."
        }, 4
    },
    {
        "large_display", "Large Display Taper (Inter 500, 56px)",
        "/usr/share/fonts/inter/InterVariable.ttf", 0, 500, 56, 0,
        {17, 19, 24}, {255, 255, 255},
        {
            "Display 56px"
        }, 1
    }
};
#define N_SCENARIOS ((int)(sizeof(SCENARIOS) / sizeof(SCENARIOS[0])))

static uint64_t fnv1a_str(const char *s) {
    uint64_t h = 0xcbf29ce484222325ULL;
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        h ^= (uint64_t)*p;
        h *= 0x100000001b3ULL;
    }
    return h;
}

static inline double srgb_to_lin(double c) {
    return (c <= 0.04045) ? (c / 12.92) : pow((c + 0.055) / 1.055, 2.4);
}
static inline double lin_to_srgb(double y) {
    if (y <= 0.0) return 0.0;
    if (y >= 1.0) return 1.0;
    return (y <= 0.0031308) ? (y * 12.92) : (1.055 * pow(y, 1.0 / 2.4) - 0.055);
}

/* Exact shipping Clearstem coretext v2 SkMaskGamma(1.8, 0.25) coverage LUT */
static double coretext_adjust_alpha(double a, const uint8_t fg[3]) {
    if (a <= 0.0 || a >= 1.0) return a;
    double y = 0.2126 * srgb_to_lin(fg[0] / 255.0)
             + 0.7152 * srgb_to_lin(fg[1] / 255.0)
             + 0.0722 * srgb_to_lin(fg[2] / 255.0);
    double src = lin_to_srgb(y);
    double dst = 1.0 - src;
    double lin_src = pow(src, 1.8);
    double lin_dst = pow(dst, 1.8);
    double srca = a + (1.0 - a) * (0.25 * lin_dst) * a;
    if (fabs(src - dst) < (1.0 / 256.0)) return fmin(1.0, fmax(0.0, srca));
    double lin_out = lin_dst + srca * (lin_src - lin_dst);
    double srgb_out = pow(fmin(1.0, fmax(0.0, lin_out)), 1.0 / 1.8);
    return fmin(1.0, fmax(0.0, (srgb_out - dst) / (src - dst)));
}

/* Shipping Clearstem coretext v2 TrueType darkening (for TT faces; CFF uses native FT CFF darkener) */
static void apply_coretext_tt_darken(FT_Face face, int ppem, int wght) {
    double px = (double)ppem;
    double amt_em = 0.0;
    if (px <= 10.0) amt_em = 0.325;
    else if (px <= 20.0) amt_em = 0.325 + (0.250 - 0.325) * (px - 10.0) / 10.0;
    else if (px <= 33.34) amt_em = 0.250 + (0.200 - 0.250) * (px - 20.0) / 13.34;
    else if (px < 46.66) amt_em = 0.200 * (46.66 - px) / 13.32;
    else amt_em = 0.0;
    double w = (wght > 0) ? (double)wght : 400.0;
    double w_scale = (w <= 400.0) ? 1.0 : fmax(0.35, 1.0 - 0.65 * (w - 400.0) / 500.0);
    double str_px = amt_em * 0.045 * px * w_scale;
    if (face->glyph->outline.n_contours > 6) {
        str_px *= 6.0 / (double)face->glyph->outline.n_contours;
    }
    if (str_px > 1e-4) {
        FT_Pos s266 = (FT_Pos)llround(str_px * 64.0);
        FT_Outline_EmboldenXY(&face->glyph->outline, s266, (FT_Pos)llround(s266 * 0.85));
    }
}

static void set_ft_props(FT_Library lib, const char *props) {
    if (props && props[0]) {
        setenv("FREETYPE_PROPERTIES", props, 1);
    } else {
        unsetenv("FREETYPE_PROPERTIES");
    }
    FT_Set_Default_Properties(lib);
    unsetenv("FREETYPE_PROPERTIES");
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

/* Render a scenario panel at scale_mul (1 for native 1x, 4 for supersampled GT downsampled to 1x) */
static uint8_t *render_panel(
    FT_Library lib, const Scenario *sc, MethodId method, int supersample,
    int out_w, int out_h, double *out_luma_buf)
{
    int cw = out_w * supersample;
    int ch = out_h * supersample;
    uint8_t *buf = malloc((size_t)cw * (size_t)ch * 3);
    for (int i = 0; i < cw * ch; i++) {
        buf[i * 3 + 0] = sc->bg[0];
        buf[i * 3 + 1] = sc->bg[1];
        buf[i * 3 + 2] = sc->bg[2];
    }

    if (supersample > 1) {
        set_ft_props(lib, "smooth:optical-compensation=off cff:no-stem-darkening=1");
    } else if (method == M_STOCK) {
        set_ft_props(lib, "smooth:optical-compensation=off cff:no-stem-darkening=1");
    } else if (method == M_CORETEXT) {
        set_ft_props(lib, "smooth:optical-compensation=off cff:no-stem-darkening=0 cff:darkening-parameters=500,325,1000,250,1667,200,2333,0");
    } else if (method == M_PGOC_035) {
        set_ft_props(lib, "smooth:optical-compensation=pgoc:0.35 cff:no-stem-darkening=1");
    } else {
        set_ft_props(lib, "smooth:optical-compensation=auto cff:no-stem-darkening=1");
    }

    FT_Face face = NULL;
    if (FT_New_Face(lib, sc->font_path, sc->face_index, &face) != 0) {
        fprintf(stderr, "Failed to open font %s\n", sc->font_path);
        return buf;
    }
    if (sc->wght > 0) {
        FT_MM_Var *mm = NULL;
        if (FT_Get_MM_Var(face, &mm) == 0 && mm) {
            FT_Fixed coords[16];
            for (FT_UInt a = 0; a < mm->num_axis && a < 16; a++) {
                coords[a] = (mm->axis[a].tag == FT_MAKE_TAG('w','g','h','t'))
                    ? ((FT_Fixed)sc->wght << 16) : mm->axis[a].def;
            }
            FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
            FT_Done_MM_Var(lib, mm);
        }
    }

    int is_cff = (strstr(sc->font_path, ".otf") != NULL || strstr(sc->font_path, ".ttc") != NULL);
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)(sc->ppem * supersample));
    hb_font_t *hb_font = hb_ft_font_create_referenced(face);
    hb_ft_font_set_load_flags(hb_font, FT_LOAD_NO_HINTING);

    int pad_x = 18 * supersample;
    int line_step = (int)llround((sc->ppem * 1.55) * supersample);
    int base_y = (sc->n_lines == 1)
        ? (int)llround((out_h * 0.68) * supersample)
        : (int)llround((sc->ppem + 16) * supersample);

    for (int li = 0; li < sc->n_lines; li++) {
        hb_buffer_t *hb_buf = hb_buffer_create();
        hb_buffer_add_utf8(hb_buf, sc->lines[li], -1, 0, -1);
        hb_buffer_guess_segment_properties(hb_buf);
        hb_shape(hb_font, hb_buf, NULL, 0);

        unsigned int count = 0;
        hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(hb_buf, &count);
        hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(hb_buf, &count);

        double pen_x = pad_x;
        double pen_y = base_y + li * line_step;
        for (unsigned int gi = 0; gi < count; gi++) {
            double gx = pen_x + pos[gi].x_offset / 64.0;
            double gy = pen_y - pos[gi].y_offset / 64.0;
            int ix = (int)floor(gx);
            double frac_x = gx - ix;
            FT_Vector delta = { (FT_Pos)llround(frac_x * 64.0), 0 };
            FT_Set_Transform(face, NULL, &delta);

            FT_Int32 load_flags = FT_LOAD_NO_HINTING;
            if (!(supersample == 1 && method == M_CORETEXT && !is_cff)) {
                load_flags |= FT_LOAD_RENDER;
            }
            if (FT_Load_Glyph(face, infos[gi].codepoint, load_flags) == 0) {
                if (supersample == 1 && method == M_CORETEXT && !is_cff) {
                    apply_coretext_tt_darken(face, sc->ppem, sc->wght);
                    FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL);
                }
                FT_GlyphSlot sl = face->glyph;
                int bw = (int)sl->bitmap.width, bh = (int)sl->bitmap.rows;
                int bp = abs(sl->bitmap.pitch);
                int bx = ix + sl->bitmap_left;
                int by = (int)llround(gy) - sl->bitmap_top;
                for (int y = 0; y < bh; y++) {
                    int py = by + y;
                    if (py < 0 || py >= ch) continue;
                    for (int x = 0; x < bw; x++) {
                        int px = bx + x;
                        if (px < 0 || px >= cw) continue;
                        double a = sl->bitmap.buffer[y * bp + x] / 255.0;
                        if (a <= 0.0) continue;
                        if (supersample == 1 && method == M_CORETEXT) {
                            a = coretext_adjust_alpha(a, sc->fg);
                        }
                        uint8_t *d = buf + ((size_t)py * (size_t)cw + (size_t)px) * 3;
                        for (int c = 0; c < 3; c++) {
                            double v = a * sc->fg[c] + (1.0 - a) * d[c];
                            if (v < 0.0) v = 0.0;
                            if (v > 255.0) v = 255.0;
                            d[c] = (uint8_t)llround(v);
                        }
                    }
                }
            }
            FT_Set_Transform(face, NULL, NULL);
            pen_x += pos[gi].x_advance / 64.0;
        }
        hb_buffer_destroy(hb_buf);
    }

    hb_font_destroy(hb_font);
    FT_Done_Face(face);

    /* Downsample if supersample > 1 (in sRGB perceptual space to match 1x display target) */
    uint8_t *final_rgb = NULL;
    if (supersample == 1) {
        final_rgb = buf;
    } else {
        final_rgb = malloc((size_t)out_w * (size_t)out_h * 3);
        int ss2 = supersample * supersample;
        for (int y = 0; y < out_h; y++) {
            for (int x = 0; x < out_w; x++) {
                double s[3] = {0, 0, 0};
                for (int dy = 0; dy < supersample; dy++) {
                    for (int dx = 0; dx < supersample; dx++) {
                        uint8_t *p = buf + ((size_t)(y * supersample + dy) * (size_t)cw + (size_t)(x * supersample + dx)) * 3;
                        s[0] += p[0]; s[1] += p[1]; s[2] += p[2];
                    }
                }
                uint8_t *d = final_rgb + ((size_t)y * (size_t)out_w + (size_t)x) * 3;
                for (int c = 0; c < 3; c++) d[c] = (uint8_t)llround(s[c] / ss2);
            }
        }
        free(buf);
    }

    if (out_luma_buf) {
        for (int i = 0; i < out_w * out_h; i++) {
            out_luma_buf[i] = (0.2126 * final_rgb[i * 3] + 0.7152 * final_rgb[i * 3 + 1] + 0.0722 * final_rgb[i * 3 + 2]) / 255.0;
        }
    }
    return final_rgb;
}

/* Compute global windowed SSIM (8x8 blocks) over active text pixels against 4x supersampled GT */
static double compute_ssim(const double *a, const double *b, int w, int h) {
    const double C1 = 0.01 * 0.01;
    const double C2 = 0.03 * 0.03;
    double sum = 0.0;
    int blocks = 0;
    for (int y = 0; y + 8 <= h; y += 4) {
        for (int x = 0; x + 8 <= w; x += 4) {
            double ma = 0, mb = 0;
            for (int dy = 0; dy < 8; dy++)
                for (int dx = 0; dx < 8; dx++) {
                    ma += a[(y + dy) * w + (x + dx)];
                    mb += b[(y + dy) * w + (x + dx)];
                }
            ma /= 64.0; mb /= 64.0;
            double va = 0, vb = 0, cov = 0;
            for (int dy = 0; dy < 8; dy++)
                for (int dx = 0; dx < 8; dx++) {
                    double da = a[(y + dy) * w + (x + dx)] - ma;
                    double db = b[(y + dy) * w + (x + dx)] - mb;
                    va += da * da; vb += db * db; cov += da * db;
                }
            va /= 63.0; vb /= 63.0; cov /= 63.0;
            if (va < 1e-6 && vb < 1e-6) continue; /* skip uniform background tiles */
            double ssim = ((2 * ma * mb + C1) * (2 * cov + C2)) / ((ma * ma + mb * mb + C1) * (va + vb + C2));
            sum += ssim;
            blocks++;
        }
    }
    return (blocks > 0) ? (sum / blocks) : 1.0;
}

/* RMS Sobel edge acutance normalized by active ink area */
static double compute_acutance(const double *luma, int w, int h, double bg_luma, double fg_luma, double *out_ink) {
    double denom = fabs(fg_luma - bg_luma);
    if (denom < 1e-4) denom = 1.0;
    double ink = 0.0, g2 = 0.0;
    int active = 0;
    for (int y = 1; y + 1 < h; y++) {
        for (int x = 1; x + 1 < w; x++) {
            double cov = fabs(luma[y * w + x] - bg_luma) / denom;
            ink += cov;
            if (cov > 0.01 && cov < 0.99) {
                double gx = (luma[y * w + (x + 1)] - luma[y * w + (x - 1)]) * 0.5 / denom;
                double gy = (luma[(y + 1) * w + x] - luma[(y - 1) * w + x]) * 0.5 / denom;
                g2 += gx * gx + gy * gy;
                active++;
            }
        }
    }
    *out_ink = ink;
    return (active > 0) ? sqrt(g2 / active) : 0.0;
}

int main(int argc, char **argv) {
    const char *out_dir = (argc > 1) ? argv[1] : "eval_study";
    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib)) return 1;

    char cmd[512];
    snprintf(cmd, sizeof(cmd), "mkdir -p \"%s/stimuli\"", out_dir);
    if (system(cmd) != 0) return 1;

    char csv_path[512], key_path[512], man_path[512];
    snprintf(csv_path, sizeof(csv_path), "%s/objective_audit.csv", out_dir);
    snprintf(key_path, sizeof(key_path), "%s/key_sealed.json", out_dir);
    snprintf(man_path, sizeof(man_path), "%s/stimuli_manifest.json", out_dir);

    FILE *csv = fopen(csv_path, "w");
    FILE *key = fopen(key_path, "w");
    FILE *man = fopen(man_path, "w");
    fprintf(csv, "scenario,method,ssim_vs_4x_gt,ink_ratio_vs_4x_gt,edge_acutance,is_dark\n");
    fprintf(key, "{\n  \"salt\": \"clearstem-blind-study-v1\",\n  \"items\": {\n");
    fprintf(man, "{\n  \"scenarios\": [\n");

    const int pw = 540, ph = 112;
    double *gt_luma = malloc((size_t)pw * (size_t)ph * sizeof(double));
    double *m_luma  = malloc((size_t)pw * (size_t)ph * sizeof(double));

    double mean_ssim[M_COUNT] = {0}, mean_acut[M_COUNT] = {0}, mean_ink[M_COUNT] = {0};
    double light_ink[M_COUNT] = {0}, dark_ink[M_COUNT] = {0};
    int n_light = 0, n_dark = 0;

    int key_first = 1;
    for (int si = 0; si < N_SCENARIOS; si++) {
        const Scenario *sc = &SCENARIOS[si];
        double bg_l = (0.2126 * sc->bg[0] + 0.7152 * sc->bg[1] + 0.0722 * sc->bg[2]) / 255.0;
        double fg_l = (0.2126 * sc->fg[0] + 0.7152 * sc->fg[1] + 0.0722 * sc->fg[2]) / 255.0;

        uint8_t *gt_rgb = render_panel(lib, sc, M_STOCK, 4, pw, ph, gt_luma);
        double gt_ink = 0.0;
        compute_acutance(gt_luma, pw, ph, bg_l, fg_l, &gt_ink);
        free(gt_rgb);

        if (sc->is_dark) n_dark++; else if (sc->ppem < 40) n_light++;

        fprintf(man, "%s    {\"id\": \"%s\", \"label\": \"%s\", \"width\": %d, \"height\": %d, \"stimuli\": [",
                si ? ",\n" : "", sc->id, sc->label, pw, ph);

        for (int mi = 0; mi < M_COUNT; mi++) {
            char seed[256];
            snprintf(seed, sizeof(seed), "cs-v1:%s:%s", sc->id, METHOD_NAMES[mi]);
            uint64_t h = fnv1a_str(seed);
            char stim_id[32];
            snprintf(stim_id, sizeof(stim_id), "s_%08x", (uint32_t)(h ^ (h >> 32)));

            uint8_t *rgb = render_panel(lib, sc, (MethodId)mi, 1, pw, ph, m_luma);
            char png_path[512];
            snprintf(png_path, sizeof(png_path), "%s/stimuli/%s.png", out_dir, stim_id);
            save_png_rgb(png_path, rgb, pw, ph);
            free(rgb);

            double ssim = compute_ssim(m_luma, gt_luma, pw, ph);
            double ink = 0.0;
            double acut = compute_acutance(m_luma, pw, ph, bg_l, fg_l, &ink);
            double ink_ratio = (gt_ink > 1e-4) ? (ink / gt_ink) : 1.0;

            fprintf(csv, "%s,%s,%.5f,%.4f,%.4f,%d\n",
                    sc->id, METHOD_NAMES[mi], ssim, ink_ratio, acut, sc->is_dark);

            if (sc->ppem < 40) {
                mean_ssim[mi] += ssim;
                mean_acut[mi] += acut;
                mean_ink[mi] += ink_ratio;
                if (sc->is_dark) dark_ink[mi] += ink_ratio;
                else light_ink[mi] += ink_ratio;
            }

            fprintf(key, "%s    \"%s\": {\"scenario\": \"%s\", \"method\": \"%s\"}",
                    key_first ? "" : ",\n", stim_id, sc->id, METHOD_NAMES[mi]);
            key_first = 0;
            fprintf(man, "%s\"%s\"", mi ? ", " : "", stim_id);
        }
        fprintf(man, "]}");
    }

    fprintf(key, "\n  }\n}\n");
    fprintf(man, "\n  ]\n}\n");
    fclose(csv); fclose(key); fclose(man);
    free(gt_luma); free(m_luma);

    int n_active = n_light + n_dark;
    printf("=== INDEPENDENT NON-CIRCULAR OBJECTIVE PERCEPTUAL AUDIT (7 active scenarios, 11..15px) ===\n");
    printf("%-14s | %9s | %9s | %9s | %9s | %10s\n",
           "Method", "SSIM_4xGT", "Acutance", "Light_Ink", "Dark_Ink", "Dark/Light");
    printf("---------------+-----------+-----------+-----------+-----------+-----------\n");
    for (int mi = 0; mi < M_COUNT; mi++) {
        double li = light_ink[mi] / n_light;
        double di = dark_ink[mi] / n_dark;
        printf("%-14s | %9.5f | %9.4f | %8.4fx | %8.4fx | %9.4fx\n",
               METHOD_NAMES[mi], mean_ssim[mi] / n_active, mean_acut[mi] / n_active, li, di, di / li);
    }

    FT_Done_FreeType(lib);
    return 0;
}
