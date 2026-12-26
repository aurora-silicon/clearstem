/*
 * pixel_aligned_regression_test.c — Bit-exact regression & bleed audit suite for Clearstem
 *
 * Compiles cleanly with:
 *   gcc -O2 -Wall -Wextra pixel_aligned_regression_test.c pixel_aligned_detector.c \
 *       $(pkg-config --cflags freetype2) -L.../ft-build -lfreetype -lm \
 *       -o pixel_aligned_regression_test
 *
 * Run against Clearstem FreeType with clean environment:
 *   env -u CLEARSTEM_DARKEN -u FREETYPE_MACOS_DARKEN -u CLEARSTEM_FT_GAMMA \
 *       -u FREETYPE_MACOS_GAMMA FREETYPE_PROPERTIES="" \
 *       LD_LIBRARY_PATH=.../ft-build ./pixel_aligned_regression_test
 */

#include "pixel_aligned_detector.h"

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include FT_DRIVER_H
#include FT_MODULE_H
#include FT_OUTLINE_H

static const char *TEST_ASCII =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!.,:;-+=()[]/";

typedef struct {
    int            width;
    int            rows;
    int            left;
    int            top;
    FT_Pos         adv_x;
    unsigned char  pixel_mode;
    unsigned char *buf;      /* tightly packed rows * row_bytes */
    int            row_bytes;
} SavedBitmap;

static void
saved_bitmap_free(SavedBitmap *sb)
{
    free(sb->buf);
    memset(sb, 0, sizeof(*sb));
}

static int
render_glyph_copy(FT_Face      face,
                  FT_UInt      gid,
                  FT_Int32     load_flags,
                  FT_Render_Mode rmode,
                  SavedBitmap *out)
{
    memset(out, 0, sizeof(*out));
    if (FT_Load_Glyph(face, gid, load_flags) != 0)
        return -1;
    if (face->glyph->format != FT_GLYPH_FORMAT_BITMAP) {
        if (FT_Render_Glyph(face->glyph, rmode) != 0)
            return -1;
    }
    FT_Bitmap *bm = &face->glyph->bitmap;
    out->width      = (int)bm->width;
    out->rows       = (int)bm->rows;
    out->left       = face->glyph->bitmap_left;
    out->top        = face->glyph->bitmap_top;
    out->adv_x      = face->glyph->advance.x;
    out->pixel_mode = bm->pixel_mode;

    int pitch_abs = bm->pitch < 0 ? -bm->pitch : bm->pitch;
    int row_bytes;
    if (bm->pixel_mode == FT_PIXEL_MODE_MONO)
        row_bytes = (out->width + 7) / 8;
    else if (bm->pixel_mode == FT_PIXEL_MODE_BGRA)
        row_bytes = out->width * 4;
    else
        row_bytes = out->width;

    out->row_bytes = row_bytes;
    if (out->rows > 0 && row_bytes > 0 && bm->buffer) {
        out->buf = (unsigned char *)calloc((size_t)out->rows * (size_t)row_bytes, 1);
        if (!out->buf) return -1;
        for (int y = 0; y < out->rows; y++) {
            const unsigned char *src = (bm->pitch >= 0)
                ? bm->buffer + (size_t)y * (size_t)pitch_abs
                : bm->buffer + (size_t)(out->rows - 1 - y) * (size_t)pitch_abs;
            memcpy(out->buf + (size_t)y * (size_t)row_bytes, src, (size_t)row_bytes);
        }
    }
    return 0;
}

static unsigned char
sample_gray(const SavedBitmap *sb, int gx, int gy)
{
    int lx = gx - sb->left;
    int ly = sb->top - 1 - gy; /* gy is Y-up pixel row: top-1 is row 0 */
    if (lx < 0 || lx >= sb->width || ly < 0 || ly >= sb->rows || !sb->buf)
        return 0;
    return sb->buf[(size_t)ly * (size_t)sb->row_bytes + (size_t)lx];
}

typedef struct {
    int    glyphs_tested;
    int    diff_glyphs;
    long   diff_bytes;
    long   diff_pixels;
    long   bleed_pixels;       /* pixels == 0 in stock, > 0 in test (adjacent-pixel bleed!) */
    long   gray_pixels_stock;  /* pixels in 1..254 in stock */
    long   gray_pixels_test;   /* pixels in 1..254 in test */
    double stem_stock_px;      /* measured left vertical stem width of 'H' in px */
    double stem_test_px;
    int    max_pixel_delta;
    int    bit_exact;
} AuditStats;

static double
measure_H_left_stem_px(FT_Face face, FT_Int32 load_flags)
{
    FT_UInt gi = FT_Get_Char_Index(face, 'H');
    if (!gi) return 0.0;
    if (FT_Load_Glyph(face, gi, load_flags) != 0) return 0.0;
    if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) return 0.0;
    FT_Outline *o = &face->glyph->outline;
    if (o->n_points < 4) return 0.0;

    /* Find the two smallest distinct X coordinates on vertical segments (left stem edges) */
    double xs[64];
    int nxs = 0;
    int start = 0;
    for (int c = 0; c < o->n_contours; c++) {
        int end = o->contours[c];
        int cnt = end - start + 1;
        for (int i = 0; i < cnt; i++) {
            int idx = start + i;
            int nxt = start + ((i + 1) % cnt);
            if (o->points[idx].x == o->points[nxt].x &&
                o->points[idx].y != o->points[nxt].y) {
                double x = o->points[idx].x / 64.0;
                int dup = 0;
                for (int k = 0; k < nxs; k++) {
                    if (fabs(xs[k] - x) < 1e-4) { dup = 1; break; }
                }
                if (!dup && nxs < 64) xs[nxs++] = x;
            }
        }
        start = end + 1;
    }
    if (nxs < 2) return 0.0;
    /* Sort ascending */
    for (int i = 0; i < nxs; i++)
        for (int j = i + 1; j < nxs; j++)
            if (xs[j] < xs[i]) { double t = xs[i]; xs[i] = xs[j]; xs[j] = t; }
    return xs[1] - xs[0];
}

static void
set_tt_darkening(FT_Library lib, FT_Bool enabled)
{
    FT_Bool no_darken = enabled ? 0 : 1;
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &no_darken);
}

static void
set_face_darkening(FT_Face face, int mode)
{
    /* mode: -1 = driver default, 0 = force OFF, 1 = force ON */
    FT_Parameter param;
    FT_Bool val;
    param.tag = FT_PARAM_TAG_STEM_DARKENING;
    if (mode < 0) {
        param.data = NULL;
    } else {
        val = (mode > 0) ? 1 : 0;
        param.data = &val;
    }
    FT_Face_Properties(face, 1, &param);
}

static AuditStats
compare_ascii_face(FT_Library     lib,
                   const char    *path,
                   int            ppem,
                   FT_Int32       load_flags,
                   FT_Render_Mode rmode,
                   FT_Bool        test_tt_darken,
                   int            test_face_override) /* -1=default, 0=off, 1=on */
{
    AuditStats st;
    memset(&st, 0, sizeof(st));
    st.bit_exact = 1;

    FT_Face face_stock = NULL, face_test = NULL;
    if (FT_New_Face(lib, path, 0, &face_stock) != 0 ||
        FT_New_Face(lib, path, 0, &face_test) != 0) {
        st.bit_exact = 0;
        if (face_stock) FT_Done_Face(face_stock);
        if (face_test)  FT_Done_Face(face_test);
        return st;
    }

    FT_Set_Pixel_Sizes(face_stock, 0, (FT_UInt)ppem);
    FT_Set_Pixel_Sizes(face_test,  0, (FT_UInt)ppem);

    /* Measure 'H' left stem width before and after darkening */
    set_tt_darkening(lib, 0);
    set_face_darkening(face_stock, -1);
    st.stem_stock_px = measure_H_left_stem_px(face_stock, load_flags);

    set_tt_darkening(lib, test_tt_darken);
    set_face_darkening(face_test, test_face_override);
    st.stem_test_px = measure_H_left_stem_px(face_test, load_flags);

    for (const char *p = TEST_ASCII; *p; p++) {
        FT_UInt gi = FT_Get_Char_Index(face_stock, (FT_ULong)(unsigned char)*p);
        if (!gi) continue;

        SavedBitmap sb_stock, sb_test;
        set_tt_darkening(lib, 0);
        set_face_darkening(face_stock, -1);
        if (render_glyph_copy(face_stock, gi, load_flags, rmode, &sb_stock) != 0)
            continue;

        set_tt_darkening(lib, test_tt_darken);
        set_face_darkening(face_test, test_face_override);
        if (render_glyph_copy(face_test, gi, load_flags, rmode, &sb_test) != 0) {
            saved_bitmap_free(&sb_stock);
            continue;
        }

        st.glyphs_tested++;

        int glyph_diff = 0;
        if (sb_stock.width != sb_test.width ||
            sb_stock.rows  != sb_test.rows  ||
            sb_stock.left  != sb_test.left  ||
            sb_stock.top   != sb_test.top   ||
            sb_stock.adv_x != sb_test.adv_x ||
            sb_stock.pixel_mode != sb_test.pixel_mode) {
            glyph_diff = 1;
        }

        if (rmode == FT_RENDER_MODE_MONO || sb_stock.pixel_mode == FT_PIXEL_MODE_MONO) {
            size_t len_s = (size_t)sb_stock.rows * (size_t)sb_stock.row_bytes;
            size_t len_t = (size_t)sb_test.rows  * (size_t)sb_test.row_bytes;
            size_t maxl = len_s > len_t ? len_s : len_t;
            for (size_t i = 0; i < maxl; i++) {
                unsigned char a = (i < len_s && sb_stock.buf) ? sb_stock.buf[i] : 0;
                unsigned char b = (i < len_t && sb_test.buf)  ? sb_test.buf[i]  : 0;
                if (a != b) {
                    st.diff_bytes++;
                    glyph_diff = 1;
                    unsigned char x = a ^ b;
                    while (x) { st.diff_pixels += (x & 1); x >>= 1; }
                    st.max_pixel_delta = 255;
                }
            }
        } else {
            /* Compare in aligned global glyph coordinates so bbox expansion shows exact bleed */
            int x0 = sb_stock.left < sb_test.left ? sb_stock.left : sb_test.left;
            int x1_s = sb_stock.left + sb_stock.width;
            int x1_t = sb_test.left  + sb_test.width;
            int x1 = x1_s > x1_t ? x1_s : x1_t;

            int y1 = sb_stock.top > sb_test.top ? sb_stock.top : sb_test.top;
            int y0_s = sb_stock.top - sb_stock.rows;
            int y0_t = sb_test.top  - sb_test.rows;
            int y0 = y0_s < y0_t ? y0_s : y0_t;

            for (int gy = y0; gy < y1; gy++) {
                for (int gx = x0; gx < x1; gx++) {
                    unsigned char vs = sample_gray(&sb_stock, gx, gy);
                    unsigned char vt = sample_gray(&sb_test,  gx, gy);
                    if (vs > 0 && vs < 255) st.gray_pixels_stock++;
                    if (vt > 0 && vt < 255) st.gray_pixels_test++;
                    if (vs != vt) {
                        st.diff_bytes++;
                        st.diff_pixels++;
                        glyph_diff = 1;
                        int d = abs((int)vt - (int)vs);
                        if (d > st.max_pixel_delta) st.max_pixel_delta = d;
                        if (vs == 0 && vt > 0) st.bleed_pixels++;
                    }
                }
            }
        }

        if (glyph_diff) {
            st.diff_glyphs++;
            st.bit_exact = 0;
        }

        saved_bitmap_free(&sb_stock);
        saved_bitmap_free(&sb_test);
    }

    FT_Done_Face(face_stock);
    FT_Done_Face(face_test);
    return st;
}

static AuditStats
compare_embedded_bitmap_font(FT_Library lib, const char *path)
{
    AuditStats st;
    memset(&st, 0, sizeof(st));
    st.bit_exact = 1;

    FT_Face f_stock = NULL, f_test = NULL;
    if (FT_New_Face(lib, path, 0, &f_stock) != 0 ||
        FT_New_Face(lib, path, 0, &f_test) != 0) {
        st.bit_exact = 0;
        if (f_stock) FT_Done_Face(f_stock);
        if (f_test)  FT_Done_Face(f_test);
        return st;
    }

    if (f_stock->num_fixed_sizes <= 0 ||
        FT_Select_Size(f_stock, 0) != 0 ||
        FT_Select_Size(f_test, 0) != 0) {
        st.bit_exact = 0;
        FT_Done_Face(f_stock);
        FT_Done_Face(f_test);
        return st;
    }

    FT_UInt gi = 0;
    FT_ULong ch = FT_Get_First_Char(f_stock, &gi);
    while (gi != 0 && st.glyphs_tested < 20) {
        set_tt_darkening(lib, 0);
        if (FT_Load_Glyph(f_stock, gi, FT_LOAD_COLOR) == 0 &&
            f_stock->glyph->format == FT_GLYPH_FORMAT_BITMAP &&
            f_stock->glyph->bitmap.width > 0 &&
            f_stock->glyph->bitmap.rows > 0) {
            SavedBitmap s1, s2;
            render_glyph_copy(f_stock, gi, FT_LOAD_COLOR, FT_RENDER_MODE_NORMAL, &s1);
            set_tt_darkening(lib, 1);
            render_glyph_copy(f_test, gi, FT_LOAD_COLOR, FT_RENDER_MODE_NORMAL, &s2);

            st.glyphs_tested++;
            size_t len1 = (size_t)s1.rows * (size_t)s1.row_bytes;
            size_t len2 = (size_t)s2.rows * (size_t)s2.row_bytes;
            int gdiff = (s1.width != s2.width || s1.rows != s2.rows ||
                         s1.left != s2.left || s1.top != s2.top ||
                         s1.pixel_mode != s2.pixel_mode || len1 != len2);
            size_t minl = len1 < len2 ? len1 : len2;
            for (size_t i = 0; i < minl; i++) {
                if (s1.buf[i] != s2.buf[i]) {
                    st.diff_bytes++;
                    gdiff = 1;
                    int d = abs((int)s2.buf[i] - (int)s1.buf[i]);
                    if (d > st.max_pixel_delta) st.max_pixel_delta = d;
                }
            }
            if (gdiff) {
                st.diff_glyphs++;
                st.bit_exact = 0;
            }
            saved_bitmap_free(&s1);
            saved_bitmap_free(&s2);
        }
        ch = FT_Get_Next_Char(f_stock, ch, &gi);
    }

    FT_Done_Face(f_stock);
    FT_Done_Face(f_test);
    return st;
}

static void
write_csv_row(FILE *csv,
              const char *test_case,
              const char *font_id,
              int ppem,
              const char *mode,
              PixelAlignedClass cls,
              const AuditStats *st)
{
    fprintf(csv,
            "%s,%s,%d,%s,%s,%d,%d,%ld,%ld,%ld,%ld,%ld,%.4f,%.4f,%d,%d\n",
            test_case, font_id, ppem, mode, clearstem_pixel_class_name(cls),
            st->glyphs_tested, st->diff_glyphs, st->diff_bytes, st->diff_pixels,
            st->bleed_pixels, st->gray_pixels_stock, st->gray_pixels_test,
            st->stem_stock_px, st->stem_test_px, st->max_pixel_delta,
            st->bit_exact);
}

/* Dump exact FreeType-rendered pixel buffers for visual comparison PNG */
static void
dump_visual_string(FILE       *jf,
                   FT_Library  lib,
                   const char *label,
                   const char *path,
                   int         ppem,
                   const char *text,
                   FT_Bool     darken,
                   int         face_override,
                   int         first_entry)
{
    FT_Face face = NULL;
    if (FT_New_Face(lib, path, 0, &face) != 0)
        return;
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    set_tt_darkening(lib, darken);
    set_face_darkening(face, face_override);

    /* Canvas: cell_w * len + padding, height = ppem + 4 */
    int len = (int)strlen(text);
    int pad_x = 2;
    int baseline_y = (int)round((double)ppem * 0.80) + 1;
    int canvas_h = ppem + 4;

    /* Compute total advance */
    int pen_x = pad_x;
    for (int i = 0; i < len; i++) {
        FT_UInt gi = FT_Get_Char_Index(face, (FT_ULong)(unsigned char)text[i]);
        FT_Load_Glyph(face, gi, FT_LOAD_NO_HINTING);
        pen_x += (int)round(face->glyph->advance.x / 64.0);
    }
    int canvas_w = pen_x + pad_x + 2;
    unsigned char *img = (unsigned char *)calloc((size_t)canvas_w * (size_t)canvas_h, 1);

    pen_x = pad_x;
    for (int i = 0; i < len; i++) {
        FT_UInt gi = FT_Get_Char_Index(face, (FT_ULong)(unsigned char)text[i]);
        if (FT_Load_Glyph(face, gi, FT_LOAD_NO_HINTING) == 0 &&
            FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) == 0) {
            FT_Bitmap *bm = &face->glyph->bitmap;
            int gx0 = pen_x + face->glyph->bitmap_left;
            int gy0 = baseline_y - face->glyph->bitmap_top;
            for (unsigned int y = 0; y < bm->rows; y++) {
                for (unsigned int x = 0; x < bm->width; x++) {
                    int dx = gx0 + (int)x;
                    int dy = gy0 + (int)y;
                    if (dx >= 0 && dx < canvas_w && dy >= 0 && dy < canvas_h) {
                        unsigned char v = bm->buffer[y * (unsigned int)bm->pitch + x];
                        unsigned char cur = img[dy * canvas_w + dx];
                        int sum = (int)cur + (int)v;
                        img[dy * canvas_w + dx] = (unsigned char)(sum > 255 ? 255 : sum);
                    }
                }
            }
            pen_x += (int)round(face->glyph->advance.x / 64.0);
        }
    }

    fprintf(jf, "%s  \"%s\": {\n", first_entry ? "" : ",\n", label);
    fprintf(jf, "    \"ppem\": %d, \"text\": \"%s\", \"width\": %d, \"height\": %d, \"baseline\": %d, \"pixels\": [",
            ppem, text, canvas_w, canvas_h, baseline_y);
    for (int i = 0; i < canvas_w * canvas_h; i++) {
        fprintf(jf, "%s%u", i == 0 ? "" : ",", (unsigned)img[i]);
    }
    fprintf(jf, "]\n  }");

    free(img);
    FT_Done_Face(face);
}

int
main(void)
{
    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) {
        fprintf(stderr, "ERROR: FT_Init_FreeType failed\n");
        return 1;
    }

    /* Configure Clearstem's exact production darkening curve */
    FT_Int clearstem_curve[8] = {500, 325, 1000, 250, 1667, 200, 2333, 0};
    if (FT_Property_Set(lib, "truetype", "darkening-parameters", clearstem_curve) != 0) {
        fprintf(stderr, "ERROR: FT_Property_Set(truetype:darkening-parameters) failed — "
                        "is LD_LIBRARY_PATH pointing to Clearstem FreeType?\n");
        FT_Done_FreeType(lib);
        return 1;
    }

    FILE *csv = fopen("results/pixel_aligned_audit.csv", "w");
    if (!csv) {
        fprintf(stderr, "ERROR: cannot open results/pixel_aligned_audit.csv\n");
        FT_Done_FreeType(lib);
        return 1;
    }
    fprintf(csv,
            "test_case,font_id,ppem,mode,detector_class,glyphs_tested,diff_glyphs,"
            "diff_bytes,diff_pixels,bleed_pixels,gray_pixels_stock,gray_pixels_test,"
            "stem_width_stock_px,stem_width_test_px,max_pixel_delta,bit_exact_pass\n");

    int failures = 0;
    int checks_passed = 0;

    struct {
        const char *id;
        const char *path;
        int         ppem;
        int         expect_detected;
        int         optional;
    } targets[] = {
        {"SyntheticPixel6x10",        "fixtures/SyntheticPixel6x10.ttf",                   10, 1, 0},
        {"SyntheticPixel6x10",        "fixtures/SyntheticPixel6x10.ttf",                   20, 1, 0},
        {"SyntheticPixel6x10",        "fixtures/SyntheticPixel6x10.ttf",                   13, 0, 0},
        {"SyntheticPixel12x20Retina", "fixtures/SyntheticPixel12x20Retina.ttf",            20, 1, 0},
        {"Unbroken-Regular",          ".fonts/UnbrokenFont/Unbroken-Regular.ttf",          10, 1, 1},
        {"Unbroken-Regular",          ".fonts/UnbrokenFont/Unbroken-Regular.ttf",          20, 1, 1},
        {"Unbroken-Regular",          ".fonts/UnbrokenFont/Unbroken-Regular.ttf",          13, 0, 1},
        {"Unbroken-Retina-Regular",   ".fonts/UnbrokenFont/Unbroken-Retina-Regular.ttf",   20, 1, 1},
        {"Unbroken-Retina-Bold",      ".fonts/UnbrokenFont/Unbroken-Retina-Bold.ttf",      20, 1, 1},
        {"Unbroken12-Retina-Regular", ".fonts/UnbrokenFont/Unbroken12-Retina-Regular.ttf", 24, 1, 1},
        {"InterVariable",             "/usr/share/fonts/inter/InterVariable.ttf",          14, 0, 1},
        {"LiberationMono-Regular",    "/usr/share/fonts/liberation/LiberationMono-Regular.ttf", 14, 0, 1},
    };

    printf("==================================================================================\n");
    printf("CLEARSTEM PIXEL-ALIGNED FONT BIT-EXACT REGRESSION & BLEED AUDIT\n");
    printf("==================================================================================\n");

    for (size_t i = 0; i < sizeof(targets) / sizeof(targets[0]); i++) {
        FT_Face probe = NULL;
        if (FT_New_Face(lib, targets[i].path, 0, &probe) != 0) {
            if (!targets[i].optional) {
                fprintf(stderr, "FAIL: required fixture missing: %s\n", targets[i].path);
                failures++;
            } else {
                printf("SKIP optional font: %s\n", targets[i].id);
            }
            continue;
        }
        PixelAlignedReport rep;
        PixelAlignedClass cls = clearstem_detect_pixel_aligned(probe, targets[i].ppem, &rep);
        FT_Done_Face(probe);

        /* Verify detector expectation */
        int detected = (cls != PIXEL_CLASS_NONE);
        if (detected != targets[i].expect_detected) {
            fprintf(stderr, "FAIL detector expectation for %s @ %dppem: got %s, expected %s\n",
                    targets[i].id, targets[i].ppem, clearstem_pixel_class_name(cls),
                    targets[i].expect_detected ? "DETECTED" : "NONE");
            failures++;
        } else {
            checks_passed++;
        }

        /* 1. Unguarded Clearstem (truetype:no-stem-darkening=0) */
        AuditStats st_unguarded = compare_ascii_face(
            lib, targets[i].path, targets[i].ppem,
            FT_LOAD_NO_HINTING, FT_RENDER_MODE_NORMAL, 1, -1);
        write_csv_row(csv, "unguarded_clearstem", targets[i].id, targets[i].ppem,
                      "GRAY_UNGUARDED", cls, &st_unguarded);

        /* 2. Per-face FT_PARAM_TAG_STEM_DARKENING = 0 */
        AuditStats st_face_off = compare_ascii_face(
            lib, targets[i].path, targets[i].ppem,
            FT_LOAD_NO_HINTING, FT_RENDER_MODE_NORMAL, 1, 0);
        write_csv_row(csv, "per_face_override_off", targets[i].id, targets[i].ppem,
                      "GRAY_FACE_PROP_0", cls, &st_face_off);
        if (!st_face_off.bit_exact || st_face_off.diff_bytes != 0) {
            fprintf(stderr, "FAIL per-face override not bit-exact: %s @ %dppem (diff_bytes=%ld)\n",
                    targets[i].id, targets[i].ppem, st_face_off.diff_bytes);
            failures++;
        } else {
            checks_passed++;
        }

        /* 3. Monochrome rendering path (FT_LOAD_TARGET_MONO | FT_LOAD_MONOCHROME) */
        AuditStats st_mono = compare_ascii_face(
            lib, targets[i].path, targets[i].ppem,
            FT_LOAD_NO_HINTING | FT_LOAD_TARGET_MONO | FT_LOAD_MONOCHROME,
            FT_RENDER_MODE_MONO, 1, -1);
        write_csv_row(csv, "monochrome_path", targets[i].id, targets[i].ppem,
                      "MONO_UNGUARDED", cls, &st_mono);
        if (!st_mono.bit_exact || st_mono.diff_bytes != 0) {
            fprintf(stderr, "FAIL monochrome path not bit-exact: %s @ %dppem (diff_bytes=%ld)\n",
                    targets[i].id, targets[i].ppem, st_mono.diff_bytes);
            failures++;
        } else {
            checks_passed++;
        }

        /* 4. Detector-gated Clearstem */
        int gated_override = (cls != PIXEL_CLASS_NONE) ? 0 : -1;
        AuditStats st_gated = compare_ascii_face(
            lib, targets[i].path, targets[i].ppem,
            FT_LOAD_NO_HINTING, FT_RENDER_MODE_NORMAL, 1, gated_override);
        write_csv_row(csv, "detector_gated", targets[i].id, targets[i].ppem,
                      "GRAY_DETECTOR_GATED", cls, &st_gated);
        if (targets[i].expect_detected) {
            if (!st_gated.bit_exact || st_gated.diff_bytes != 0 || st_gated.bleed_pixels != 0) {
                fprintf(stderr, "FAIL detector-gated not bit-exact: %s @ %dppem\n",
                        targets[i].id, targets[i].ppem);
                failures++;
            } else {
                checks_passed++;
            }
        } else {
            /* Normal / off-grid fonts MUST NOT be suppressed by detector */
            if (st_gated.diff_bytes != st_unguarded.diff_bytes) {
                fprintf(stderr, "FAIL detector unexpectedly altered normal/off-grid %s @ %dppem\n",
                        targets[i].id, targets[i].ppem);
                failures++;
            } else {
                checks_passed++;
            }
        }

        printf("%-26s @%2dppem [%-13s] | Unguarded: diff_px=%5ld bleed=%4ld stem=%.3f->%.3fpx | "
               "FaceOff=%s Mono=%s Gated=%s\n",
               targets[i].id, targets[i].ppem, clearstem_pixel_class_name(cls),
               st_unguarded.diff_pixels, st_unguarded.bleed_pixels,
               st_unguarded.stem_stock_px, st_unguarded.stem_test_px,
               st_face_off.bit_exact ? "EXACT" : "FAIL",
               st_mono.bit_exact ? "EXACT" : "FAIL",
               targets[i].expect_detected
                   ? (st_gated.bit_exact ? "EXACT" : "FAIL")
                   : "DARKENED");
    }

    /* 5. Embedded bitmap strike preservation (CBDT/CBLC in NotoColorEmoji.ttf) */
    const char *emoji_path = "/usr/share/fonts/noto/NotoColorEmoji.ttf";
    FT_Face eface = NULL;
    if (FT_New_Face(lib, emoji_path, 0, &eface) == 0) {
        FT_Done_Face(eface);
        AuditStats st_cbdt = compare_embedded_bitmap_font(lib, emoji_path);
        write_csv_row(csv, "embedded_bitmap_cbdt", "NotoColorEmoji", 109,
                      "CBDT_BITMAP_STRIKE", PIXEL_CLASS_NONE, &st_cbdt);
        if (!st_cbdt.bit_exact || st_cbdt.diff_bytes != 0 || st_cbdt.glyphs_tested == 0) {
            fprintf(stderr, "FAIL embedded bitmap (CBDT) not bit-exact! diff_bytes=%ld tested=%d\n",
                    st_cbdt.diff_bytes, st_cbdt.glyphs_tested);
            failures++;
        } else {
            checks_passed++;
        }
        printf("%-26s @109px  [BITMAP_STRIKE] | CBDT glyphs=%d diff_bytes=%ld -> %s\n",
               "NotoColorEmoji (CBDT)", st_cbdt.glyphs_tested, st_cbdt.diff_bytes,
               st_cbdt.bit_exact ? "BIT-EXACT" : "FAIL");
    } else {
        printf("SKIP embedded bitmap test: %s not installed\n", emoji_path);
    }

    /* Dump exact rasterized pixel buffers for render_comparison.py */
    FILE *jf = fopen("results/visual_buffers.json", "w");
    if (jf) {
        fprintf(jf, "{\n");
        const char *sample = "Hello 01";
        dump_visual_string(jf, lib, "synth6x10_stock",     "fixtures/SyntheticPixel6x10.ttf", 10, sample, 0, -1, 1);
        dump_visual_string(jf, lib, "synth6x10_unguarded", "fixtures/SyntheticPixel6x10.ttf", 10, sample, 1, -1, 0);
        dump_visual_string(jf, lib, "synth6x10_guarded",   "fixtures/SyntheticPixel6x10.ttf", 10, sample, 1,  0, 0);

        FT_Face uf = NULL;
        if (FT_New_Face(lib, ".fonts/UnbrokenFont/Unbroken-Regular.ttf", 0, &uf) == 0) {
            FT_Done_Face(uf);
            dump_visual_string(jf, lib, "unbroken10_stock",     ".fonts/UnbrokenFont/Unbroken-Regular.ttf", 10, sample, 0, -1, 0);
            dump_visual_string(jf, lib, "unbroken10_unguarded", ".fonts/UnbrokenFont/Unbroken-Regular.ttf", 10, sample, 1, -1, 0);
            dump_visual_string(jf, lib, "unbroken10_guarded",   ".fonts/UnbrokenFont/Unbroken-Regular.ttf", 10, sample, 1,  0, 0);
        }
        if (FT_New_Face(lib, ".fonts/UnbrokenFont/Unbroken-Retina-Regular.ttf", 0, &uf) == 0) {
            FT_Done_Face(uf);
            dump_visual_string(jf, lib, "unbroken20_stock",     ".fonts/UnbrokenFont/Unbroken-Retina-Regular.ttf", 20, "Hi 01", 0, -1, 0);
            dump_visual_string(jf, lib, "unbroken20_unguarded", ".fonts/UnbrokenFont/Unbroken-Retina-Regular.ttf", 20, "Hi 01", 1, -1, 0);
            dump_visual_string(jf, lib, "unbroken20_guarded",   ".fonts/UnbrokenFont/Unbroken-Retina-Regular.ttf", 20, "Hi 01", 1,  0, 0);
        }
        fprintf(jf, "\n}\n");
        fclose(jf);
    }

    fclose(csv);
    FT_Done_FreeType(lib);

    printf("==================================================================================\n");
    printf("REGRESSION RESULT: %d checks passed, %d failures.\n", checks_passed, failures);
    printf("Outputs: results/pixel_aligned_audit.csv, results/visual_buffers.json\n");
    printf("==================================================================================\n");

    return failures == 0 ? 0 : 1;
}
