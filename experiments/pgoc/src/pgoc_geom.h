/*
 * pgoc_geom.h — Independent, foreground-agnostic optical stem compensation
 *
 * Implements full PGOC (Principled Geometry-Aware Optical Compensation) and
 * the simpler Hydraulic-only model as a standalone, zero-allocation C11
 * capability operating strictly on scaled FT_Outline geometry.
 *
 * Design invariants:
 *   - Foreground-agnostic (1x glyph cache; zero color/compositor coupling)
 *   - Display-agnostic (zero PPI/EDID/panel assumptions; purely ppem/outline)
 *   - Hinting-orthogonal (operates identically on unhinted or hinted outlines)
 *   - Advance-invariant (center-preserving offset; never alters advances)
 *   - Zero steady-state heap allocations via caller-owned PgocScratch
 */

#ifndef CLEARSTEM_PGOC_GEOM_H
#define CLEARSTEM_PGOC_GEOM_H

#include <stdint.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_OUTLINE_H

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    PGOC_MODE_OFF       = 0, /* No outline modification */
    PGOC_MODE_PGOC      = 1, /* Full PGOC: H/V stem pairing + hydraulic fallback + clearance cap */
    PGOC_MODE_HYDRAULIC = 2  /* Simpler model: hydraulic width 2|A|/P + clearance cap (no H/V pairing) */
} PgocMode;

typedef struct {
    PgocMode mode;
    double   strength;          /* User strength scalar: 0.0 (off) .. 1.5 (strong); default 1.0 */
    double   w0_px;             /* Nyquist decay transition width (px); default 1.80 */
    double   delta_max_px;      /* Max per-edge offset ceiling (px); default 0.16 */
    double   w_min_px;          /* Thin-stem ramp scale (px); default 0.55 */
    double   rho_thin;          /* Proportional thin-stem cap fraction; default 0.14 */
    double   beta_clear;        /* Counter/inter-stroke clearance fraction; default 0.16 */
    int      force_bypass;      /* Explicit per-font/strike opt-out (e.g. opticalcompensation=none) */
    int      pixel_grid_bypass; /* Face/strike-level pixel-grid detection result (0 or 1) */
} PgocParams;

typedef struct {
    double dx_px;     /* Applied total horizontal expansion (26.6 rounded to px) */
    double dy_px;     /* Applied total vertical expansion (26.6 rounded to px) */
    double w_x;       /* Measured vertical stem width (px) */
    double w_y;       /* Measured horizontal stem width (px) */
    double w_hyd;     /* Hydraulic width 2|A|/P (px) */
    double c_eff;     /* Effective interior/inter-stroke clearance (px) */
    double f_grid;    /* Measured pixel-grid alignment fraction [0..1] */
    int    bypassed;  /* 1 if compensation was skipped (opt-out or pixel-grid) */
} PgocResult;

/* Caller-owned scratch workspace for zero-allocation execution. */
#define PGOC_MAX_FLAT_PTS  4096
#define PGOC_MAX_CONTOURS  256
#define PGOC_MAX_SEGS      64

typedef struct {
    double x, y;
} PgocPt;

typedef struct {
    double coord, lo, hi;
    int    dir;
} PgocSeg;

typedef struct {
    PgocPt  pts[PGOC_MAX_FLAT_PTS];
    int     c_start[PGOC_MAX_CONTOURS];
    int     c_end[PGOC_MAX_CONTOURS];
    int     n_pts;
    int     n_contours;
    PgocSeg vsegs[PGOC_MAX_SEGS];
    int     n_vsegs;
    PgocSeg hsegs[PGOC_MAX_SEGS];
    int     n_hsegs;
} PgocScratch;

/* Populate default PGOC parameters for the chosen mode and strength. */
PgocParams pgoc_default_params(PgocMode mode, double strength);

/* Measure pixel-grid alignment fraction f_grid on a single outline. */
double pgoc_measure_outline_grid_fraction(const FT_Outline *outline, PgocScratch *sc);

/* Face/strike-level pixel-grid detector (0/936 false positives on ordinary fonts).
 * Samples representative glyphs at `ppem` via FT_LOAD_NO_SCALE and returns 1 if
 * mean f_grid >= 0.85 across sampled axis-aligned glyphs, else 0. */
int pgoc_detect_face_pixel_grid(FT_Face face, double ppem, PgocScratch *sc,
                                double *out_mean_fgrid);

/* Compute and apply centered in-place optical compensation on `outline`.
 * Zero heap allocations. Returns 0 on success. */
int pgoc_compensate_outline(FT_Outline *outline, const PgocParams *params,
                            PgocScratch *sc, PgocResult *out);

#ifdef __cplusplus
}
#endif

#endif /* CLEARSTEM_PGOC_GEOM_H */
