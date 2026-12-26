/*
 * pixel_aligned_detector.h — Conservative geometry-based pixel-aligned outline detector
 *
 * Identifies deliberately pixel-aligned TrueType/OpenType outline fonts at a given
 * active `ppem` WITHOUT requiring any proprietary SFNT table. Uses FT_LOAD_NO_SCALE
 * so detection is completely invariant to whether stem darkening is currently enabled
 * on the FT_Library.
 *
 * Two conservative tiers:
 *   - PIXEL_CLASS_STRICT_GRID (1):
 *       100% on-curve vertices (0 quadratic/cubic off-curve control points),
 *       100% strictly horizontal/vertical segments, 100% vertices & advances within
 *       <= 1/64 px of exact integer pixel boundaries at `ppem`, and exact integer
 *       coarse design-grid periodicity (design_grid_per_em <= 32, ppem % grid == 0).
 *       Matches pure stair-step pixel-outline fonts (Synthetic 6x10 / 12x20, Unscii,
 *       Cozette, Terminus TTF, etc.).
 *
 *   - PIXEL_CLASS_ALIGNED_STEMS (2):
 *       Allows smooth Bezier corners / diagonal strokes (like Erik's Unbroken Font),
 *       while requiring >= 98.0% of all on-curve horizontal/vertical stem edges
 *       (min 100 H/V edges across >= 20 glyphs) AND 100% of glyph advances to land
 *       within <= 1/64 px of exact integer pixels at `ppem`, plus exact coarse
 *       design-grid periodicity (design_grid_per_em <= 32, ppem % grid == 0).
 *
 *   - PIXEL_CLASS_NONE (0):
 *       Normal scalable outline font (or pixel font rendered at a non-intended
 *       off-grid size such as 13 ppem). Stem darkening proceeds normally.
 */

#ifndef CLEARSTEM_PIXEL_ALIGNED_DETECTOR_H
#define CLEARSTEM_PIXEL_ALIGNED_DETECTOR_H

#include <ft2build.h>
#include FT_FREETYPE_H

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    PIXEL_CLASS_NONE          = 0,
    PIXEL_CLASS_STRICT_GRID   = 1,
    PIXEL_CLASS_ALIGNED_STEMS = 2
} PixelAlignedClass;

typedef struct {
    PixelAlignedClass cls;
    int               ppem;
    int               upem;
    int               glyphs_sampled;
    int               total_points;
    int               off_curve_points;
    int               total_segments;
    int               hv_segments;
    int               diag_segments;
    int               hv_oncurve_edges;
    int               hv_oncurve_aligned;
    int               all_pts_aligned;
    int               advances_aligned;
    double            hv_aligned_ratio;
    double            all_pts_aligned_ratio;
    double            max_hv_err_px;
    double            max_adv_err_px;
    long              funit_grid_step;
    int               design_grid_per_em;
    int               exact_period_match;
} PixelAlignedReport;

/*
 * Analyze `face` at active pixel size `ppem` (using FT_LOAD_NO_SCALE so active
 * driver stem-darkening state does not disturb measurements).
 *
 * Returns the classification (PIXEL_CLASS_NONE, PIXEL_CLASS_STRICT_GRID, or
 * PIXEL_CLASS_ALIGNED_STEMS) and fills `*out_report` if non-NULL.
 */
PixelAlignedClass clearstem_detect_pixel_aligned(FT_Face             face,
                                                 int                 ppem,
                                                 PixelAlignedReport *out_report);

const char *clearstem_pixel_class_name(PixelAlignedClass cls);

#ifdef __cplusplus
}
#endif

#endif /* CLEARSTEM_PIXEL_ALIGNED_DETECTOR_H */
