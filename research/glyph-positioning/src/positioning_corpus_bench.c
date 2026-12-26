/*
 * Clearstem Glyph Positioning, Kerning & Premature Metric Rounding Benchmark
 *
 * Extends the 69-face, 13-writing-system Clearstem corpus (../font-corpus/results/manifest.tsv)
 * to measure:
 *   1. Pairwise OpenType kerning (GPOS/kern) accuracy vs unrounded HarfBuzz design-space
 *   2. Cumulative text-run advance error & peak internal glyph-position drift across long paragraphs
 *   3. Scaling invariance & line-wrap stability across 100%, 125%, 133%, 150%, 175%, 200%
 *   4. Glyph-origin quantization & cache phase precision (1-phase, 4-phase, 8-phase, continuous)
 *      plus interaction with hinting, adaptive stem darkening (Clearstem), and RGB LCD subpixel AA
 *
 * Strictly isolates FreeType module properties (no host FREETYPE_PROPERTIES contamination).
 */

#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <ctype.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_OUTLINE_H
#include FT_MULTIPLE_MASTERS_H
#include FT_LCD_FILTER_H
#include FT_FONT_FORMATS_H

#include <hb.h>
#include <hb-ft.h>
#include <hb-ot.h>

#define MAX_FACES 128

typedef struct {
    char id[64];
    char path[512];
    int face_index;
    int wght_override;
    char category[64];
    char script[64];
    char label[128];
    char sha256[80];
    char font_rev[32];
} CorpusFace;

static const char *LATIN_KERN_PAIRS[] = {
    "AV", "AW", "AT", "AY", "LT", "LV", "LW", "LY",
    "P.", "F.", "F,", "Ta", "Te", "To", "Tr", "Ty",
    "Va", "Ve", "Vo", "Wa", "We", "Wo", "Ya", "Ye",
    "Yo", "Ko", "rn", "fi", "ff", "fl"
};
static const int NUM_LATIN_PAIRS = (int)(sizeof(LATIN_KERN_PAIRS) / sizeof(LATIN_KERN_PAIRS[0]));

/* Long 520-char Latin paragraph rich in kerning pairs, narrow letters, punctuation */
static const char *LATIN_PARAGRAPH =
    "Typography in modern desktop environments depends on two distinct stages: "
    "OpenType shaping and glyph rasterization. When a layout engine prematurely rounds "
    "each glyph advance to an integer pixel boundary, subtle kerning pairs such as AV, "
    "To, Wa, Ty, LT, Ve, Yo, P., and F, collapse into coarse staircase steps. Across a "
    "full line of ordinary prose, individual rounding residuals accumulate into visible "
    "word-spacing jitter, uneven rhythm around narrow characters like i, l, r, t, and f, "
    "and unexpected line-break reflows whenever display scaling changes from 100% to 125%, "
    "133%, 150%, 175%, or 200%.";

static const char *script_sample_paragraph(const char *script) {
    if (strcmp(script, "arabic") == 0)
        return "تعتمد طباعة النصوص الحديثة على تشكيل دقيق للحروف وتباعد متناسق بين الكلمات دون تقريب مبكر للمقاييس عند كل حجم عرض شاشة مختلف.";
    if (strcmp(script, "devanagari") == 0)
        return "आधुनिक डेस्कटॉप टाइपोग्राफी में अक्षरों की सटीक स्थिति और केर्निंग अत्यंत महत्वपूर्ण है ताकि विभिन्न डिस्प्ले स्केलिंग पर पाठ समान रूप से दिखे।";
    if (strcmp(script, "hebrew") == 0)
        return "טיפוגרפיה מודרנית בסביבות שולחן עבודה תלויה במיקום מדויק של אותיות ובשמירה על ריווח אחיד ללא עיגול מוקדם של מדדים.";
    if (strcmp(script, "greek") == 0)
        return "Η σύγχρονη τυπογραφία βασίζεται στην ακριβή τοποθέτηση των γλυφών και στη διατήρηση της αναλογικής απόστασης σε όλες τις κλίμακες οθόνης.";
    if (strcmp(script, "cyrillic") == 0)
        return "Современная типографика зависит от точного субпиксельного позиционирования глифов и сохранения кернинга без преждевременного округления метрик.";
    if (strcmp(script, "cjk-jp") == 0 || strcmp(script, "cjk-kr") == 0 || strcmp(script, "cjk-sc") == 0)
        return "現代のデスクトップ環境における文字組版は、正確なグリフ配置とスケーリング一貫性に依存しています。早期の整数丸めは行幅のずれを引き起こします。";
    if (strcmp(script, "thai") == 0)
        return "การจัดวางตัวอักษรสมัยใหม่ขึ้นอยู่กับตำแหน่งของอักขระที่แม่นยำและการรักษาช่องไฟที่สม่ำเสมอในทุกระดับการขยายหน้าจอ";
    if (strcmp(script, "bengali") == 0)
        return "আধুনিক ডেস্কটপ টাইপোগ্রাফি সঠিক অক্ষর বিন্যাস এবং সামঞ্জস্যপূর্ণ দূরত্বের উপর নির্ভর করে যাতে প্রতিটি স্কেলিং স্তরে লেখা স্পষ্ট থাকে।";
    if (strcmp(script, "tamil") == 0)
        return "நவீன கணினி எழுத்துரு வடிவமைப்பு துல்லியமான எழுத்து அமைப்பு மற்றும் சீரான இடைவெளியை சார்ந்துள்ளது.";
    if (strcmp(script, "ethiopic") == 0)
        return "ዘመናዊ የጽሑፍ አቀማመጥ በትክክለኛ የፊደል አቀማመጥ እና ወጥነት ባለው ክፍተት ላይ የተመሰረተ ነው።";
    if (strcmp(script, "armenian") == 0)
        return "Ժամանակակից տպագրությունը կախված է տառերի ճշգրիտ դասավորությունից և համաչափ հեռավորությունից բոլոր մասշտաբներում։";
    if (strcmp(script, "georgian") == 0)
        return "თანამედროვე ტიპოგრაფია დამოკიდებულია გლიფების ზუსტ განლაგებასა და თანაბარ დაშორებაზე ყველა მასშტაბზე.";
    return LATIN_PARAGRAPH;
}

static int load_manifest(const char *path, CorpusFace *faces, int max_faces) {
    FILE *f = fopen(path, "r");
    if (!f) {
        fprintf(stderr, "ERROR: cannot open manifest %s\n", path);
        return -1;
    }
    char line[2048];
    int n = 0;
    if (!fgets(line, sizeof(line), f)) { fclose(f); return 0; } /* header */
    while (fgets(line, sizeof(line), f) && n < max_faces) {
        char *nl = strchr(line, '\n');
        if (nl) *nl = '\0';
        if (line[0] == '\0') continue;
        CorpusFace *cf = &faces[n];
        memset(cf, 0, sizeof(*cf));
        char *cols[9] = {0};
        char *p = line;
        for (int c = 0; c < 9; c++) {
            cols[c] = p;
            char *tab = strchr(p, '\t');
            if (tab) { *tab = '\0'; p = tab + 1; }
            else break;
        }
        if (!cols[6]) continue;
        snprintf(cf->id, sizeof(cf->id), "%s", cols[0]);
        snprintf(cf->path, sizeof(cf->path), "%s", cols[1]);
        cf->face_index = atoi(cols[2]);
        cf->wght_override = atoi(cols[3]);
        snprintf(cf->category, sizeof(cf->category), "%s", cols[4]);
        snprintf(cf->script, sizeof(cf->script), "%s", cols[5]);
        snprintf(cf->label, sizeof(cf->label), "%s", cols[6]);
        if (cols[7]) snprintf(cf->sha256, sizeof(cf->sha256), "%s", cols[7]);
        if (cols[8]) snprintf(cf->font_rev, sizeof(cf->font_rev), "%s", cols[8]);
        n++;
    }
    fclose(f);
    return n;
}

static void set_all_stem_darkening(FT_Library lib, int enable_clearstem) {
    const char *drivers[] = { "truetype", "cff", "autofitter", "type1", "t1cid" };
    for (int i = 0; i < 5; i++) {
        FT_Bool no_sd = enable_clearstem ? (strcmp(drivers[i], "truetype") == 0 || strcmp(drivers[i], "cff") == 0 ? 0 : 1) : 1;
        FT_Error err = FT_Property_Set(lib, drivers[i], "no-stem-darkening", &no_sd);
        if (err != 0 && strcmp(drivers[i], "truetype") == 0 && enable_clearstem) {
            fprintf(stderr, "FATAL: truetype:no-stem-darkening property unsupported (err=%d); run with LD_LIBRARY_PATH pointing to Clearstem FreeType\n", err);
            exit(1);
        }
    }
}

static void apply_wght_if_needed(FT_Face face, int wght) {
    if (wght <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed *coords = calloc(mm->num_axis, sizeof(FT_Fixed));
    for (FT_UInt a = 0; a < mm->num_axis; a++) {
        coords[a] = mm->axis[a].def;
        if (mm->axis[a].tag == FT_MAKE_TAG('w', 'g', 'h', 't')) {
            coords[a] = (FT_Fixed)(wght * 65536);
        }
    }
    FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
    free(coords);
    FT_Done_MM_Var(face->glyph->library, mm);
}

/* Shape text using pure HarfBuzz OpenType engine in exact unrounded design space (units_per_EM) */
typedef struct {
    unsigned int count;
    hb_codepoint_t *gids;
    double *x_adv_px;   /* scaled to ppem */
    double *x_off_px;
    double *cum_x_px;   /* cumulative pen origin before glyph i */
    double total_adv_px;
} ShapedRun;

static void free_shaped_run(ShapedRun *r) {
    free(r->gids);
    free(r->x_adv_px);
    free(r->x_off_px);
    free(r->cum_x_px);
    memset(r, 0, sizeof(*r));
}

static void shape_hb_ot_design(FT_Face face, int wght, const char *text, double ppem, int disable_kern, ShapedRun *out) {
    memset(out, 0, sizeof(*out));
    hb_blob_t *blob = NULL;
    /* Use hb_ft_font_create_referenced but set OT funcs so shaping uses pure design-space metrics (no FT hinting) */
    FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);
    apply_wght_if_needed(face, wght);

    hb_font_t *hb_font = hb_ft_font_create_referenced(face);
    hb_ot_font_set_funcs(hb_font);
    int upem = (int)face->units_per_EM;
    if (upem <= 0) upem = 1000;
    hb_font_set_scale(hb_font, upem, upem);
    if (wght > 0) {
        hb_variation_t var = { HB_TAG('w','g','h','t'), (float)wght };
        hb_font_set_variations(hb_font, &var, 1);
    }

    hb_buffer_t *buf = hb_buffer_create();
    hb_buffer_add_utf8(buf, text, -1, 0, -1);
    hb_buffer_guess_segment_properties(buf);

    hb_feature_t feat = { HB_TAG('k','e','r','n'), 0, 0, (unsigned int)-1 };
    hb_shape(hb_font, buf, disable_kern ? &feat : NULL, disable_kern ? 1 : 0);

    unsigned int n = 0;
    hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &n);
    hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &n);

    out->count = n;
    out->gids = calloc(n ? n : 1, sizeof(hb_codepoint_t));
    out->x_adv_px = calloc(n ? n : 1, sizeof(double));
    out->x_off_px = calloc(n ? n : 1, sizeof(double));
    out->cum_x_px = calloc(n ? n : 1, sizeof(double));

    double scale = ppem / (double)upem;
    double pen = 0.0;
    for (unsigned int i = 0; i < n; i++) {
        out->gids[i] = infos[i].codepoint;
        out->x_adv_px[i] = pos[i].x_advance * scale;
        out->x_off_px[i] = pos[i].x_offset * scale;
        out->cum_x_px[i] = pen + out->x_off_px[i];
        pen += out->x_adv_px[i];
    }
    out->total_adv_px = pen;

    hb_buffer_destroy(buf);
    hb_font_destroy(hb_font);
    (void)blob;
}

/* Shape using HarfBuzz + FreeType callbacks (how Pango / Qt / FreeType apps actually get glyph advances) */
typedef enum {
    MODE_FT_NATIVE_ROUNDED = 0,
    MODE_FT_NATIVE_UNROUNDED,
    MODE_FT_AUTOHINT_ROUNDED,
    MODE_FT_AUTOHINT_UNROUNDED,
    MODE_FT_HINTLESS_ROUNDED,
    MODE_FT_HINTLESS_UNROUNDED,
    MODE_FT_CLEARSTEM_UNROUNDED,
    MODE_COUNT
} FtPosMode;

static const char *FT_MODE_NAMES[MODE_COUNT] = {
    "ft_native_rounded",
    "ft_native_unrounded",
    "ft_autohint_rounded",
    "ft_autohint_unrounded",
    "ft_hintless_rounded",
    "ft_hintless_unrounded",
    "ft_clearstem_unrounded"
};

static void shape_hb_ft_mode(FT_Library lib, FT_Face face, int wght, const char *text,
                             double ppem, FtPosMode mode, ShapedRun *out) {
    memset(out, 0, sizeof(*out));
    int is_clearstem = (mode == MODE_FT_CLEARSTEM_UNROUNDED);
    set_all_stem_darkening(lib, is_clearstem);

    FT_F26Dot6 sz = (FT_F26Dot6)llround(ppem * 64.0);
    FT_Set_Char_Size(face, 0, sz, 72, 72);
    apply_wght_if_needed(face, wght);

    int load_flags = FT_LOAD_DEFAULT;
    int round_adv = 0;
    switch (mode) {
        case MODE_FT_NATIVE_ROUNDED:     load_flags = FT_LOAD_TARGET_NORMAL; round_adv = 1; break;
        case MODE_FT_NATIVE_UNROUNDED:   load_flags = FT_LOAD_TARGET_NORMAL; round_adv = 0; break;
        case MODE_FT_AUTOHINT_ROUNDED:   load_flags = FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT; round_adv = 1; break;
        case MODE_FT_AUTOHINT_UNROUNDED: load_flags = FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT; round_adv = 0; break;
        case MODE_FT_HINTLESS_ROUNDED:   load_flags = FT_LOAD_NO_HINTING; round_adv = 1; break;
        case MODE_FT_HINTLESS_UNROUNDED: load_flags = FT_LOAD_NO_HINTING; round_adv = 0; break;
        case MODE_FT_CLEARSTEM_UNROUNDED:load_flags = FT_LOAD_NO_HINTING; round_adv = 0; break;
        default: break;
    }

    hb_font_t *hb_font = hb_ft_font_create_referenced(face);
    hb_ft_font_set_load_flags(hb_font, load_flags);
    /* High-precision 26.6 scale for HarfBuzz (same as Pango's 1024 PANGO_SCALE or 64 FT 26.6) */
    hb_font_set_scale(hb_font, (int)llround(ppem * 64.0), (int)llround(ppem * 64.0));

    hb_buffer_t *buf = hb_buffer_create();
    hb_buffer_add_utf8(buf, text, -1, 0, -1);
    hb_buffer_guess_segment_properties(buf);
    hb_shape(hb_font, buf, NULL, 0);

    unsigned int n = 0;
    hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &n);
    hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &n);

    out->count = n;
    out->gids = calloc(n ? n : 1, sizeof(hb_codepoint_t));
    out->x_adv_px = calloc(n ? n : 1, sizeof(double));
    out->x_off_px = calloc(n ? n : 1, sizeof(double));
    out->cum_x_px = calloc(n ? n : 1, sizeof(double));

    double pen = 0.0;
    for (unsigned int i = 0; i < n; i++) {
        out->gids[i] = infos[i].codepoint;
        double adv = pos[i].x_advance / 64.0;
        double xoff = pos[i].x_offset / 64.0;
        if (round_adv) {
            /* Simulates legacy Pango / X11 / CAIRO_HINT_METRICS_ON integer advance rounding */
            adv = floor(adv + 0.5);
            xoff = floor(xoff + 0.5);
        }
        out->x_adv_px[i] = adv;
        out->x_off_px[i] = xoff;
        out->cum_x_px[i] = pen + xoff;
        pen += adv;
    }
    out->total_adv_px = pen;

    hb_buffer_destroy(buf);
    hb_font_destroy(hb_font);
}

static int measure_paragraph_wraps(FT_Library lib, FT_Face face, int wght, const char *para,
                                   double logical_px, double scale, FtPosMode mode, int use_design,
                                   double max_logical_w, double *out_total_logical_w, uint32_t *out_break_hash) {
    double ppem = logical_px * scale;
    ShapedRun sp_run;
    if (use_design) shape_hb_ot_design(face, wght, " ", ppem, 0, &sp_run);
    else shape_hb_ft_mode(lib, face, wght, " ", ppem, mode, &sp_run);
    double space_w = sp_run.total_adv_px / scale;
    free_shaped_run(&sp_run);

    int lines = 1;
    double cur_w = 0.0;
    double total_w = 0.0;
    uint32_t h = 2166136261u;
    int word_idx = 0;

    const char *p = para;
    while (*p) {
        while (*p == ' ') p++;
        if (!*p) break;
        const char *start = p;
        while (*p && *p != ' ') p++;
        size_t len = (size_t)(p - start);
        char word[128];
        if (len >= sizeof(word)) len = sizeof(word) - 1;
        memcpy(word, start, len);
        word[len] = '\0';

        ShapedRun wr;
        if (use_design) shape_hb_ot_design(face, wght, word, ppem, 0, &wr);
        else shape_hb_ft_mode(lib, face, wght, word, ppem, mode, &wr);
        double ww = wr.total_adv_px / scale;
        free_shaped_run(&wr);

        if (cur_w > 0.0) {
            if (cur_w + space_w + ww > max_logical_w) {
                lines++;
                h = (h ^ (uint32_t)word_idx) * 16777619u;
                cur_w = ww;
            } else {
                cur_w += space_w + ww;
            }
            total_w += space_w + ww;
        } else {
            cur_w = ww;
            total_w += ww;
        }
        word_idx++;
    }
    *out_total_logical_w = total_w;
    *out_break_hash = h;
    return lines;
}

/* Measure rendered glyph optical centroid, contrast energy, and (for LCD) chroma fringe energy */
typedef struct {
    double sum_alpha;
    double x_com;
    double contrast_energy; /* sum(a^2) / sum(a) */
    double chroma_fringe;   /* mean |R-G|+|G-B| over non-zero pixels (LCD only) */
} GlyphOptical;

static GlyphOptical render_glyph_at_phase(FT_Library lib, FT_Face face, int wght,
                                          hb_codepoint_t gid, double ppem,
                                          int load_flags, int enable_clearstem,
                                          int lcd_mode, double requested_dx, int phase_buckets) {
    GlyphOptical res = {0, 0, 0, 0};
    set_all_stem_darkening(lib, enable_clearstem);
    FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(ppem * 64.0), 72, 72);
    apply_wght_if_needed(face, wght);

    if (FT_Load_Glyph(face, gid, load_flags) != 0) return res;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return res;

    /* Quantize requested_dx into phase_buckets (1=integer snap, 4=0.25px, 8=0.125px, 0=continuous 1/64px) */
    double base_x = 16.0 + requested_dx;
    double int_x, frac_x;
    if (phase_buckets == 1) {
        int_x = floor(base_x + 0.5);
        frac_x = 0.0;
    } else if (phase_buckets > 1) {
        double q = floor(base_x * phase_buckets + 0.5) / (double)phase_buckets;
        int_x = floor(q);
        frac_x = q - int_x;
    } else {
        int_x = floor(base_x);
        frac_x = base_x - int_x;
    }

    FT_Pos shift_26_6 = (FT_Pos)llround(frac_x * 64.0);
    if (shift_26_6 != 0)
        FT_Outline_Translate(&face->glyph->outline, shift_26_6, 0);

    if (lcd_mode) {
        FT_Library_SetLcdFilter(lib, FT_LCD_FILTER_DEFAULT);
        if (FT_Render_Glyph(face->glyph, FT_RENDER_MODE_LCD) != 0) return res;
        FT_Bitmap *bm = &face->glyph->bitmap;
        int px_w = (int)(bm->width / 3);
        int left = (int)int_x + face->glyph->bitmap_left;
        double s = 0, s2 = 0, sx = 0, fringe = 0;
        int nz = 0;
        for (int y = 0; y < (int)bm->rows; y++) {
            const unsigned char *row = bm->buffer + y * abs(bm->pitch);
            for (int x = 0; x < px_w; x++) {
                double r = row[3*x + 0] / 255.0;
                double g = row[3*x + 1] / 255.0;
                double b = row[3*x + 2] / 255.0;
                /* Subpixel-resolved optical luminance centroid (R at x+1/6, G at x+3/6, B at x+5/6) */
                double a = (r + g + b) / 3.0;
                if (a > 0.0) {
                    s += a;
                    s2 += (r*r + g*g + b*b) / 3.0;
                    sx += (left + x + 1.0/6.0) * (r / 3.0)
                        + (left + x + 3.0/6.0) * (g / 3.0)
                        + (left + x + 5.0/6.0) * (b / 3.0);
                    fringe += (fabs(r - g) + fabs(g - b)) * 0.5;
                    nz++;
                }
            }
        }
        res.sum_alpha = s;
        res.x_com = s > 0 ? sx / s : 0.0;
        res.contrast_energy = s > 0 ? s2 / s : 0.0;
        res.chroma_fringe = nz > 0 ? fringe / nz : 0.0;
    } else {
        if (FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) != 0) return res;
        FT_Bitmap *bm = &face->glyph->bitmap;
        int left = (int)int_x + face->glyph->bitmap_left;
        double s = 0, s2 = 0, sx = 0;
        for (int y = 0; y < (int)bm->rows; y++) {
            const unsigned char *row = bm->buffer + y * abs(bm->pitch);
            for (int x = 0; x < (int)bm->width; x++) {
                double a = row[x] / 255.0;
                if (a > 0.0) {
                    s += a;
                    s2 += a * a;
                    sx += (left + x + 0.5) * a;
                }
            }
        }
        res.sum_alpha = s;
        res.x_com = s > 0 ? sx / s : 0.0;
        res.contrast_energy = s > 0 ? s2 / s : 0.0;
        res.chroma_fringe = 0.0;
    }
    return res;
}

int main(int argc, char **argv) {
    const char *manifest_path = "../font-corpus/results/manifest.tsv";
    const char *out_dir = "results";
    if (argc > 1) manifest_path = argv[1];
    if (argc > 2) out_dir = argv[2];

    CorpusFace faces[MAX_FACES];
    int nfaces = load_manifest(manifest_path, faces, MAX_FACES);
    if (nfaces <= 0) return 1;
    fprintf(stderr, "Loaded %d corpus faces from %s\n", nfaces, manifest_path);

    FT_Library lib;
    if (FT_Init_FreeType(&lib) != 0) return 1;
    /* Verify Clearstem FreeType property support up front */
    set_all_stem_darkening(lib, 1);
    set_all_stem_darkening(lib, 0);

    char p1[512], p2[512], p3[512], p4[512];
    snprintf(p1, sizeof(p1), "%s/pairwise_kerning.csv", out_dir);
    snprintf(p2, sizeof(p2), "%s/paragraph_drift.csv", out_dir);
    snprintf(p3, sizeof(p3), "%s/scaling_consistency.csv", out_dir);
    snprintf(p4, sizeof(p4), "%s/phase_quantization.csv", out_dir);

    FILE *f_kern = fopen(p1, "w");
    FILE *f_para = fopen(p2, "w");
    FILE *f_scale = fopen(p3, "w");
    FILE *f_phase = fopen(p4, "w");
    if (!f_kern || !f_para || !f_scale || !f_phase) {
        fprintf(stderr, "ERROR: cannot open output CSVs in %s\n", out_dir);
        return 1;
    }

    fprintf(f_kern, "face_id,category,script,ppem,pair,design_kern_px,design_step_px,mode,mode_step_px,abs_err_px,rel_kern_err_pct\n");
    fprintf(f_para, "face_id,category,script,ppem,mode,glyph_count,design_adv_px,mode_adv_px,signed_err_px,abs_drift_pct,max_internal_err_px,rms_internal_err_px\n");
    fprintf(f_scale, "face_id,category,logical_px,scale,device_ppem,mode,design_logical_w,mode_logical_w,width_dev_pct,width_dev_logical_px,lines,design_lines,line_count_delta,break_matches_design\n");
    fprintf(f_phase, "face_id,category,ppem,raster_mode,phase_buckets,glyph_char,max_centroid_err_px,rms_centroid_err_px,contrast_swing_pct,mean_contrast,chroma_fringe\n");

    const double kern_ppems[] = { 10.0, 12.0, 14.0, 16.0, 20.0, 24.0 };
    const int n_kern_ppems = 6;
    const double para_ppems[] = { 10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0 };
    const int n_para_ppems = 9;
    const double scales[] = { 1.0, 1.25, 4.0/3.0, 1.5, 1.75, 2.0 };
    const int n_scales = 6;
    const double logical_sizes[] = { 11.0, 12.0, 13.0, 14.0, 16.0 };
    const int n_logical = 5;

    for (int fi = 0; fi < nfaces; fi++) {
        CorpusFace *cf = &faces[fi];
        FT_Face face = NULL;
        if (FT_New_Face(lib, cf->path, cf->face_index, &face) != 0) {
            fprintf(stderr, "WARN: skipping %s (%s)\n", cf->id, cf->path);
            continue;
        }

        /* 1. Pairwise kerning accuracy (Latin proportional faces that actually have kerning pairs) */
        if (strcmp(cf->script, "latin") == 0 && strstr(cf->category, "mono") == NULL) {
            for (int pi = 0; pi < n_kern_ppems; pi++) {
                double ppem = kern_ppems[pi];
                for (int k = 0; k < NUM_LATIN_PAIRS; k++) {
                    ShapedRun d_kern, d_nokern;
                    shape_hb_ot_design(face, cf->wght_override, LATIN_KERN_PAIRS[k], ppem, 0, &d_kern);
                    shape_hb_ot_design(face, cf->wght_override, LATIN_KERN_PAIRS[k], ppem, 1, &d_nokern);
                    if (d_kern.count == 2 && d_nokern.count == 2) {
                        double design_kern = d_kern.x_adv_px[0] - d_nokern.x_adv_px[0];
                        if (fabs(design_kern) >= 0.05) { /* Only pairs with actual OpenType kerning >= 0.05 px */
                            double design_step = d_kern.cum_x_px[1] - d_kern.cum_x_px[0];
                            for (int m = 0; m < MODE_COUNT; m++) {
                                ShapedRun mr;
                                shape_hb_ft_mode(lib, face, cf->wght_override, LATIN_KERN_PAIRS[k], ppem, (FtPosMode)m, &mr);
                                if (mr.count == 2) {
                                    double mode_step = mr.cum_x_px[1] - mr.cum_x_px[0];
                                    double err = fabs(mode_step - design_step);
                                    double rel = fabs(design_kern) > 1e-6 ? (err / fabs(design_kern)) * 100.0 : 0.0;
                                    fprintf(f_kern, "%s,%s,%s,%.1f,\"%s\",%.4f,%.4f,%s,%.4f,%.4f,%.2f\n",
                                            cf->id, cf->category, cf->script, ppem, LATIN_KERN_PAIRS[k],
                                            design_kern, design_step, FT_MODE_NAMES[m], mode_step, err, rel);
                                }
                                free_shaped_run(&mr);
                            }
                        }
                    }
                    free_shaped_run(&d_kern);
                    free_shaped_run(&d_nokern);
                }
            }
        }

        /* 2. Cumulative paragraph advance drift across all 69 faces & 13 scripts */
        const char *para = script_sample_paragraph(cf->script);
        for (int pi = 0; pi < n_para_ppems; pi++) {
            double ppem = para_ppems[pi];
            ShapedRun dr;
            shape_hb_ot_design(face, cf->wght_override, para, ppem, 0, &dr);
            if (dr.count == 0 || dr.total_adv_px <= 0.0) { free_shaped_run(&dr); continue; }
            for (int m = 0; m < MODE_COUNT; m++) {
                ShapedRun mr;
                shape_hb_ft_mode(lib, face, cf->wght_override, para, ppem, (FtPosMode)m, &mr);
                if (mr.count == dr.count) {
                    double signed_err = mr.total_adv_px - dr.total_adv_px;
                    double drift_pct = fabs(signed_err) / dr.total_adv_px * 100.0;
                    double max_err = 0.0, sum_sq = 0.0;
                    for (unsigned int i = 0; i < dr.count; i++) {
                        double e = fabs(mr.cum_x_px[i] - dr.cum_x_px[i]);
                        if (e > max_err) max_err = e;
                        sum_sq += e * e;
                    }
                    double rms_err = sqrt(sum_sq / (double)dr.count);
                    fprintf(f_para, "%s,%s,%s,%.1f,%s,%u,%.3f,%.3f,%.3f,%.4f,%.4f,%.4f\n",
                            cf->id, cf->category, cf->script, ppem, FT_MODE_NAMES[m],
                            dr.count, dr.total_adv_px, mr.total_adv_px, signed_err,
                            drift_pct, max_err, rms_err);
                }
                free_shaped_run(&mr);
            }
            free_shaped_run(&dr);
        }

        /* 3. Scaling consistency across 100%, 125%, 133%, 150%, 175%, 200% (representative Latin subset + all key categories) */
        if (strcmp(cf->script, "latin") == 0 &&
            (strcmp(cf->id, "inter_var_400") == 0 ||
             strcmp(cf->id, "ibm_plex_sans_reg") == 0 ||
             strcmp(cf->id, "noto_sans_reg") == 0 ||
             strcmp(cf->id, "source_serif_reg") == 0 ||
             strcmp(cf->id, "adwaita_var_400") == 0 ||
             strcmp(cf->id, "adwaita_mono_reg") == 0 ||
             strcmp(cf->id, "liberation_sans_reg") == 0 ||
             strcmp(cf->id, "dejavu_sans_reg") == 0 ||
             strcmp(cf->id, "ubuntu_reg") == 0 ||
             strcmp(cf->id, "geist_mono_reg") == 0 ||
             strcmp(cf->id, "noto_serif_reg") == 0 ||
             strcmp(cf->id, "cantarell_reg") == 0)) {
            for (int li = 0; li < n_logical; li++) {
                double lpx = logical_sizes[li];
                double d_w = 0.0;
                uint32_t d_hash = 0;
                int d_lines = measure_paragraph_wraps(lib, face, cf->wght_override, LATIN_PARAGRAPH,
                                                      lpx, 1.0, MODE_FT_HINTLESS_UNROUNDED, 1, 420.0, &d_w, &d_hash);
                for (int si = 0; si < n_scales; si++) {
                    double sc = scales[si];
                    for (int m = 0; m < MODE_COUNT; m++) {
                        double m_w = 0.0;
                        uint32_t m_hash = 0;
                        int m_lines = measure_paragraph_wraps(lib, face, cf->wght_override, LATIN_PARAGRAPH,
                                                              lpx, sc, (FtPosMode)m, 0, 420.0, &m_w, &m_hash);
                        double dev_px = m_w - d_w;
                        double dev_pct = d_w > 0 ? fabs(dev_px) / d_w * 100.0 : 0.0;
                        fprintf(f_scale, "%s,%s,%.1f,%.4f,%.3f,%s,%.3f,%.3f,%.4f,%.3f,%d,%d,%d,%d\n",
                                cf->id, cf->category, lpx, sc, lpx * sc, FT_MODE_NAMES[m],
                                d_w, m_w, dev_pct, dev_px, m_lines, d_lines, m_lines - d_lines,
                                (m_lines == d_lines && m_hash == d_hash) ? 1 : 0);
                    }
                }
            }
        }

        /* 4. Phase quantization & optical centroid precision + stem darkening + LCD interaction */
        if (strcmp(cf->id, "inter_var_400") == 0 ||
            strcmp(cf->id, "ibm_plex_sans_reg") == 0 ||
            strcmp(cf->id, "noto_sans_reg") == 0 ||
            strcmp(cf->id, "source_serif_reg") == 0 ||
            strcmp(cf->id, "liberation_sans_reg") == 0 ||
            strcmp(cf->id, "dejavu_sans_reg") == 0 ||
            strcmp(cf->id, "adwaita_mono_reg") == 0 ||
            strcmp(cf->id, "noto_serif_reg") == 0) {
            const double ph_ppems[] = { 12.0, 14.0, 16.0, 24.0 };
            const char *ph_glyphs = "Hneilo";
            struct { const char *name; int load_flags; int clearstem; int lcd; } rmodes[] = {
                { "native",         FT_LOAD_TARGET_NORMAL, 0, 0 },
                { "autohint",       FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT, 0, 0 },
                { "hintless",       FT_LOAD_NO_HINTING, 0, 0 },
                { "clearstem",      FT_LOAD_NO_HINTING, 1, 0 },
                { "lcd_hintless",   FT_LOAD_NO_HINTING, 0, 1 },
                { "lcd_clearstem",  FT_LOAD_NO_HINTING, 1, 1 },
                { "lcd_autohint",   FT_LOAD_TARGET_LIGHT | FT_LOAD_FORCE_AUTOHINT, 0, 1 }
            };
            const int buckets[] = { 1, 4, 8, 0 }; /* 0 = continuous 1/64 px */
            for (int pi = 0; pi < 4; pi++) {
                double ppem = ph_ppems[pi];
                for (int rm = 0; rm < 7; rm++) {
                    for (int bi = 0; bi < 4; bi++) {
                        int nb = buckets[bi];
                        for (int gi = 0; ph_glyphs[gi]; gi++) {
                            FT_UInt gid = FT_Get_Char_Index(face, (FT_ULong)ph_glyphs[gi]);
                            if (!gid) continue;
                            /* Ground-truth continuous phase-0 centroid as anchor */
                            GlyphOptical g0 = render_glyph_at_phase(lib, face, cf->wght_override, gid, ppem,
                                                                    rmodes[rm].load_flags, rmodes[rm].clearstem,
                                                                    rmodes[rm].lcd, 0.0, 0);
                            if (g0.sum_alpha <= 0.0) continue;
                            double max_ce = 0.0, sum_ce2 = 0.0;
                            double cmin = 1e9, cmax = -1e9, csum = 0.0, fsum = 0.0;
                            for (int k = 0; k < 16; k++) {
                                double dx = k / 16.0;
                                GlyphOptical gk = render_glyph_at_phase(lib, face, cf->wght_override, gid, ppem,
                                                                        rmodes[rm].load_flags, rmodes[rm].clearstem,
                                                                        rmodes[rm].lcd, dx, nb);
                                double expected_x = g0.x_com + dx;
                                double ce = fabs(gk.x_com - expected_x);
                                if (ce > max_ce) max_ce = ce;
                                sum_ce2 += ce * ce;
                                if (gk.contrast_energy < cmin) cmin = gk.contrast_energy;
                                if (gk.contrast_energy > cmax) cmax = gk.contrast_energy;
                                csum += gk.contrast_energy;
                                fsum += gk.chroma_fringe;
                            }
                            double mean_c = csum / 16.0;
                            double swing = mean_c > 0 ? (cmax - cmin) / mean_c * 100.0 : 0.0;
                            fprintf(f_phase, "%s,%s,%.1f,%s,%d,%c,%.4f,%.4f,%.3f,%.4f,%.4f\n",
                                    cf->id, cf->category, ppem, rmodes[rm].name, nb, ph_glyphs[gi],
                                    max_ce, sqrt(sum_ce2 / 16.0), swing, mean_c, fsum / 16.0);
                        }
                    }
                }
            }
        }

        FT_Done_Face(face);
    }

    fclose(f_kern);
    fclose(f_para);
    fclose(f_scale);
    fclose(f_phase);
    FT_Done_FreeType(lib);
    fprintf(stderr, "Done! Wrote CSVs to %s\n", out_dir);
    return 0;
}
