/*
 * test_ft_patch.c — Live integration test against the locally built patched
 * FreeType 2.15.0 shared library (run with LD_LIBRARY_PATH=/tmp/ft-pgoc-build/build).
 */

#define _POSIX_C_SOURCE 200809L

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_OUTLINE_H
#include FT_DRIVER_H

#include "../src/pgoc_geom.h"

#include <math.h>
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
    TEST_OPTCOMP_OFF = 0,
    TEST_OPTCOMP_PGOC = 1,
    TEST_OPTCOMP_HYDRAULIC = 2
} TestOptCompMode;

typedef struct {
    TestOptCompMode mode;
    FT_Fixed strength;
    FT_Fixed w0_px;
    FT_Fixed delta_max_px;
    FT_Fixed w_min_px;
    FT_Fixed rho_thin;
    FT_Fixed beta_clear;
} TestOptCompCfg;

static const char *find_font(const char **candidates, int n) {
    for (int i = 0; i < n; i++) {
        FILE *f = fopen(candidates[i], "rb");
        if (f) {
            fclose(f);
            return candidates[i];
        }
    }
    return NULL;
}

static long bitmap_sum(const FT_Bitmap *bm) {
    long s = 0;
    for (unsigned r = 0; r < bm->rows; r++) {
        const unsigned char *row = bm->buffer + (size_t)r * (size_t)abs(bm->pitch);
        for (unsigned c = 0; c < bm->width; c++) s += row[c];
    }
    return s;
}

int main(void) {
    /* 1. Default OFF check (unset FREETYPE_PROPERTIES) */
    unsetenv("FREETYPE_PROPERTIES");
    FT_Library lib = NULL;
    CHECK(FT_Init_FreeType(&lib) == 0, "FT_Init_FreeType (default)");

    FT_Fixed str_get = -1;
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation-strength", &str_get) == 0,
          "FT_Property_Get strength works on patched libfreetype");
    CHECK(str_get == 0, "default strength is 0 (OFF)");

    TestOptCompCfg cfg;
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &cfg) == 0,
          "FT_Property_Get config works");
    CHECK(cfg.mode == TEST_OPTCOMP_OFF, "default mode is OFF");

    /* 2. Parameter validation via FT_Property_Set */
    FT_Fixed neg_str = -100;
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation-strength", &neg_str) != 0,
          "negative strength rejected");
    FT_Fixed huge_str = 3 << 16;
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation-strength", &huge_str) != 0,
          "strength > 2.0 rejected");

    TestOptCompCfg bad_cfg = cfg;
    bad_cfg.mode = (TestOptCompMode)42;
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &bad_cfg) != 0,
          "invalid mode rejected");

    /* Confirm failed sets did not mutate state */
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &cfg) == 0 &&
          cfg.mode == TEST_OPTCOMP_OFF && cfg.strength == 0,
          "failed sets leave config untouched");

    /* 3. Find a real system font and test stock vs PGOC vs Hydraulic + exact parity */
    const char *sans_cands[] = {
        "/usr/share/fonts/TTF/InterVariable.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf"
    };
    const char *font_path = find_font(sans_cands, 3);
    CHECK(font_path != NULL, "found system test font");

    FT_Face face = NULL;
    CHECK(FT_New_Face(lib, font_path, 0, &face) == 0, "load face");
    CHECK(FT_Set_Char_Size(face, 0, 14 * 64, 72, 72) == 0, "set 14ppem");
    FT_UInt gid_e = FT_Get_Char_Index(face, 'e');
    CHECK(gid_e != 0, "glyph 'e' exists");

    /* Stock OFF baseline */
    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0,
          "load stock 'e'");
    FT_Pos stock_adv   = face->glyph->advance.x;
    FT_Fixed stock_ladv = face->glyph->linearHoriAdvance;
    FT_Pos stock_w     = face->glyph->metrics.width;
    long stock_ink     = bitmap_sum(&face->glyph->bitmap);

    /* Standalone pgoc_geom reference at 0.35 on unmodified outline */
    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0,
          "load outline for standalone parity");
    PgocScratch *sc = calloc(1, sizeof(PgocScratch));
    PgocParams p_ref = pgoc_weak_srgb_candidate_params();
    PgocResult r_ref;
    CHECK(pgoc_compensate_outline(&face->glyph->outline, &p_ref, sc, &r_ref) == PGOC_OK,
          "standalone pgoc_geom OK");
    CHECK(FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) == 0, "render standalone ref");
    long ref_ink = bitmap_sum(&face->glyph->bitmap);
    free(sc);

    /* Enable PGOC 0.35 inside FreeType via FT_Property_Set */
    TestOptCompCfg pgoc_cfg = cfg;
    pgoc_cfg.mode = TEST_OPTCOMP_PGOC;
    pgoc_cfg.strength = 22938; /* 0.35 in 16.16 */
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &pgoc_cfg) == 0,
          "enable PGOC 0.35 via FT_Property_Set");

    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0,
          "load PGOC 'e'");
    CHECK(face->glyph->advance.x == stock_adv, "horiAdvance strictly preserved");
    CHECK(face->glyph->linearHoriAdvance == stock_ladv, "linearHoriAdvance strictly preserved");
    CHECK(face->glyph->metrics.width > stock_w, "metrics.width updated after compensation");
    long ft_pgoc_ink = bitmap_sum(&face->glyph->bitmap);
    CHECK(ft_pgoc_ink > stock_ink, "PGOC increases ink slightly over stock");
    CHECK(labs(ft_pgoc_ink - ref_ink) <= 2, "FreeType in-tree PGOC matches standalone pgoc_geom bit-closely");

    /* Hinting orthogonality (hintslight) */
    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_TARGET_LIGHT | FT_LOAD_RENDER) == 0,
          "PGOC works with hintslight");
    long ft_pgoc_light_ink = bitmap_sum(&face->glyph->bitmap);
    CHECK(ft_pgoc_light_ink > 0, "hintslight + PGOC renders valid bitmap");

    /* Monochrome & NO_SCALE guards */
    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_MONOCHROME | FT_LOAD_RENDER) == 0,
          "mono load succeeds");
    long mono_pgoc = bitmap_sum(&face->glyph->bitmap);
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &cfg) == 0, "disable back to OFF");
    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_MONOCHROME | FT_LOAD_RENDER) == 0,
          "mono load OFF succeeds");
    long mono_off = bitmap_sum(&face->glyph->bitmap);
    CHECK(mono_pgoc == mono_off, "monochrome mode cleanly bypassed (bit-exact identical)");

    /* Per-face opt-out via FT_PARAM_TAG_STEM_DARKENING = FALSE */
    CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &pgoc_cfg) == 0, "re-enable PGOC");
    FT_Bool darken_false = 0;
    FT_Parameter param = { FT_PARAM_TAG_STEM_DARKENING, &darken_false };
    CHECK(FT_Face_Properties(face, 1, &param) == 0, "set per-face opt-out");
    CHECK(FT_Load_Glyph(face, gid_e, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0,
          "load opted-out face");
    CHECK(bitmap_sum(&face->glyph->bitmap) == stock_ink,
          "per-face FT_PARAM_TAG_STEM_DARKENING=0 cleanly bypasses PGOC");

    FT_Done_Face(face);
    FT_Done_FreeType(lib);

    /* 4. FREETYPE_PROPERTIES env var parsing */
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=pgoc:0.35", 1);
    CHECK(FT_Init_FreeType(&lib) == 0, "FT_Init_FreeType with FREETYPE_PROPERTIES");
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &cfg) == 0, "read env config");
    CHECK(cfg.mode == TEST_OPTCOMP_PGOC && abs((int)cfg.strength - 22938) <= 2,
          "FREETYPE_PROPERTIES parsed pgoc:0.35");
    FT_Done_FreeType(lib);

    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=hydraulic:0.50", 1);
    CHECK(FT_Init_FreeType(&lib) == 0, "FT_Init_FreeType hydraulic");
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &cfg) == 0, "read hydraulic config");
    CHECK(cfg.mode == TEST_OPTCOMP_HYDRAULIC && abs((int)cfg.strength - 32768) <= 2,
          "FREETYPE_PROPERTIES parsed hydraulic:0.50");
    FT_Done_FreeType(lib);

    printf("ALL FREETYPE PATCH INTEGRATION TESTS PASSED (%d assertions; stock_ink=%ld, ref_ink=%ld, ft_pgoc_ink=%ld)\n",
           g_pass, stock_ink, ref_ink, ft_pgoc_ink);
    return 0;
}
