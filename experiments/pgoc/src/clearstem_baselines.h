/*
 * clearstem_baselines.h — Unified rendering & compositing pipelines for
 * isolated same-font comparison and compositor/geometry investigations.
 *
 * Keeps hinting strictly orthogonal (HINT_NONE default, HINT_SLIGHT optional).
 * Uses two isolated FT_Library contexts so native FreeType CFF stem darkening
 * for `coretext` never contaminates clean unhinted/PGOC/Hydraulic rendering.
 */

#ifndef CLEARSTEM_BASELINES_H
#define CLEARSTEM_BASELINES_H

#include <stdint.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include "pgoc_geom.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    CS_HINT_NONE   = 0, /* Unhinted design outlines (default) */
    CS_HINT_SLIGHT = 1  /* FreeType FT_LOAD_TARGET_LIGHT (strictly orthogonal option) */
} CsHintMode;

typedef enum {
    CS_GEOM_STOCK     = 0, /* No geometry modification */
    CS_GEOM_CORETEXT  = 1, /* Production parity: TT tt_compute_darkening_26_6 + native FT CFF darkener */
    CS_GEOM_MACOS13   = 2, /* Exact PR #13: 5 linear-luma buckets + span/160 guard */
    CS_GEOM_PGOC      = 3, /* Full PGOC geometry (H/V pairing + hydraulic + clearance) */
    CS_GEOM_HYDRAULIC = 4  /* Simpler hydraulic-only geometry (2|A|/P + clearance) */
} CsGeomMode;

typedef enum {
    CS_COMP_SRGB        = 0, /* Encoded sRGB Porter-Duff over (fixed-function GPU / Cairo) */
    CS_COMP_SKMASKGAMMA = 1, /* Exact main 16-bucket SkMaskGamma(1.8, 0.25) LUT + sRGB over */
    CS_COMP_C2_TRUE     = 2, /* Actual-background-dependent C2 (requires destination readback) */
    CS_COMP_C2_LUT      = 3, /* Cacheable 1D pre-blend LUT approximating C2 (dst=1-src) + sRGB over */
    CS_COMP_LINEAR      = 4  /* Exact IEC 61966-2-1 linear-light blending (GL_FRAMEBUFFER_SRGB) */
} CsCompMode;

typedef struct {
    double r, g, b;
} CsRGB;

typedef struct {
    CsHintMode hint;
    CsGeomMode geom;
    CsCompMode comp;
    double     strength;       /* Compensation strength (default 1.0; applies to PGOC/Hydraulic/PR13) */
    double     w0_px;          /* PGOC/Hydraulic decay width (default 1.80) */
    double     delta_max_px;   /* PGOC/Hydraulic max per-edge offset (default 0.16) */
    int        force_bypass;   /* Explicit opticalcompensation=none opt-out */
} CsPipeline;

typedef struct {
    FT_Library  lib_clean;        /* All module stem-darkening disabled */
    FT_Library  lib_cff_coretext; /* Native FreeType CFF/autofitter darkening enabled for CoreText CFF parity */
    PgocScratch pgoc_sc;
    uint8_t     skmask_lut[16][256]; /* Verbatim main SkMaskGamma(1.8, 0.25) LUT */
    uint8_t     c2_lut[16][256];     /* 1D pre-blend LUT approximation of C2 (dst = 1 - src) */
} CsContext;

typedef struct {
    int width;
    int height;
    int left;
    int top;
    uint8_t cov[256 * 256];
} CsGlyphMask;

typedef struct {
    int    geom_holes;
    int    geom_area_px;
    int    opt_holes;
    int    opt_area_px;
    int    opt_aperture_px;
    int    geom_destroyed;   /* Holes lost on raw cov>=128 vs stock ref */
    int    opt_wall_broken;  /* Additional holes lost only after compositing (geom_holes - opt_holes) */
} CsCounterSplit;

int  cs_context_init(CsContext *ctx);
void cs_context_fini(CsContext *ctx);

double cs_srgb_to_linear(double c);
double cs_linear_to_srgb(double y);
double cs_linear_to_Lstar01(double y_lin);
double cs_rgb_to_deltaE76(CsRGB a, CsRGB b);

/* Composite a single opaque foreground color (with alpha fg_a and glyph cov 0..255) over opaque bg. */
CsRGB cs_composite_opaque(const CsContext *ctx, CsCompMode comp, uint8_t cov_u8,
                          CsRGB fg, double fg_a, CsRGB bg, int bypass_lut);

/* Render glyph mask onto an offscreen transparent premultiplied RGBA pixel (r,g,b,a),
 * then composite that offscreen surface over opaque backdrop (tests transparent surface behavior). */
CsRGB cs_composite_via_transparent(const CsContext *ctx, CsCompMode comp, uint8_t cov_u8,
                                   CsRGB fg, double fg_a, CsRGB backdrop, int bypass_lut);

/* Composite two overlapping glyphs (cov1 then cov2) sequentially over opaque bg. */
CsRGB cs_composite_overlap2(const CsContext *ctx, CsCompMode comp,
                            uint8_t cov1, uint8_t cov2,
                            CsRGB fg, double fg_a, CsRGB bg, int bypass_lut);

/* Rasterize a single glyph through `pipe` at `(ppem, subpx_x)` into `out_mask`.
 * For CFF faces under CS_GEOM_CORETEXT, uses `ctx->lib_cff_coretext` for exact native CFF parity! */
int cs_rasterize_glyph(CsContext *ctx, const char *font_path, int face_index, int wght_override,
                       FT_Face clean_face, FT_Face cff_ct_face, FT_UInt gid,
                       double ppem, double subpx_x, const CsPipeline *pipe,
                       CsRGB fg, int face_pixel_bypass,
                       CsGlyphMask *out_mask, PgocResult *out_pgoc);

/* Measure split geometric (cov>=128) vs optical (composited BoW ink>=128) 4-connected counters. */
void cs_measure_counters_split(const CsContext *ctx, const CsGlyphMask *mask,
                               CsCompMode comp, int bypass_lut,
                               CsCounterSplit *out);

/* Render a full UTF-8 string using HarfBuzz shaping into an RGBA8888 buffer (caller allocates w*h*4).
 * Returns rendered dimensions and summary metrics. */
typedef struct {
    int    width;
    int    height;
    int    n_glyphs;
    double mean_dx_px;
    double mean_dy_px;
    double bow_ink_px;
    double gt_area_px;
    double mean_fgrid;
    int    pixel_bypass;
    int    is_cff;
} CsTextRenderStats;

int cs_render_text_rgba(CsContext *ctx, const char *font_path, int face_index, int wght_override,
                        double ppem, const char *utf8_text, const CsPipeline *pipe,
                        CsRGB fg, double fg_alpha, CsRGB bg, int bg_checkerboard,
                        uint8_t *out_rgba, int max_w, int max_h,
                        CsTextRenderStats *out_stats);

#ifdef __cplusplus
}
#endif

#endif /* CLEARSTEM_BASELINES_H */
