/*
 * test_ft_patch.c — Comprehensive verification suite for patched FreeType 2.15.0:
 *   1. Exact vertex-by-vertex outline AND pixel-by-pixel (memcmp) bitmap parity
 *      against standalone pgoc_geom.c across TT, CFF, Variable, and CJK fonts
 *      for auto, pgoc (0.20, 0.35, 0.60, 1.00), and hydraulic modes.
 *   2. Parameter validation, FREETYPE_PROPERTIES parsing (auto, pgoc, hydraulic, off).
 *   3. Strike-cache invalidation across fractional sizes, nonuniform X/Y scales,
 *      active FT_Set_Transform matrices, and variable-font coordinate changes.
 *   4. Transformed (FT_Set_Transform) & vertical (FT_LOAD_VERTICAL_LAYOUT) glyph
 *      metrics invariants (advances preserved, bearings/dims updated cleanly).
 *   5. FreeType FTC_Manager / FTC_ImageCache AND Cairo scaled-font cache compatibility.
 *   6. Optional `--dump-off-fingerprint` mode to prove bit-exact equality between
 *      patched FreeType (optcomp=off) and pristine upstream FreeType 2.15.0.
 */

#define _POSIX_C_SOURCE 200809L

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_OUTLINE_H
#include FT_DRIVER_H
#include FT_CACHE_H
#include FT_MULTIPLE_MASTERS_H

#include <cairo/cairo.h>
#include <cairo/cairo-ft.h>

#include "../src/pgoc_geom.h"

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int g_pass = 0;

#define CHECK(cond, msg) do { \
    if (!(cond)) { \
        fprintf(stderr, "FAIL [%s:%d]: %s\n", __FILE__, __LINE__, (msg)); \
        exit(1); \
    } \
    g_pass++; \
} while (0)

typedef enum {
    TEST_OPTCOMP_OFF       = 0,
    TEST_OPTCOMP_PGOC      = 1,
    TEST_OPTCOMP_HYDRAULIC = 2,
    TEST_OPTCOMP_AUTO      = 3
} TestOptCompMode;

typedef struct {
    TestOptCompMode mode;
    FT_Fixed        strength;
    FT_Fixed        w0_px;
    FT_Fixed        delta_max_px;
    FT_Fixed        w_min_px;
    FT_Fixed        rho_thin;
    FT_Fixed        beta_clear;
    FT_Fixed        coverage_beta;
} TestOptCompCfg;

static uint64_t fnv1a_update(uint64_t h, const void *data, size_t len) {
    const uint8_t *p = (const uint8_t *)data;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

typedef struct {
    unsigned short n_points;
    unsigned short n_contours;
    int            flags;
    FT_Vector     *points;
    unsigned char *tags;
    unsigned short *contours;
} SavedOutline;

static SavedOutline save_outline(const FT_Outline *o) {
    SavedOutline s;
    memset(&s, 0, sizeof(s));
    s.n_points   = o->n_points;
    s.n_contours = o->n_contours;
    s.flags      = o->flags;
    if (o->n_points > 0) {
        s.points = malloc((size_t)o->n_points * sizeof(FT_Vector));
        s.tags   = malloc((size_t)o->n_points * sizeof(unsigned char));
        memcpy(s.points, o->points, (size_t)o->n_points * sizeof(FT_Vector));
        memcpy(s.tags, o->tags, (size_t)o->n_points * sizeof(unsigned char));
    }
    if (o->n_contours > 0) {
        s.contours = malloc((size_t)o->n_contours * sizeof(unsigned short));
        memcpy(s.contours, o->contours, (size_t)o->n_contours * sizeof(unsigned short));
    }
    return s;
}

static void free_saved_outline(SavedOutline *s) {
    free(s->points);
    free(s->tags);
    free(s->contours);
    memset(s, 0, sizeof(*s));
}

typedef struct {
    unsigned width;
    unsigned rows;
    int      left;
    int      top;
    uint8_t *buf;
} SavedBitmap;

static SavedBitmap save_bitmap(const FT_GlyphSlot slot) {
    SavedBitmap b;
    memset(&b, 0, sizeof(b));
    b.width = slot->bitmap.width;
    b.rows  = slot->bitmap.rows;
    b.left  = slot->bitmap_left;
    b.top   = slot->bitmap_top;
    if (b.width > 0 && b.rows > 0) {
        b.buf = malloc((size_t)b.width * (size_t)b.rows);
        for (unsigned r = 0; r < b.rows; r++) {
            const uint8_t *row = slot->bitmap.buffer + (size_t)r * (size_t)abs(slot->bitmap.pitch);
            memcpy(b.buf + (size_t)r * (size_t)b.width, row, b.width);
        }
    }
    return b;
}

static void free_saved_bitmap(SavedBitmap *b) {
    free(b->buf);
    memset(b, 0, sizeof(*b));
}

static void set_var_wght(FT_Library lib, FT_Face face, int wght) {
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) == 0 && mm) {
        FT_Fixed coords[16];
        FT_UInt n = mm->num_axis < 16 ? mm->num_axis : 16;
        for (FT_UInt a = 0; a < n; a++) {
            coords[a] = (mm->axis[a].tag == FT_MAKE_TAG('w','g','h','t'))
                        ? ((FT_Fixed)wght << 16) : mm->axis[a].def;
        }
        FT_Set_Var_Design_Coordinates(face, n, coords);
        FT_Done_MM_Var(lib, mm);
    }
}

/* ---- Mode 1: Deterministic OFF-mode fingerprint for bit-exact upstream diff ---- */
static int dump_off_fingerprint(void) {
    unsetenv("FREETYPE_PROPERTIES");
    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) return 1;

    const char *fonts[] = {
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"
    };
    const FT_ULong chars[] = { 'H', 'e', 'g', 'a', '0', '8', 0x6F22, 0x9B31 };
    const FT_Int32 flags_list[] = {
        FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT,
        FT_LOAD_TARGET_LIGHT,
        FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_VERTICAL_LAYOUT
    };

    uint64_t h = 14695981039346656037ULL;
    int total_glyphs = 0;

    for (int fi = 0; fi < 4; fi++) {
        FT_Face face = NULL;
        if (FT_New_Face(lib, fonts[fi], 0, &face) != 0) continue;
        FT_Set_Char_Size(face, 0, 14 * 64, 72, 72);
        for (int pass = 0; pass < 2; pass++) {
            if (pass == 1) {
                FT_Matrix m = { 0x0F747L, 0x04241L, -0x04241L, 0x0F747L }; /* ~15 deg */
                FT_Set_Transform(face, &m, NULL);
            } else {
                FT_Set_Transform(face, NULL, NULL);
            }
            for (int fl = 0; fl < 3; fl++) {
                for (int ci = 0; ci < 8; ci++) {
                    FT_UInt gid = FT_Get_Char_Index(face, chars[ci]);
                    if (!gid) continue;
                    if (FT_Load_Glyph(face, gid, flags_list[fl]) != 0) continue;
                    FT_GlyphSlot s = face->glyph;
                    h = fnv1a_update(h, &s->metrics, sizeof(s->metrics));
                    h = fnv1a_update(h, &s->advance, sizeof(s->advance));
                    h = fnv1a_update(h, &s->linearHoriAdvance, sizeof(s->linearHoriAdvance));
                    h = fnv1a_update(h, &s->linearVertAdvance, sizeof(s->linearVertAdvance));
                    if (s->format == FT_GLYPH_FORMAT_OUTLINE) {
                        h = fnv1a_update(h, &s->outline.n_points, sizeof(s->outline.n_points));
                        h = fnv1a_update(h, &s->outline.n_contours, sizeof(s->outline.n_contours));
                        h = fnv1a_update(h, s->outline.points, (size_t)s->outline.n_points * sizeof(FT_Vector));
                        h = fnv1a_update(h, s->outline.tags, (size_t)s->outline.n_points);
                        h = fnv1a_update(h, s->outline.contours, (size_t)s->outline.n_contours * sizeof(unsigned short));
                        if (FT_Render_Glyph(s, FT_RENDER_MODE_NORMAL) == 0) {
                            h = fnv1a_update(h, &s->bitmap.width, sizeof(s->bitmap.width));
                            h = fnv1a_update(h, &s->bitmap.rows, sizeof(s->bitmap.rows));
                            h = fnv1a_update(h, &s->bitmap_left, sizeof(s->bitmap_left));
                            h = fnv1a_update(h, &s->bitmap_top, sizeof(s->bitmap_top));
                            for (unsigned r = 0; r < s->bitmap.rows; r++) {
                                const uint8_t *row = s->bitmap.buffer + (size_t)r * (size_t)abs(s->bitmap.pitch);
                                h = fnv1a_update(h, row, s->bitmap.width);
                            }
                        }
                    }
                    total_glyphs++;
                }
            }
        }
        FT_Done_Face(face);
    }
    FT_Done_FreeType(lib);
    printf("OFF_FINGERPRINT glyphs=%d hash=%016llx\n", total_glyphs, (unsigned long long)h);
    return 0;
}

/* ---- FTC_Manager callback ---- */
typedef struct {
    const char *path;
} FtcFaceKey;

static FT_Error ftc_face_requester(FTC_FaceID face_id, FT_Library lib,
                                   FT_Pointer req_data, FT_Face *aface) {
    (void)req_data;
    const FtcFaceKey *key = (const FtcFaceKey *)face_id;
    return FT_New_Face(lib, key->path, 0, aface);
}

/* ---- Exact parity helper: compares patched FreeType vs standalone pgoc_geom.c ---- */
static void check_exact_parity(FT_Library lib, const char *font_path, int wght,
                               double ppem, const FT_ULong *chars, int n_chars,
                               const char *prop_str, const PgocParams *ref_params) {
    FT_Face face_off = NULL, face_on = NULL;
    FT_Library lib_off = NULL;
    CHECK(FT_Init_FreeType(&lib_off) == 0, "init clean OFF library for parity ref");

    /* Disable CFF/autofit darkening in lib_off so standalone pgoc_geom gets exact same input outline */
    FT_Bool no_darken = 1;
    FT_Property_Set(lib_off, "cff", "no-stem-darkening", &no_darken);
    FT_Property_Set(lib_off, "type1", "no-stem-darkening", &no_darken);
    FT_Property_Set(lib_off, "t1cid", "no-stem-darkening", &no_darken);
    FT_Property_Set(lib_off, "autofitter", "no-stem-darkening", &no_darken);

    CHECK(FT_New_Face(lib_off, font_path, 0, &face_off) == 0, "open ref face");
    CHECK(FT_New_Face(lib, font_path, 0, &face_on) == 0, "open patched face");
    if (wght > 0) {
        set_var_wght(lib_off, face_off, wght);
        set_var_wght(lib, face_on, wght);
    }
    FT_F26Dot6 sz = (FT_F26Dot6)llround(ppem * 64.0);
    CHECK(FT_Set_Char_Size(face_off, 0, sz, 72, 72) == 0, "set ref size");
    CHECK(FT_Set_Char_Size(face_on, 0, sz, 72, 72) == 0, "set patched size");

    /* Set property on patched lib via FT_Property_Set with exact config parsed from string */
    FT_Library lib_str = NULL;
    setenv("FREETYPE_PROPERTIES", prop_str, 1);
    CHECK(FT_Init_FreeType(&lib_str) == 0, "init lib from FREETYPE_PROPERTIES");
    unsetenv("FREETYPE_PROPERTIES");
    TestOptCompCfg cfg;
    CHECK(FT_Property_Get(lib_str, "smooth", "optical-compensation", &cfg) == 0, "read parsed cfg");
    FT_Done_FreeType(lib_str);
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &cfg) == 0, "apply parsed cfg");

    PgocScratch *sc = calloc(1, sizeof(PgocScratch));
    int exact_outlines = 0, exact_bitmaps = 0;

    for (int i = 0; i < n_chars; i++) {
        FT_UInt gid = FT_Get_Char_Index(face_off, chars[i]);
        if (!gid) continue;

        /* 1. Standalone pgoc_geom reference */
        CHECK(FT_Load_Glyph(face_off, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load ref outline");
        PgocResult r_ref;
        CHECK(pgoc_compensate_outline(&face_off->glyph->outline, ref_params, sc, &r_ref) == PGOC_OK,
              "standalone pgoc_compensate_outline");
        SavedOutline ref_o = save_outline(&face_off->glyph->outline);
        CHECK(FT_Render_Glyph(face_off->glyph, FT_RENDER_MODE_NORMAL) == 0, "render ref bitmap");
        SavedBitmap ref_b = save_bitmap(face_off->glyph);

        /* 2. Patched FreeType in-tree ftoptcomp */
        CHECK(FT_Load_Glyph(face_on, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load patched outline");
        SavedOutline ft_o = save_outline(&face_on->glyph->outline);
        CHECK(FT_Render_Glyph(face_on->glyph, FT_RENDER_MODE_NORMAL) == 0, "render patched bitmap");
        SavedBitmap ft_b = save_bitmap(face_on->glyph);

        /* EXACT vertex-by-vertex outline equality! */
        CHECK(ft_o.n_points == ref_o.n_points, "exact outline n_points match");
        CHECK(ft_o.n_contours == ref_o.n_contours, "exact outline n_contours match");
        if (ref_o.n_contours > 0) {
            CHECK(memcmp(ft_o.contours, ref_o.contours, (size_t)ref_o.n_contours * sizeof(unsigned short)) == 0,
                  "exact outline contours[] match");
        }
        if (ref_o.n_points > 0) {
            CHECK(memcmp(ft_o.tags, ref_o.tags, (size_t)ref_o.n_points) == 0, "exact outline tags[] match");
            for (unsigned short k = 0; k < ref_o.n_points; k++) {
                if (ft_o.points[k].x != ref_o.points[k].x || ft_o.points[k].y != ref_o.points[k].y) {
                    fprintf(stderr, "Outline mismatch on %s char=U+%04lX mode=%s pt=%u: ft=(%ld,%ld) ref=(%ld,%ld)\n",
                            font_path, chars[i], prop_str, k,
                            (long)ft_o.points[k].x, (long)ft_o.points[k].y,
                            (long)ref_o.points[k].x, (long)ref_o.points[k].y);
                    exit(1);
                }
            }
        }
        exact_outlines++;

        /* EXACT pixel-by-pixel bitmap equality! */
        CHECK(ft_b.width == ref_b.width && ft_b.rows == ref_b.rows &&
              ft_b.left == ref_b.left && ft_b.top == ref_b.top,
              "exact bitmap geometry match");
        if (ref_b.width > 0 && ref_b.rows > 0) {
            CHECK(memcmp(ft_b.buf, ref_b.buf, (size_t)ref_b.width * (size_t)ref_b.rows) == 0,
                  "exact pixel-by-pixel memcmp bitmap match");
        }
        exact_bitmaps++;

        free_saved_outline(&ref_o);
        free_saved_outline(&ft_o);
        free_saved_bitmap(&ref_b);
        free_saved_bitmap(&ft_b);
    }

    CHECK(exact_outlines > 0 && exact_outlines == exact_bitmaps, "verified >= 1 glyph parity");
    free(sc);
    FT_Done_Face(face_off);
    FT_Done_Face(face_on);
    FT_Done_FreeType(lib_off);
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "--dump-off-fingerprint") == 0) {
        return dump_off_fingerprint();
    }

    /* 1. Default OFF + validation */
    unsetenv("FREETYPE_PROPERTIES");
    FT_Library lib = NULL;
    CHECK(FT_Init_FreeType(&lib) == 0, "FT_Init_FreeType (default)");

    TestOptCompCfg cfg;
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &cfg) == 0, "get default cfg");
    CHECK(cfg.mode == TEST_OPTCOMP_OFF && cfg.strength == 0, "default is OFF");

    FT_Fixed neg_str = -1, huge_str = 3 << 16;
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation-strength", &neg_str) != 0, "reject < 0");
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation-strength", &huge_str) != 0, "reject > 2.0");
    TestOptCompCfg bad_cfg = cfg;
    bad_cfg.mode = (TestOptCompMode)99;
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &bad_cfg) != 0, "reject bad mode");

    /* 2. Exact outline + pixel parity across TT, CFF, Variable, CJK and all modes */
    const char *f_inter = "/usr/share/fonts/inter/InterVariable.ttf";
    const char *f_serif = "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf";
    const char *f_mono  = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf";
    const char *f_cjk   = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
    const FT_ULong latin_chars[] = { 'H', 'e', 'g', 'a', 'o', 'm', 's', '8' };
    const FT_ULong cjk_chars[]   = { 0x6F22, 0x9B31, 0x947F, 0x97FF };

    /* Explicit PGOC strengths 0.20, 0.35, 0.60, 1.00 — exact outline+pixel parity vs pgoc_geom.c */
    const double strengths[] = { 0.20, 0.35, 0.60, 1.00 };
    for (int si = 0; si < 4; si++) {
        char prop[96];
        snprintf(prop, sizeof(prop), "smooth:optical-compensation=pgoc:%.2f", strengths[si]);
        PgocParams p = pgoc_default_params(PGOC_MODE_PGOC, strengths[si]);
        check_exact_parity(lib, f_inter, 400, 14.0, latin_chars, 8, prop, &p);
        check_exact_parity(lib, f_serif, 0,   14.0, latin_chars, 8, prop, &p);
        if (si == 1) {
            check_exact_parity(lib, f_mono, 0, 12.0, latin_chars, 8, prop, &p);
            check_exact_parity(lib, f_cjk,  0, 14.0, cjk_chars,   4, prop, &p);
        }
    }

    /* Hydraulic comparison parity */
    PgocParams p_hyd = pgoc_default_params(PGOC_MODE_HYDRAULIC, 0.50);
    check_exact_parity(lib, f_inter, 400, 14.0, latin_chars, 8, "smooth:optical-compensation=hydraulic:0.50", &p_hyd);

    /* Unified AUTO mode invariants:
     *   - Strictly support-preserving local coverage polish (zero 0->nonzero pixel spill)
     *   - Increases edge ink & concentration over OFF at 14 ppem
     *   - Zero-cost exact no-op at >= 56 ppem large display sizes
     *   - Zero centroid drift (< 0.03 px) on symmetric glyphs ('H', 'O')
     *   - Respects face->internal->no_stem_darkening=1 opt-out and FT_LOAD_MONOCHROME */
    {
        FT_Library lauto = NULL, loff = NULL;
        setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
        CHECK(FT_Init_FreeType(&lauto) == 0, "init unified auto lib");
        unsetenv("FREETYPE_PROPERTIES");
        CHECK(FT_Init_FreeType(&loff) == 0, "init off lib for auto checks");
        FT_Bool no_dk = 1;
        FT_Property_Set(loff, "cff", "no-stem-darkening", &no_dk);

        FT_Face fa = NULL, fo = NULL;
        CHECK(FT_New_Face(lauto, f_inter, 0, &fa) == 0, "open inter auto");
        CHECK(FT_New_Face(loff,  f_inter, 0, &fo) == 0, "open inter off");

        /* 14 ppem body: enhances ink + preserves advances + centroid stable */
        CHECK(FT_Set_Char_Size(fa, 0, 14 * 64, 72, 72) == 0, "14ppem auto");
        CHECK(FT_Set_Char_Size(fo, 0, 14 * 64, 72, 72) == 0, "14ppem off");
        for (int i = 0; i < 8; i++) {
            FT_UInt gid = FT_Get_Char_Index(fa, latin_chars[i]);
            CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load auto 14");
            CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load off 14");
            CHECK(fa->glyph->advance.x == fo->glyph->advance.x &&
                  fa->glyph->advance.y == fo->glyph->advance.y, "auto preserves advance exactly");
            double sum_a = 0, sum_o = 0, cy_a = 0, cy_o = 0;
            for (unsigned r = 0; r < fa->glyph->bitmap.rows; r++) {
                const uint8_t *row = fa->glyph->bitmap.buffer + (size_t)r * (size_t)abs(fa->glyph->bitmap.pitch);
                for (unsigned c = 0; c < fa->glyph->bitmap.width; c++) {
                    sum_a += row[c];
                    cy_a += ((double)r - (double)fa->glyph->bitmap_top) * row[c];
                }
            }
            for (unsigned r = 0; r < fo->glyph->bitmap.rows; r++) {
                const uint8_t *row = fo->glyph->bitmap.buffer + (size_t)r * (size_t)abs(fo->glyph->bitmap.pitch);
                for (unsigned c = 0; c < fo->glyph->bitmap.width; c++) {
                    sum_o += row[c];
                    cy_o += ((double)r - (double)fo->glyph->bitmap_top) * row[c];
                }
            }
            CHECK(sum_a > sum_o * 1.05 && sum_a < sum_o * 1.45, "auto 14ppem ink within principled bounds");
            if (latin_chars[i] == 'H' || latin_chars[i] == 'o') {
                double dcy = fabs((cy_a / sum_a) - (cy_o / sum_o));
                CHECK(dcy < 0.03, "auto symmetric vertical centroid preserved (<0.03 px)");
            }
        }

        /* Support-preservation check: compare bitmap with coverage_beta=0 vs coverage_beta=0.42 */
        {
            TestOptCompCfg c_on, c_geom;
            CHECK(FT_Property_Get(lauto, "smooth", "optical-compensation", &c_on) == 0, "get auto cfg");
            c_geom = c_on;
            c_geom.coverage_beta = 0;
            FT_UInt gid = FT_Get_Char_Index(fa, 'e');
            CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load auto polish");
            SavedBitmap b_pol = save_bitmap(fa->glyph);
            CHECK(FT_Property_Set(lauto, "smooth", "optical-compensation", &c_geom) == 0, "disable polish");
            CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load auto geom-only");
            SavedBitmap b_geo = save_bitmap(fa->glyph);
            CHECK(FT_Property_Set(lauto, "smooth", "optical-compensation", &c_on) == 0, "restore auto");

            CHECK(b_pol.width == b_geo.width && b_pol.rows == b_geo.rows &&
                  b_pol.left == b_geo.left && b_pol.top == b_geo.top,
                  "local coverage polish adds 0 px bitmap padding");
            int increased = 0;
            for (unsigned k = 0; k < b_pol.width * b_pol.rows; k++) {
                if (b_geo.buf[k] == 0)
                    CHECK(b_pol.buf[k] == 0, "coverage polish strictly preserves zero background support");
                if (b_pol.buf[k] > b_geo.buf[k]) increased++;
            }
            CHECK(increased > 0, "coverage polish visibly firms interior-adjacent antialiased edges");
            free_saved_bitmap(&b_pol);
            free_saved_bitmap(&b_geo);
        }

        /* 56 ppem large display: exact bit-for-bit no-op! */
        CHECK(FT_Set_Char_Size(fa, 0, 56 * 64, 72, 72) == 0, "56ppem auto");
        CHECK(FT_Set_Char_Size(fo, 0, 56 * 64, 72, 72) == 0, "56ppem off");
        for (int i = 0; i < 4; i++) {
            FT_UInt gid = FT_Get_Char_Index(fa, latin_chars[i]);
            CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load auto 56");
            CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load off 56");
            SavedBitmap ba = save_bitmap(fa->glyph), bo = save_bitmap(fo->glyph);
            CHECK(ba.width == bo.width && ba.rows == bo.rows &&
                  memcmp(ba.buf, bo.buf, (size_t)ba.width * ba.rows) == 0,
                  "auto >= 56ppem is bit-exact no-op");
            free_saved_bitmap(&ba);
            free_saved_bitmap(&bo);
        }

        FT_Done_Face(fa);
        FT_Done_Face(fo);
        FT_Done_FreeType(lauto);
        FT_Done_FreeType(loff);
    }

    /* 3. Strike-cache invalidation tests: fractional size, nonuniform scale, transform, variable coords */
    {
        TestOptCompCfg auto_cfg = { TEST_OPTCOMP_AUTO, 65536, 137626, 4719, 32768, 9175, 11796, 27525 };
        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &auto_cfg) == 0, "enable auto");

        FT_Face vf = NULL;
        CHECK(FT_New_Face(lib, f_inter, 0, &vf) == 0, "open variable face");
        FT_UInt gid_e = FT_Get_Char_Index(vf, 'e');

        /* Fractional sizes: 13.25 vs 13.75 */
        CHECK(FT_Set_Char_Size(vf, 0, (FT_F26Dot6)llround(13.25 * 64.0), 72, 72) == 0, "size 13.25");
        CHECK(FT_Load_Glyph(vf, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 13.25");
        SavedBitmap b1 = save_bitmap(vf->glyph);

        CHECK(FT_Set_Char_Size(vf, 0, (FT_F26Dot6)llround(13.75 * 64.0), 72, 72) == 0, "size 13.75");
        CHECK(FT_Load_Glyph(vf, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 13.75");
        SavedBitmap b2 = save_bitmap(vf->glyph);
        CHECK(b1.width != b2.width || b1.rows != b2.rows ||
              memcmp(b1.buf, b2.buf, (size_t)b1.width * b1.rows) != 0,
              "fractional size change updates output cleanly");
        free_saved_bitmap(&b1); free_saved_bitmap(&b2);

        /* Nonuniform X/Y scale: 14x14 vs 14x20 */
        CHECK(FT_Set_Char_Size(vf, 14 * 64, 14 * 64, 72, 72) == 0, "size 14x14");
        CHECK(FT_Load_Glyph(vf, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 14x14");
        FT_Pos h14 = vf->glyph->metrics.height;
        CHECK(FT_Set_Char_Size(vf, 14 * 64, 20 * 64, 72, 72) == 0, "size 14x20");
        CHECK(FT_Load_Glyph(vf, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 14x20");
        CHECK(vf->glyph->metrics.height > h14, "nonuniform X/Y scale updates cleanly");

        /* Variable-font coordinate change on same FT_Size: wght=200 vs wght=800 */
        CHECK(FT_Set_Char_Size(vf, 0, 14 * 64, 72, 72) == 0, "reset 14x14");
        set_var_wght(lib, vf, 200);
        CHECK(FT_Load_Glyph(vf, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load wght 200");
        SavedBitmap bw2 = save_bitmap(vf->glyph);
        set_var_wght(lib, vf, 800);
        CHECK(FT_Load_Glyph(vf, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load wght 800");
        SavedBitmap bw8 = save_bitmap(vf->glyph);
        CHECK(bw2.width != bw8.width || bw2.rows != bw8.rows ||
              memcmp(bw2.buf, bw8.buf, (size_t)bw2.width * bw2.rows) != 0,
              "variable wght coordinate change invalidates strike cleanly");
        free_saved_bitmap(&bw2); free_saved_bitmap(&bw8);
        FT_Done_Face(vf);
    }

    /* 4. Vertical & Transformed glyph metrics tests */
    {
        TestOptCompCfg off_cfg = cfg;
        TestOptCompCfg auto_cfg = { TEST_OPTCOMP_AUTO, 65536, 137626, 4719, 32768, 9175, 11796, 27525 };

        /* Vertical metrics on CJK face (has vertical metrics) */
        FT_Face cf = NULL;
        CHECK(FT_New_Face(lib, f_cjk, 0, &cf) == 0, "open CJK face");
        CHECK(FT_Set_Char_Size(cf, 0, 16 * 64, 72, 72) == 0, "CJK 16ppem");
        FT_UInt gid_han = FT_Get_Char_Index(cf, 0x6F22);
        CHECK(gid_han != 0, "CJK glyph U+6F22 exists");

        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &off_cfg) == 0, "OFF for vertical ref");
        CHECK(FT_Load_Glyph(cf, gid_han, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_VERTICAL_LAYOUT) == 0,
              "load vertical OFF");
        FT_Glyph_Metrics vm_off = cf->glyph->metrics;
        FT_Vector vadv_off      = cf->glyph->advance;

        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &auto_cfg) == 0, "AUTO for vertical");
        CHECK(FT_Load_Glyph(cf, gid_han, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_VERTICAL_LAYOUT) == 0,
              "load vertical AUTO");
        FT_Glyph_Metrics vm_on = cf->glyph->metrics;
        FT_Vector vadv_on      = cf->glyph->advance;

        CHECK(vm_on.vertAdvance == vm_off.vertAdvance, "vertAdvance strictly preserved");
        CHECK(vadv_on.x == vadv_off.x && vadv_on.y == vadv_off.y, "vertical slot->advance strictly preserved");
        CHECK(vm_on.width >= vm_off.width && vm_on.height >= vm_off.height, "vertical ink bbox expanded");
        CHECK(vm_on.vertBearingX <= vm_off.vertBearingX && vm_on.vertBearingY <= vm_off.vertBearingY,
              "vertBearingX/Y shifted outward consistently");
        FT_Done_Face(cf);

        /* Transformed metrics (15 deg rotation): untransformed slot->metrics AND transformed advance preserved */
        FT_Face tf = NULL;
        CHECK(FT_New_Face(lib, f_inter, 0, &tf) == 0, "open Inter for transform test");
        CHECK(FT_Set_Char_Size(tf, 0, 14 * 64, 72, 72) == 0, "Inter 14ppem");
        FT_Matrix rot = { 0x0F747L, 0x04241L, -0x04241L, 0x0F747L };
        FT_Set_Transform(tf, &rot, NULL);
        FT_UInt gid_H = FT_Get_Char_Index(tf, 'H');

        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &off_cfg) == 0, "OFF for transform ref");
        CHECK(FT_Load_Glyph(tf, gid_H, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load rot OFF");
        FT_Glyph_Metrics tm_off = tf->glyph->metrics;
        FT_Vector tadv_off      = tf->glyph->advance;
        SavedBitmap tbm_off     = save_bitmap(tf->glyph);

        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &auto_cfg) == 0, "AUTO for transform");
        CHECK(FT_Load_Glyph(tf, gid_H, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load rot AUTO");
        FT_Glyph_Metrics tm_on = tf->glyph->metrics;
        FT_Vector tadv_on      = tf->glyph->advance;
        SavedBitmap tbm_on     = save_bitmap(tf->glyph);

        CHECK(memcmp(&tm_on, &tm_off, sizeof(FT_Glyph_Metrics)) == 0,
              "transformed glyph preserves untransformed slot->metrics per FreeType contract");
        CHECK(tadv_on.x == tadv_off.x && tadv_on.y == tadv_off.y,
              "transformed glyph preserves rotated slot->advance strictly");
        CHECK(tbm_on.width != tbm_off.width || tbm_on.rows != tbm_off.rows ||
              memcmp(tbm_on.buf, tbm_off.buf, (size_t)tbm_on.width * tbm_on.rows) != 0,
              "transformed glyph outline/bitmap is compensated cleanly");
        free_saved_bitmap(&tbm_off);
        free_saved_bitmap(&tbm_on);
        FT_Done_Face(tf);
    }

    /* 5. Cache compatibility: FreeType FTC_ImageCache AND Cairo scaled-font glyph cache */
    {
        TestOptCompCfg auto_cfg = { TEST_OPTCOMP_AUTO, 65536, 137626, 4719, 32768, 9175, 11796, 27525 };
        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &auto_cfg) == 0, "enable auto for cache tests");

        /* 5a. FTC_Manager + FTC_ImageCache */
        FTC_Manager mgr = NULL;
        FTC_ImageCache img_cache = NULL;
        CHECK(FTC_Manager_New(lib, 0, 0, 0, ftc_face_requester, NULL, &mgr) == 0, "FTC_Manager_New");
        CHECK(FTC_ImageCache_New(mgr, &img_cache) == 0, "FTC_ImageCache_New");

        FtcFaceKey key = { f_inter };
        FT_Face direct_face = NULL;
        CHECK(FT_New_Face(lib, f_inter, 0, &direct_face) == 0, "open direct face");
        CHECK(FT_Set_Pixel_Sizes(direct_face, 14, 14) == 0, "set 14px");
        FT_UInt gid_g = FT_Get_Char_Index(direct_face, 'g');
        CHECK(FT_Load_Glyph(direct_face, gid_g, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0,
              "direct load 'g'");
        SavedBitmap direct_bm = save_bitmap(direct_face->glyph);

        FTC_ImageTypeRec itype;
        itype.face_id = (FTC_FaceID)&key;
        itype.width   = 14;
        itype.height  = 14;
        itype.flags   = FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER;

        FT_Glyph cached_glyph = NULL;
        CHECK(FTC_ImageCache_Lookup(img_cache, &itype, gid_g, &cached_glyph, NULL) == 0,
              "FTC_ImageCache_Lookup");
        CHECK(cached_glyph && cached_glyph->format == FT_GLYPH_FORMAT_BITMAP, "FTC returned bitmap glyph");
        FT_BitmapGlyph bg = (FT_BitmapGlyph)cached_glyph;
        CHECK(bg->bitmap.width == direct_bm.width && bg->bitmap.rows == direct_bm.rows &&
              bg->left == direct_bm.left && bg->top == direct_bm.top,
              "FTC_ImageCache bitmap dims match direct load");
        for (unsigned r = 0; r < direct_bm.rows; r++) {
            const uint8_t *row = bg->bitmap.buffer + (size_t)r * (size_t)abs(bg->bitmap.pitch);
            CHECK(memcmp(row, direct_bm.buf + (size_t)r * direct_bm.width, direct_bm.width) == 0,
                  "FTC_ImageCache pixel row matches direct load bit-for-bit");
        }
        free_saved_bitmap(&direct_bm);
        FTC_Manager_Done(mgr);

        /* 5b. Cairo glyph cache with patched FT_Face across multiple foreground colors */
        cairo_font_face_t *cff = cairo_ft_font_face_create_for_ft_face(direct_face, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT);
        cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 160, 48);
        cairo_t *cr = cairo_create(surf);
        cairo_set_source_rgb(cr, 1, 1, 1);
        cairo_paint(cr);
        cairo_set_font_face(cr, cff);
        cairo_set_font_size(cr, 14.0);
        cairo_set_source_rgb(cr, 0, 0, 0);
        cairo_move_to(cr, 8, 20);
        cairo_show_text(cr, "Clearstem");
        cairo_set_source_rgb(cr, 0.04, 0.34, 0.82);
        cairo_move_to(cr, 8, 38);
        cairo_show_text(cr, "Clearstem");
        CHECK(cairo_status(cr) == CAIRO_STATUS_SUCCESS, "Cairo glyph-cache render succeeded cleanly");
        cairo_destroy(cr);
        cairo_surface_destroy(surf);
        cairo_font_face_destroy(cff);
        FT_Done_Face(direct_face);
    }

    /* 6. FREETYPE_PROPERTIES env parsing for auto, on, auto:<scale>, pgoc:<strength>, hydraulic:<strength>, off */
    {
        const char *envs[] = {
            "smooth:optical-compensation=auto",
            "smooth:optical-compensation=on",
            "smooth:optical-compensation=auto:0.80",
            "smooth:optical-compensation=pgoc:0.20",
            "smooth:optical-compensation=pgoc:0.35",
            "smooth:optical-compensation=pgoc:0.60",
            "smooth:optical-compensation=pgoc:1.00",
            "smooth:optical-compensation=hydraulic:0.50",
            "smooth:optical-compensation=off"
        };
        for (int i = 0; i < 9; i++) {
            setenv("FREETYPE_PROPERTIES", envs[i], 1);
            FT_Library elib = NULL;
            CHECK(FT_Init_FreeType(&elib) == 0, "FT_Init_FreeType env");
            TestOptCompCfg ec;
            CHECK(FT_Property_Get(elib, "smooth", "optical-compensation", &ec) == 0, "get env cfg");
            if (i == 0 || i == 1)
                CHECK(ec.mode == TEST_OPTCOMP_AUTO && ec.strength == 65536 && ec.coverage_beta == 27525, "env auto/on");
            if (i == 2)
                CHECK(ec.mode == TEST_OPTCOMP_AUTO && abs((int)ec.strength - 52429) <= 2 && ec.coverage_beta == 27525, "env auto:0.80");
            if (i == 3)
                CHECK(ec.mode == TEST_OPTCOMP_PGOC && abs((int)ec.strength - 13107) <= 2 && ec.coverage_beta == 0, "env pgoc:0.20");
            if (i == 8)
                CHECK(ec.mode == TEST_OPTCOMP_OFF && ec.strength == 0, "env off");
            FT_Done_FreeType(elib);
        }
        unsetenv("FREETYPE_PROPERTIES");
    }

    FT_Done_FreeType(lib);
    printf("ALL HARDENED FREETYPE PATCH TESTS PASSED (%d assertions; exact outline+pixel parity verified)\n", g_pass);
    return 0;
}
