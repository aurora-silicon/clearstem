/*
 * test_pgoc_hardening.c — Edge-case, overflow, validation, and invariance tests
 * for standalone pgoc_geom.{h,c}.
 */

#include "../src/pgoc_geom.h"

#include <assert.h>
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

static void make_rect(FT_Vector *pts, unsigned char *tags, unsigned short *contours,
                      int idx_pt, int idx_c, double x0, double y0, double x1, double y1, int cw) {
    if (cw) {
        pts[idx_pt + 0] = (FT_Vector){ (FT_Pos)llround(x0 * 64.0), (FT_Pos)llround(y0 * 64.0) };
        pts[idx_pt + 1] = (FT_Vector){ (FT_Pos)llround(x0 * 64.0), (FT_Pos)llround(y1 * 64.0) };
        pts[idx_pt + 2] = (FT_Vector){ (FT_Pos)llround(x1 * 64.0), (FT_Pos)llround(y1 * 64.0) };
        pts[idx_pt + 3] = (FT_Vector){ (FT_Pos)llround(x1 * 64.0), (FT_Pos)llround(y0 * 64.0) };
    } else {
        pts[idx_pt + 0] = (FT_Vector){ (FT_Pos)llround(x0 * 64.0), (FT_Pos)llround(y0 * 64.0) };
        pts[idx_pt + 1] = (FT_Vector){ (FT_Pos)llround(x1 * 64.0), (FT_Pos)llround(y0 * 64.0) };
        pts[idx_pt + 2] = (FT_Vector){ (FT_Pos)llround(x1 * 64.0), (FT_Pos)llround(y1 * 64.0) };
        pts[idx_pt + 3] = (FT_Vector){ (FT_Pos)llround(x0 * 64.0), (FT_Pos)llround(y1 * 64.0) };
    }
    for (int i = 0; i < 4; i++) tags[idx_pt + i] = FT_CURVE_TAG_ON;
    contours[idx_c] = (unsigned short)(idx_pt + 3);
}

static void test_parameter_validation(void) {
    PgocParams p = pgoc_weak_srgb_candidate_params();
    CHECK(pgoc_validate_params(&p) == PGOC_OK, "weak_srgb_candidate params valid");
    CHECK(fabs(p.strength - 0.35) < 1e-9, "weak_srgb_candidate strength == 0.35");
    CHECK(pgoc_validate_params(NULL) == PGOC_ERR_NULL, "NULL params rejected");

    PgocParams bad = p;
    bad.mode = (PgocMode)99;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "invalid mode rejected");

    bad = p; bad.strength = -0.1;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "negative strength rejected");
    bad = p; bad.strength = 2.5;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "excessive strength rejected");
    bad = p; bad.strength = NAN;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "NaN strength rejected");
    bad = p; bad.strength = INFINITY;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "Inf strength rejected");

    bad = p; bad.w0_px = 0.0;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "zero w0_px rejected");
    bad = p; bad.delta_max_px = -0.01;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "negative delta_max rejected");
    bad = p; bad.w_min_px = 0.0;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "zero w_min rejected");
    bad = p; bad.rho_thin = 0.9;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "rho_thin > 0.5 rejected");
    bad = p; bad.beta_clear = NAN;
    CHECK(pgoc_validate_params(&bad) == PGOC_ERR_INVALID_PARAM, "NaN beta_clear rejected");

    PgocParams clamped = pgoc_default_params(PGOC_MODE_PGOC, NAN);
    CHECK(clamped.strength == 0.0 && pgoc_validate_params(&clamped) == PGOC_OK,
          "default_params clamps NaN strength to 0");
}

static void test_degenerate_and_invalid_outlines(PgocScratch *sc) {
    PgocParams p = pgoc_weak_srgb_candidate_params();
    PgocResult res;

    /* Empty outline */
    FT_Outline empty = { 0 };
    CHECK(pgoc_compensate_outline(&empty, &p, sc, &res) == PGOC_OK && res.bypassed == 1,
          "empty outline safe no-op");

    /* Collinear / zero-area outline */
    FT_Vector col_pts[3] = { {0, 0}, {640, 0}, {1280, 0} };
    FT_Vector col_orig[3];
    memcpy(col_orig, col_pts, sizeof(col_pts));
    unsigned char col_tags[3] = { FT_CURVE_TAG_ON, FT_CURVE_TAG_ON, FT_CURVE_TAG_ON };
    unsigned short col_cont[1] = { 2 };
    FT_Outline col = { 1, 3, col_pts, col_tags, col_cont, 0 };
    CHECK(pgoc_compensate_outline(&col, &p, sc, &res) == PGOC_OK, "collinear returns OK");
    CHECK(res.bypassed == 1 && res.dx_px == 0.0 && res.dy_px == 0.0, "collinear bypassed");
    CHECK(memcmp(col_pts, col_orig, sizeof(col_pts)) == 0, "collinear outline untouched");

    /* Extreme overflow coordinates */
    FT_Vector big_pts[4] = {
        {0, 0}, {0, PGOC_MAX_COORD_26_6 + 100},
        {640, PGOC_MAX_COORD_26_6 + 100}, {640, 0}
    };
    FT_Vector big_orig[4];
    memcpy(big_orig, big_pts, sizeof(big_pts));
    unsigned char big_tags[4] = { FT_CURVE_TAG_ON, FT_CURVE_TAG_ON, FT_CURVE_TAG_ON, FT_CURVE_TAG_ON };
    unsigned short big_cont[1] = { 3 };
    FT_Outline big = { 1, 4, big_pts, big_tags, big_cont, 0 };
    CHECK(pgoc_compensate_outline(&big, &p, sc, &res) == PGOC_ERR_INVALID_OUTLINE,
          "extreme coordinate outline rejected");
    CHECK(memcmp(big_pts, big_orig, sizeof(big_pts)) == 0, "extreme outline untouched");

    /* Corrupted contour array (non-monotonic) */
    FT_Vector bad_pts[8] = { {0,0},{0,64},{64,64},{64,0},{128,0},{128,64},{192,64},{192,0} };
    unsigned char bad_tags[8];
    memset(bad_tags, FT_CURVE_TAG_ON, sizeof(bad_tags));
    unsigned short bad_cont[2] = { 5, 3 };
    FT_Outline bad_o = { 2, 8, bad_pts, bad_tags, bad_cont, 0 };
    CHECK(pgoc_compensate_outline(&bad_o, &p, sc, &res) == PGOC_ERR_INVALID_OUTLINE,
          "non-monotonic contours rejected");
}

static void test_scratch_overflows(PgocScratch *sc) {
    PgocParams p = pgoc_weak_srgb_candidate_params();
    PgocResult res;

    /* 1. Contour overflow: 270 rectangles (> PGOC_MAX_CONTOURS = 256) */
    const int nc = 270;
    FT_Vector *pts = calloc((size_t)(nc * 4), sizeof(FT_Vector));
    FT_Vector *orig = calloc((size_t)(nc * 4), sizeof(FT_Vector));
    unsigned char *tags = calloc((size_t)(nc * 4), sizeof(unsigned char));
    unsigned short *cont = calloc((size_t)nc, sizeof(unsigned short));
    for (int i = 0; i < nc; i++) {
        double x = (i % 20) * 3.0;
        double y = (i / 20) * 3.0;
        make_rect(pts, tags, cont, i * 4, i, x, y, x + 1.2, y + 1.2, 1);
    }
    memcpy(orig, pts, (size_t)(nc * 4) * sizeof(FT_Vector));
    FT_Outline many_c = { (short)nc, (short)(nc * 4), pts, tags, cont, 0 };
    CHECK(pgoc_compensate_outline(&many_c, &p, sc, &res) == PGOC_OK, "contour overflow returns OK");
    CHECK(res.scratch_overflow == 1 && res.bypassed == 1 && res.dx_px == 0.0,
          "contour overflow triggers safe no-op");
    CHECK(memcmp(pts, orig, (size_t)(nc * 4) * sizeof(FT_Vector)) == 0,
          "contour overflow leaves outline bit-exact untouched");
    free(pts); free(orig); free(tags); free(cont);

    /* 2. Point overflow: single polygon with 5000 vertices (> PGOC_MAX_FLAT_PTS = 4096) */
    const int np = 5000;
    pts  = calloc((size_t)np, sizeof(FT_Vector));
    orig = calloc((size_t)np, sizeof(FT_Vector));
    tags = calloc((size_t)np, sizeof(unsigned char));
    cont = calloc(1, sizeof(unsigned short));
    for (int i = 0; i < np; i++) {
        double a = 2.0 * 3.14159265358979323846 * (double)i / (double)np;
        pts[i].x = (FT_Pos)llround(20.0 * cos(a) * 64.0);
        pts[i].y = (FT_Pos)llround(20.0 * sin(a) * 64.0);
        tags[i]  = FT_CURVE_TAG_ON;
    }
    cont[0] = (unsigned short)(np - 1);
    memcpy(orig, pts, (size_t)np * sizeof(FT_Vector));
    FT_Outline many_p = { 1, (short)np, pts, tags, cont, 0 };
    CHECK(pgoc_compensate_outline(&many_p, &p, sc, &res) == PGOC_OK, "point overflow returns OK");
    CHECK(res.scratch_overflow == 1 && res.bypassed == 1 && res.dx_px == 0.0,
          "point overflow triggers safe no-op");
    CHECK(memcmp(pts, orig, (size_t)np * sizeof(FT_Vector)) == 0,
          "point overflow leaves outline bit-exact untouched");
    free(pts); free(orig); free(tags); free(cont);

    /* 3. Segment-table overflow ONLY (80 rects = 160 vertical + 160 horizontal segs > 128,
     *    while 320 pts << 4096 and 80 contours << 256) -> clean hydraulic fallback! */
    const int ns = 80;
    pts  = calloc((size_t)(ns * 4), sizeof(FT_Vector));
    tags = calloc((size_t)(ns * 4), sizeof(unsigned char));
    cont = calloc((size_t)ns, sizeof(unsigned short));
    for (int i = 0; i < ns; i++) {
        double x = (i % 10) * 3.0;
        double y = (i / 10) * 3.0;
        make_rect(pts, tags, cont, i * 4, i, x, y, x + 1.2, y + 1.2, 1);
    }
    FT_Outline seg_o = { (short)ns, (short)(ns * 4), pts, tags, cont, 0 };
    CHECK(pgoc_compensate_outline(&seg_o, &p, sc, &res) == PGOC_OK, "seg overflow returns OK");
    CHECK(res.scratch_overflow == 0 && res.fallback_hydraulic == 1,
          "seg overflow triggers hydraulic fallback without aborting");
    CHECK(res.dx_px > 0.0 && fabs(res.dx_px - res.dy_px) < 1e-6,
          "hydraulic fallback applies isotropic bounded compensation");
    free(pts); free(tags); free(cont);
}

static void test_hairline_protection_and_hinting_orthogonality(PgocScratch *sc) {
    /* High-contrast synthetic 'H' with thick vertical stems (1.4 px) and thin crossbar (0.45 px) */
    FT_Vector pts[8];
    unsigned char tags[8];
    unsigned short cont[2];
    /* Two rectangles: vertical stem 1.4x10 + horizontal hairline 6x0.45 */
    make_rect(pts, tags, cont, 0, 0, 0.0, 0.0, 1.4, 10.0, 1);
    make_rect(pts, tags, cont, 4, 1, 2.0, 4.8, 8.0, 5.25, 1);
    FT_Outline o = { 2, 8, pts, tags, cont, 0 };

    PgocParams p_pgoc = pgoc_weak_srgb_candidate_params();
    PgocResult r_pgoc;
    CHECK(pgoc_compensate_outline(&o, &p_pgoc, sc, &r_pgoc) == PGOC_OK, "high-contrast PGOC OK");
    CHECK(r_pgoc.w_x > 1.2 && r_pgoc.w_y < 0.6, "PGOC separates vertical stem from thin hairline");
    CHECK(r_pgoc.dy_px <= r_pgoc.dx_px + 1e-6, "hairline protection caps vertical expansion <= horizontal");

    /* Real font checks (hintnone vs hintslight orthogonality + 1x cache foreground invariance) */
    FT_Library lib = NULL;
    CHECK(FT_Init_FreeType(&lib) == 0, "FT_Init_FreeType");
    const char *font_candidates[] = {
        "/usr/share/fonts/TTF/InterVariable.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf"
    };
    FT_Face face = NULL;
    for (int i = 0; i < 3; i++) {
        if (FT_New_Face(lib, font_candidates[i], 0, &face) == 0) break;
    }
    if (face) {
        FT_Set_Char_Size(face, 0, 14 * 64, 72, 72);
        double fg_mean = 0.0;
        int is_pix = pgoc_detect_face_pixel_grid(face, 14.0, sc, &fg_mean);
        CHECK(is_pix == 0, "ordinary sans font is NOT flagged as pixel grid");

        FT_UInt gid = FT_Get_Char_Index(face, 'e');
        CHECK(gid != 0, "glyph 'e' found");

        /* Unhinted */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load unhinted");
        FT_Pos adv_before = face->glyph->advance.x;
        PgocResult r_unh;
        CHECK(pgoc_compensate_outline(&face->glyph->outline, &p_pgoc, sc, &r_unh) == PGOC_OK,
              "PGOC on unhinted 'e'");
        CHECK(face->glyph->advance.x == adv_before, "advance strictly preserved (unhinted)");
        CHECK(r_unh.dx_px > 0.0 && r_unh.dx_px < 0.25, "weak PGOC expansion bounded");

        /* Slight hinted (orthogonality) */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_TARGET_LIGHT) == 0, "load hintslight");
        FT_Pos adv_hint = face->glyph->advance.x;
        PgocResult r_hint;
        CHECK(pgoc_compensate_outline(&face->glyph->outline, &p_pgoc, sc, &r_hint) == PGOC_OK,
              "PGOC on hintslight 'e'");
        CHECK(face->glyph->advance.x == adv_hint, "advance strictly preserved (hintslight)");
        CHECK(r_hint.dx_px > 0.0 && r_hint.dx_px < 0.25, "PGOC operates cleanly on hinted outlines");

        /* Rotated 30 deg transform */
        FT_Matrix rot = {
            (FT_Fixed)(0.8660254 * 65536.0), (FT_Fixed)(-0.5 * 65536.0),
            (FT_Fixed)(0.5 * 65536.0),       (FT_Fixed)(0.8660254 * 65536.0)
        };
        FT_Set_Transform(face, &rot, NULL);
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load rotated");
        PgocResult r_rot;
        CHECK(pgoc_compensate_outline(&face->glyph->outline, &p_pgoc, sc, &r_rot) == PGOC_OK,
              "PGOC on rotated outline");
        CHECK(r_rot.dx_px > 0.0 && r_rot.dy_px > 0.0, "rotated outline gets hydraulic fallback compensation");
        FT_Set_Transform(face, NULL, NULL);

        FT_Done_Face(face);
    }
    FT_Done_FreeType(lib);
}

int main(void) {
    PgocScratch *sc = calloc(1, sizeof(PgocScratch));
    CHECK(sc != NULL, "alloc scratch");

    test_parameter_validation();
    test_degenerate_and_invalid_outlines(sc);
    test_scratch_overflows(sc);
    test_hairline_protection_and_hinting_orthogonality(sc);

    free(sc);
    printf("ALL PGOC HARDENING TESTS PASSED (%d assertions)\n", g_pass);
    return 0;
}
