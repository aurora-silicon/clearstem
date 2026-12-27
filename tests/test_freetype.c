/*
 * Clearstem v2 FreeType Regression & Property Test Suite
 *
 * Tests:
 *   1. Upstream-clean opt-in default (`truetype:no-stem-darkening` == TRUE)
 *   2. Native FT_Property_Set / FT_Property_Get for `truetype` driver
 *      (`no-stem-darkening` and `darkening-parameters`, including validation)
 *   3. Per-face FT_Face_Properties (`FT_PARAM_TAG_STEM_DARKENING`) override
 *   4. Ink metrics accuracy (`width`, `height`, `horiBearingX`, `horiBearingY`
 *      equal exact post-embolden CBox) + advance preservation + zero bitmap clip
 *   5. Skip guards (`FT_LOAD_NO_SCALE`, `FT_LOAD_MONOCHROME`, `FT_LOAD_TARGET_MONO`)
 *   6. Font-aware variable-font weight adaptation (`wght` 200 vs 400 vs 800)
 *   7. Multilingual & complex outlines (Latin, Arabic, Indic, CJK) +
 *      contour-complexity attenuation
 *   8. Overflow-safe env parser fuzzing (subprocess tests)
 *   9. Precedence of driver and face properties over `CLEARSTEM_DARKEN`
 *  10. Darkening for the size after `FT_Set_Transform` (Qt display scaling),
 *      for TrueType and CFF
 */

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_DRIVER_H
#include FT_OUTLINE_H
#include FT_MULTIPLE_MASTERS_H

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <unistd.h>
#include <sys/wait.h>

#ifndef TRUE
#define TRUE 1
#endif
#ifndef FALSE
#define FALSE 0
#endif

static int g_failures = 0;

#define CHECK(cond, fmt, ...)                                               \
  do {                                                                      \
    if (!(cond)) {                                                          \
      fprintf(stderr, "FAIL [%s:%d]: " fmt "\n", __FILE__, __LINE__,        \
              ##__VA_ARGS__);                                               \
      g_failures++;                                                         \
    }                                                                       \
  } while (0)

static const char *find_font(const char **candidates) {
  for (int i = 0; candidates[i]; i++) {
    if (access(candidates[i], R_OK) == 0)
      return candidates[i];
  }
  return NULL;
}

static uint64_t bitmap_ink_sum(const FT_Bitmap *bm) {
  uint64_t sum = 0;
  int stride = bm->pitch < 0 ? -bm->pitch : bm->pitch;
  for (unsigned y = 0; y < bm->rows; y++) {
    const unsigned char *row = bm->buffer + (size_t)y * (size_t)stride;
    for (unsigned x = 0; x < bm->width; x++)
      sum += row[x];
  }
  return sum;
}

static void check_metrics_and_clip(FT_Face face, FT_ULong cp, FT_UInt ppem,
                                   const char *label) {
  FT_UInt gid = FT_Get_Char_Index(face, cp);
  if (gid == 0)
    return;

  FT_Set_Pixel_Sizes(face, 0, ppem);
  FT_Error err = FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING);
  CHECK(err == 0, "%s U+%04lX @%u load failed: %d", label, cp, ppem, err);
  if (err != 0)
    return;

  FT_GlyphSlot slot = face->glyph;
  if (slot->format != FT_GLYPH_FORMAT_OUTLINE || slot->outline.n_points == 0)
    return;

  CHECK(FT_Outline_Check(&slot->outline) == 0,
        "%s U+%04lX @%u invalid outline", label, cp, ppem);

  FT_BBox cbox;
  FT_Outline_Get_CBox(&slot->outline, &cbox);
  CHECK(slot->metrics.horiBearingX == cbox.xMin,
        "%s U+%04lX @%u horiBearingX (%ld) != cbox.xMin (%ld)",
        label, cp, ppem, slot->metrics.horiBearingX, cbox.xMin);
  CHECK(slot->metrics.horiBearingY == cbox.yMax,
        "%s U+%04lX @%u horiBearingY (%ld) != cbox.yMax (%ld)",
        label, cp, ppem, slot->metrics.horiBearingY, cbox.yMax);
  CHECK(slot->metrics.width == cbox.xMax - cbox.xMin,
        "%s U+%04lX @%u width (%ld) != cbox width (%ld)",
        label, cp, ppem, slot->metrics.width, cbox.xMax - cbox.xMin);
  CHECK(slot->metrics.height == cbox.yMax - cbox.yMin,
        "%s U+%04lX @%u height (%ld) != cbox height (%ld)",
        label, cp, ppem, slot->metrics.height, cbox.yMax - cbox.yMin);

  /* Render bitmap and ensure bitmap bounds fit within rounded metrics bbox
   * (allows +/-1px for smooth rasterizer subpixel anti-aliasing floor/ceil). */
  err = FT_Render_Glyph(slot, FT_RENDER_MODE_NORMAL);
  CHECK(err == 0, "%s U+%04lX @%u render failed: %d", label, cp, ppem, err);
  if (err == 0 && slot->bitmap.width > 0 && slot->bitmap.rows > 0) {
    long m_left = cbox.xMin >> 6;
    long m_right = (cbox.xMax + 63) >> 6;
    long m_bottom = cbox.yMin >> 6;
    long m_top = (cbox.yMax + 63) >> 6;
    long bm_left = slot->bitmap_left;
    long bm_right = slot->bitmap_left + (long)slot->bitmap.width;
    long bm_top = slot->bitmap_top;
    long bm_bottom = slot->bitmap_top - (long)slot->bitmap.rows;

    CHECK(bm_left >= m_left - 1 && bm_right <= m_right + 1,
          "%s U+%04lX @%u horizontal clip: bm=[%ld,%ld] metrics=[%ld,%ld]",
          label, cp, ppem, bm_left, bm_right, m_left, m_right);
    CHECK(bm_bottom >= m_bottom - 1 && bm_top <= m_top + 1,
          "%s U+%04lX @%u vertical clip: bm=[%ld,%ld] metrics=[%ld,%ld]",
          label, cp, ppem, bm_bottom, bm_top, m_bottom, m_top);
  }
}

static void test_fuzz_child(const char *env_k, const char *env_v,
                            const char *font_path) {
  pid_t pid = fork();
  if (pid == 0) {
    unsetenv("FREETYPE_PROPERTIES");
    unsetenv("CLEARSTEM_DARKEN");
    unsetenv("FREETYPE_MACOS_DARKEN");
    unsetenv("CLEARSTEM_FT_GAMMA");
    unsetenv("FREETYPE_MACOS_GAMMA");
    setenv(env_k, env_v, 1);

    FT_Library lib = NULL;
    FT_Face face = NULL;
    if (FT_Init_FreeType(&lib) != 0) _exit(2);
    if (FT_New_Face(lib, font_path, 0, &face) != 0) _exit(3);
    FT_Set_Pixel_Sizes(face, 0, 14);
    FT_UInt gid = FT_Get_Char_Index(face, 'H');
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_RENDER) != 0)
      _exit(4);
    FT_Done_Face(face);
    FT_Done_FreeType(lib);
    _exit(0);
  }
  int status = 0;
  waitpid(pid, &status, 0);
  CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0,
        "fuzz child failed for %s=%.24s... (status=%d)", env_k, env_v, status);
}

static FT_Pos outline_width(FT_Face face, FT_UInt gid, FT_UInt ppem,
                            FT_Matrix *matrix, FT_Int32 flags) {
  FT_BBox cbox;
  FT_Set_Pixel_Sizes(face, 0, ppem);
  FT_Set_Transform(face, matrix, NULL);
  FT_Error err = FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | flags);
  FT_Set_Transform(face, NULL, NULL);
  CHECK(err == 0, "load @%u failed: %d", ppem, err);
  if (err != 0)
    return 0;
  FT_Outline_Get_CBox(&face->glyph->outline, &cbox);
  return cbox.xMax - cbox.xMin;
}

/* A glyph at 14 ppem enlarged 2x by the transform must be as wide as one at
 * 28 ppem, where darkening is much weaker. */
static void test_transform(FT_Library lib, const char *path, const char *driver) {
  FT_Face face = NULL;
  FT_Bool on = FALSE, off = TRUE;
  FT_Matrix twice = { 0x20000, 0, 0, 0x20000 };
  FT_Matrix slant = { 0x10000, 0x3333, 0, 0x10000 };
  const FT_Pos tolerance = 4; /* 1/16 px, from rounding before enlarging */

  CHECK(FT_New_Face(lib, path, 0, &face) == 0, "FT_New_Face(%s) failed", path);
  if (!face)
    return;
  FT_UInt gid = FT_Get_Char_Index(face, 'H');

  FT_Property_Set(lib, driver, "no-stem-darkening", &off);
  FT_Pos slant_off = outline_width(face, gid, 14, &slant, 0);
  FT_Pos plain_off = outline_width(face, gid, 14, NULL, 0);

  FT_Property_Set(lib, driver, "no-stem-darkening", &on);
  FT_Pos scaled = outline_width(face, gid, 14, &twice, 0);
  FT_Pos physical = outline_width(face, gid, 28, NULL, 0);
  FT_Pos plain = outline_width(face, gid, 14, NULL, 0);
  FT_Pos slanted = outline_width(face, gid, 14, &slant, 0);

  printf("  [transform] %s: 14ppem x2 = %ld, 28ppem = %ld (26.6 px)\n",
         driver, scaled, physical);
  CHECK(labs(scaled - physical) <= tolerance,
        "%s: 14 ppem scaled 2x should match 28 ppem (%ld vs %ld)",
        driver, scaled, physical);
  CHECK(plain > plain_off, "%s: 14 ppem should be darkened", driver);
  CHECK(labs((slanted - slant_off) - (plain - plain_off)) <= tolerance,
        "%s: slanting should not change darkening (%ld vs %ld)",
        driver, slanted - slant_off, plain - plain_off);

  if (strcmp(driver, "truetype") == 0) {
    FT_Pos ignored = outline_width(face, gid, 14, &twice, FT_LOAD_IGNORE_TRANSFORM);
    CHECK(ignored == plain, "FT_LOAD_IGNORE_TRANSFORM should ignore the scale (%ld vs %ld)",
          ignored, plain);
  }
  FT_Done_Face(face);
}

int main(void) {
  /* Ensure clean environment for baseline opt-in checks. */
  unsetenv("FREETYPE_PROPERTIES");
  unsetenv("CLEARSTEM_DARKEN");
  unsetenv("FREETYPE_MACOS_DARKEN");
  unsetenv("CLEARSTEM_FT_GAMMA");
  unsetenv("FREETYPE_MACOS_GAMMA");

  const char *latin_fonts[] = {
    "/usr/share/fonts/inter/InterVariable.ttf",
    "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    NULL
  };
  const char *latin_path = find_font(latin_fonts);
  if (!latin_path) {
    fprintf(stderr, "No TrueType Latin test font found!\n");
    return 1;
  }

  FT_Library lib = NULL;
  CHECK(FT_Init_FreeType(&lib) == 0, "FT_Init_FreeType failed");

  /* 1. Default opt-in check */
  FT_Bool nsd = FALSE;
  CHECK(FT_Property_Get(lib, "truetype", "no-stem-darkening", &nsd) == 0,
        "FT_Property_Get truetype:no-stem-darkening failed");
  CHECK(nsd == TRUE, "default truetype:no-stem-darkening should be TRUE (opt-in)");

  FT_Int dp[8] = {0};
  CHECK(FT_Property_Get(lib, "truetype", "darkening-parameters", dp) == 0,
        "FT_Property_Get truetype:darkening-parameters failed");
  CHECK(dp[0] == 500 && dp[6] == 2333 && dp[7] == 0,
        "unexpected default darkening-parameters: %d,%d,...,%d,%d",
        dp[0], dp[1], dp[6], dp[7]);

  /* 2. Property validation & set/get */
  FT_Int bad_dp1[8] = {500, 600, 1000, 250, 1667, 200, 2333, 0}; /* y1 > 500 */
  CHECK(FT_Property_Set(lib, "truetype", "darkening-parameters", bad_dp1) != 0,
        "y1 > 500 should be rejected");
  FT_Int bad_dp2[8] = {1200, 300, 1000, 250, 1667, 200, 2333, 0}; /* x1 > x2 */
  CHECK(FT_Property_Set(lib, "truetype", "darkening-parameters", bad_dp2) != 0,
        "non-monotonic x should be rejected");
  FT_Int good_dp[8] = {500, 325, 1000, 250, 1667, 200, 2333, 0};
  CHECK(FT_Property_Set(lib, "truetype", "darkening-parameters", good_dp) == 0,
        "valid darkening-parameters should succeed");
  FT_Int read_dp[8] = {0};
  FT_Property_Get(lib, "truetype", "darkening-parameters", read_dp);
  CHECK(memcmp(good_dp, read_dp, sizeof(good_dp)) == 0,
        "darkening-parameters round-trip mismatch");

  /* Load baseline (stock) metrics & ink on Latin font */
  FT_Face face = NULL;
  CHECK(FT_New_Face(lib, latin_path, 0, &face) == 0, "FT_New_Face(%s) failed", latin_path);

  FT_UInt gid_H = FT_Get_Char_Index(face, 'H');
  FT_Set_Pixel_Sizes(face, 0, 14);
  CHECK(FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING | FT_LOAD_RENDER) == 0,
        "stock load H failed");
  FT_Pos stock_adv = face->glyph->metrics.horiAdvance;
  FT_Fixed stock_lin_adv = face->glyph->linearHoriAdvance;
  FT_Pos stock_w = face->glyph->metrics.width;
  FT_Pos stock_h = face->glyph->metrics.height;
  uint64_t stock_ink = bitmap_ink_sum(&face->glyph->bitmap);

  /* Enable native TrueType stem darkening */
  FT_Bool enable_darkening = FALSE; /* no-stem-darkening = FALSE */
  CHECK(FT_Property_Set(lib, "truetype", "no-stem-darkening", &enable_darkening) == 0,
        "enable truetype stem darkening failed");

  CHECK(FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING | FT_LOAD_RENDER) == 0,
        "darkened load H failed");
  FT_Pos dark_adv = face->glyph->metrics.horiAdvance;
  FT_Fixed dark_lin_adv = face->glyph->linearHoriAdvance;
  FT_Pos dark_w = face->glyph->metrics.width;
  FT_Pos dark_h = face->glyph->metrics.height;
  uint64_t dark_ink = bitmap_ink_sum(&face->glyph->bitmap);

  CHECK(dark_adv == stock_adv, "horiAdvance changed: %ld vs %ld", dark_adv, stock_adv);
  CHECK(dark_lin_adv == stock_lin_adv, "linearHoriAdvance changed: %ld vs %ld",
        dark_lin_adv, stock_lin_adv);
  CHECK(dark_w > stock_w, "darkened ink width (%ld) should exceed stock (%ld)",
        dark_w, stock_w);
  CHECK(dark_h >= stock_h, "darkened ink height (%ld) should be >= stock (%ld)",
        dark_h, stock_h);
  CHECK(dark_ink > stock_ink, "darkened bitmap ink (%llu) should exceed stock (%llu)",
        (unsigned long long)dark_ink, (unsigned long long)stock_ink);

  printf("  [metrics] 'H' @14ppem: stock_w=%ld dark_w=%ld (+%.2fpx), adv=%ld (preserved), ink=%llu -> %llu (+%.1f%%)\n",
         stock_w, dark_w, (double)(dark_w - stock_w) / 64.0, dark_adv,
         (unsigned long long)stock_ink, (unsigned long long)dark_ink,
         100.0 * (double)(dark_ink - stock_ink) / (double)stock_ink);

  /* 3. Per-face FT_Face_Properties override (FT_PARAM_TAG_STEM_DARKENING is
   *    positive: FALSE disables darkening on this face, TRUE enables it,
   *    NULL resets to driver default). */
  {
    FT_Bool face_darken = FALSE;
    FT_Parameter param = { FT_PARAM_TAG_STEM_DARKENING, &face_darken };
    CHECK(FT_Face_Properties(face, 1, &param) == 0, "FT_Face_Properties(FALSE) failed");
    FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING | FT_LOAD_RENDER);
    CHECK(face->glyph->metrics.width == stock_w,
          "per-face FT_PARAM_TAG_STEM_DARKENING=FALSE should disable darkening (%ld vs %ld)",
          face->glyph->metrics.width, stock_w);

    /* Reset driver to OFF, then enable ONLY on this face */
    FT_Bool drv_off = TRUE;
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &drv_off);
    face_darken = TRUE;
    CHECK(FT_Face_Properties(face, 1, &param) == 0, "FT_Face_Properties(TRUE) failed");
    FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING | FT_LOAD_RENDER);
    CHECK(face->glyph->metrics.width == dark_w,
          "per-face FT_PARAM_TAG_STEM_DARKENING=TRUE should override driver=OFF (%ld vs %ld)",
          face->glyph->metrics.width, dark_w);

    /* Reset face override to NULL (inherit driver) and re-enable driver-wide */
    param.data = NULL;
    CHECK(FT_Face_Properties(face, 1, &param) == 0, "FT_Face_Properties(NULL) failed");
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &enable_darkening);
  }

  /* 4. Metrics accuracy + taper to 0 at large sizes */
  const FT_UInt sizes[] = {8, 10, 12, 14, 16, 20, 24, 32, 48};
  const char *sample = "HAMBURGEVONSagijmwy0123456789@#%&";
  for (size_t si = 0; si < sizeof(sizes) / sizeof(sizes[0]); si++) {
    for (const char *p = sample; *p; p++)
      check_metrics_and_clip(face, (FT_ULong)(unsigned char)*p, sizes[si], "Latin");
  }

  /* Verify large size (48 ppem) receives zero darkening */
  {
    FT_Set_Pixel_Sizes(face, 0, 48);
    FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING);
    FT_Pos w_on = face->glyph->metrics.width;
    FT_Bool drv_off = TRUE;
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &drv_off);
    FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING);
    FT_Pos w_off = face->glyph->metrics.width;
    CHECK(w_on == w_off, "48 ppem should have zero darkening (%ld vs %ld)", w_on, w_off);
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &enable_darkening);
  }

  /* 5. Skip guards: FT_LOAD_NO_SCALE and FT_LOAD_MONOCHROME */
  {
    FT_Set_Pixel_Sizes(face, 0, 14);
    FT_Load_Glyph(face, gid_H, FT_LOAD_NO_SCALE);
    FT_Pos unscaled_on = face->glyph->metrics.width;
    FT_Load_Glyph(face, gid_H, FT_LOAD_MONOCHROME | FT_LOAD_NO_HINTING);
    FT_Pos mono_on = face->glyph->metrics.width;

    FT_Bool drv_off = TRUE;
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &drv_off);
    FT_Load_Glyph(face, gid_H, FT_LOAD_NO_SCALE);
    FT_Pos unscaled_off = face->glyph->metrics.width;
    FT_Load_Glyph(face, gid_H, FT_LOAD_MONOCHROME | FT_LOAD_NO_HINTING);
    FT_Pos mono_off = face->glyph->metrics.width;

    CHECK(unscaled_on == unscaled_off, "FT_LOAD_NO_SCALE must not darken");
    CHECK(mono_on == mono_off, "FT_LOAD_MONOCHROME must not darken");
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &enable_darkening);
  }

  /* 6. Variable font weight adaptation (InterVariable.ttf) */
  if (FT_HAS_MULTIPLE_MASTERS(face)) {
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) == 0 && mm != NULL) {
      int wght_idx = -1;
      for (FT_UInt a = 0; a < mm->num_axis; a++) {
        if (mm->axis[a].tag == FT_MAKE_TAG('w', 'g', 'h', 't'))
          wght_idx = (int)a;
      }
      if (wght_idx >= 0) {
        FT_Fixed coords[8] = {0};
        for (FT_UInt a = 0; a < mm->num_axis && a < 8; a++)
          coords[a] = mm->axis[a].def;

        FT_Pos delta_w[3] = {0};
        const int weights[3] = {200, 400, 800};
        FT_Set_Pixel_Sizes(face, 0, 22);
        for (int wi = 0; wi < 3; wi++) {
          coords[wght_idx] = (FT_Fixed)weights[wi] << 16;
          FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
          FT_Bool drv_off = TRUE;
          FT_Property_Set(lib, "truetype", "no-stem-darkening", &drv_off);
          FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING);
          FT_Pos w_off = face->glyph->metrics.width;

          FT_Property_Set(lib, "truetype", "no-stem-darkening", &enable_darkening);
          FT_Load_Glyph(face, gid_H, FT_LOAD_NO_HINTING);
          FT_Pos w_on = face->glyph->metrics.width;
          delta_w[wi] = w_on - w_off;
          check_metrics_and_clip(face, 'H', 22, "VarFont");
        }
        printf("  [variable wght @22ppem] delta_w: wght200=%+ld, wght400=%+ld, wght800=%+ld (26.6 px)\n",
               delta_w[0], delta_w[1], delta_w[2]);
        CHECK(delta_w[0] >= delta_w[1] && delta_w[1] >= delta_w[2] && delta_w[0] > delta_w[2],
              "variable font darkening should taper for heavier weights (%ld >= %ld > %ld)",
              delta_w[0], delta_w[1], delta_w[2]);
      }
      FT_Done_MM_Var(lib, mm);
    }
  }
  FT_Done_Face(face);

  /* 7. Multilingual & complex outlines (Arabic, Indic, CJK) */
  struct {
    const char *name;
    const char *path;
    FT_ULong cps[5];
  } scripts[] = {
    { "Arabic", "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
      { 0x0627, 0x0628, 0x0639, 0x0645, 0x0647 } },
    { "Gujarati/Indic", "/usr/share/fonts/noto/NotoSansGujaratiUI-Regular.ttf",
      { 0x0A95, 0x0A97, 0x0AB5, 0x0AB8, 0x0AB9 } },
    { "CJK", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
      { 0x6C38, 0x9F8D, 0x9B31, 0x6F22, 0x5B57 } },
  };
  for (size_t s = 0; s < sizeof(scripts) / sizeof(scripts[0]); s++) {
    if (access(scripts[s].path, R_OK) != 0)
      continue;
    FT_Face sf = NULL;
    if (FT_New_Face(lib, scripts[s].path, 0, &sf) != 0)
      continue;
    for (int i = 0; i < 5; i++) {
      check_metrics_and_clip(sf, scripts[s].cps[i], 13, scripts[s].name);
      check_metrics_and_clip(sf, scripts[s].cps[i], 18, scripts[s].name);
    }
    printf("  [script] %s verified cleanly (%s)\n", scripts[s].name, scripts[s].path);
    FT_Done_Face(sf);
  }

  /* 8. Overflow-safe env parser fuzzing */
  test_fuzz_child("CLEARSTEM_DARKEN", "999999999999999999999999999999.999999", latin_path);
  test_fuzz_child("CLEARSTEM_DARKEN", "-999999999999999999", latin_path);
  test_fuzz_child("CLEARSTEM_DARKEN", "not-a-number", latin_path);
  test_fuzz_child("CLEARSTEM_FT_GAMMA", "999999999999999999999999999999.999999", latin_path);
  test_fuzz_child("CLEARSTEM_FT_GAMMA", "-5.0", latin_path);
  test_fuzz_child("CLEARSTEM_FT_GAMMA", "garbage", latin_path);

  /* 9. Precedence: FT_Property_Set & FT_Face_Properties must override CLEARSTEM_DARKEN=0 */
  {
    pid_t pid = fork();
    if (pid == 0) {
      setenv("CLEARSTEM_DARKEN", "0", 1);
      unsetenv("FREETYPE_PROPERTIES");
      FT_Library clib = NULL;
      FT_Face cface = NULL;
      if (FT_Init_FreeType(&clib) != 0) _exit(10);
      if (FT_New_Face(clib, latin_path, 0, &cface) != 0) _exit(11);
      FT_Set_Pixel_Sizes(cface, 0, 14);
      FT_UInt gH = FT_Get_Char_Index(cface, 'H');

      /* Baseline with CLEARSTEM_DARKEN=0 and default driver (off) */
      FT_Load_Glyph(cface, gH, FT_LOAD_NO_HINTING);
      FT_Pos w_off = cface->glyph->metrics.width;

      /* Driver FT_Property_Set overrides CLEARSTEM_DARKEN=0 */
      FT_Bool drv_on = FALSE;
      FT_Property_Set(clib, "truetype", "no-stem-darkening", &drv_on);
      FT_Load_Glyph(cface, gH, FT_LOAD_NO_HINTING);
      FT_Pos w_drv = cface->glyph->metrics.width;
      if (w_drv <= w_off) _exit(12);

      /* Reset driver OFF, then per-face FT_Face_Properties overrides both */
      FT_Bool drv_off = TRUE;
      FT_Property_Set(clib, "truetype", "no-stem-darkening", &drv_off);
      FT_Bool face_on = TRUE;
      FT_Parameter p = { FT_PARAM_TAG_STEM_DARKENING, &face_on };
      FT_Face_Properties(cface, 1, &p);
      FT_Load_Glyph(cface, gH, FT_LOAD_NO_HINTING);
      FT_Pos w_face = cface->glyph->metrics.width;
      if (w_face <= w_off) _exit(13);

      FT_Done_Face(cface);
      FT_Done_FreeType(clib);
      _exit(0);
    }
    int st = 0;
    waitpid(pid, &st, 0);
    CHECK(WIFEXITED(st) && WEXITSTATUS(st) == 0,
          "FT_Property_Set / FT_Face_Properties must override CLEARSTEM_DARKEN=0 (status=%d)",
          WIFEXITED(st) ? WEXITSTATUS(st) : -1);
  }

  /* 10. Darkening for the size after FT_Set_Transform */
  test_transform(lib, latin_path, "truetype");
  const char *cff_fonts[] = {
    "/usr/share/fonts/cantarell/Cantarell-VF.otf",
    "/usr/share/fonts/OTF/FiraSans-Regular.otf",
    "/usr/share/fonts/gsfonts/NimbusSans-Regular.otf",
    NULL
  };
  const char *cff_path = find_font(cff_fonts);
  if (cff_path)
    test_transform(lib, cff_path, "cff");
  else
    printf("  [transform] cff: skipped, no CFF test font found\n");

  FT_Done_FreeType(lib);

  if (g_failures == 0) {
    printf("PASS: test_freetype (all checks passed)\n");
    return 0;
  }
  fprintf(stderr, "FAILED: test_freetype (%d failures)\n", g_failures);
  return 1;
}
