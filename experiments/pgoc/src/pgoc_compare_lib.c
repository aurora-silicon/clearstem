/*
 * pgoc_compare_cli.c — Shared-library / CLI backend for interactive same-font
 * comparison of:
 *   1. stock           (Unhinted + sRGB)
 *   2. coretext        (Exact main parity: TT tt_compute_darkening_26_6 + native FT CFF + SkMaskGamma 1.8/0.25)
 *   3. macos           (Exact PR #13: 5 linear-luma buckets + encoded sRGB)
 *   4. pgoc-srgb       (PGOC geometry + sRGB)
 *   5. pgoc-c2-lut     (PGOC geometry + cacheable 1D C2_LUT)
 *   6. pgoc-c2         (PGOC geometry + actual-background C2_TRUE)
 *   7. pgoc-linear     (PGOC geometry + exact IEC 61966-2-1 linear light)
 *   8. hydraulic-srgb  (Simpler Hydraulic geometry + sRGB)
 *   9. hydraulic-c2    (Simpler Hydraulic geometry + cacheable 1D C2_LUT)
 *
 * Exposes a clean C ABI (`libpgoc_compare.so`) consumed by the interactive
 * web/local viewer (`viewer.py`) so every slider change re-renders pixel-exact
 * FreeType + HarfBuzz canvases in <15ms with zero browser font-engine interference!
 */

#include "clearstem_baselines.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static CsContext g_ctx;
static int g_inited = 0;

static int ensure_init(void) {
    if (!g_inited) {
        if (cs_context_init(&g_ctx) != 0) return -1;
        g_inited = 1;
    }
    return 0;
}

/* C ABI called from Python ctypes in viewer.py */
int pgoc_render_panel(const char *font_path, int face_index, int wght_override,
                      double ppem, const char *utf8_text,
                      int hint_mode, int geom_mode, int comp_mode,
                      double strength, int force_bypass,
                      double fg_r, double fg_g, double fg_b, double fg_a,
                      double bg_r, double bg_g, double bg_b, int bg_checker,
                      uint8_t *out_rgba, int width, int height,
                      double *out_mean_dx, double *out_mean_dy,
                      double *out_mean_fgrid, int *out_pixel_bypass, int *out_is_cff) {
    if (ensure_init() != 0) return -1;
    CsPipeline pipe;
    pipe.hint         = (CsHintMode)hint_mode;
    pipe.geom         = (CsGeomMode)geom_mode;
    pipe.comp         = (CsCompMode)comp_mode;
    pipe.strength     = strength;
    pipe.w0_px        = 1.80;
    pipe.delta_max_px = 0.16;
    pipe.force_bypass = force_bypass;

    CsTextRenderStats st = {0};
    int rc = cs_render_text_rgba(&g_ctx, font_path, face_index, wght_override,
                                 ppem, utf8_text, &pipe,
                                 (CsRGB){fg_r, fg_g, fg_b}, fg_a,
                                 (CsRGB){bg_r, bg_g, bg_b}, bg_checker,
                                 out_rgba, width, height, &st);
    if (rc != 0) return rc;
    if (out_mean_dx)      *out_mean_dx      = st.mean_dx_px;
    if (out_mean_dy)      *out_mean_dy      = st.mean_dy_px;
    if (out_mean_fgrid)   *out_mean_fgrid   = st.mean_fgrid;
    if (out_pixel_bypass) *out_pixel_bypass = st.pixel_bypass;
    if (out_is_cff)       *out_is_cff       = st.is_cff;
    return 0;
}
