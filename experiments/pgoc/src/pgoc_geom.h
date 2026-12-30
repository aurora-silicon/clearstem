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
 *   - Explicit overflow & parameter hardening (no silent truncation corruption)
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

typedef enum {
    PGOC_OK                  =  0,
    PGOC_ERR_NULL            = -1, /* Required pointer argument was NULL */
    PGOC_ERR_INVALID_PARAM   = -2, /* Parameter out of valid range or non-finite */
    PGOC_ERR_INVALID_OUTLINE = -3, /* Outline failed structural/coordinate validation */
    PGOC_ERR_FREETYPE        = -4  /* FreeType decompose/embolden call returned error */
} PgocStatus;

/* Promising experimentally selected operating point for stock sRGB compositing.
 * Treated as an experimental candidate, NOT a universally validated optimum. */
#define PGOC_WEAK_SRGB_CANDIDATE_STRENGTH 0.35

/* Hard coordinate guard in 26.6 pixels (~8.38 million px) to prevent fixed/float overflow. */
#define PGOC_MAX_COORD_26_6 ((FT_Pos)0x1FFFFFFF)

typedef struct {
    PgocMode mode;
    double   strength;          /* User strength scalar: [0.0, 2.0] (UI recommended 0.0..1.5) */
    double   w0_px;             /* Nyquist decay transition width (px); [0.25, 16.0], default 1.80 */
    double   delta_max_px;      /* Max per-edge offset ceiling (px); [0.0, 1.0], default 0.16 */
    double   w_min_px;          /* Thin-stem ramp scale (px); [0.05, 4.0], default 0.55 */
    double   rho_thin;          /* Proportional thin-stem cap fraction; [0.0, 0.5], default 0.14 */
    double   beta_clear;        /* Counter/inter-stroke clearance fraction; [0.0, 0.5], default 0.16 */
    int      force_bypass;      /* Explicit per-font/strike opt-out */
    int      pixel_grid_bypass; /* Face/strike-level pixel-grid detection result (0 or 1) */
} PgocParams;

typedef struct {
    double dx_px;              /* Applied total horizontal expansion (26.6 rounded to px) */
    double dy_px;              /* Applied total vertical expansion (26.6 rounded to px) */
    double w_x;                /* Measured vertical stem width (px) */
    double w_y;                /* Measured horizontal stem width (px) */
    double w_hyd;              /* Hydraulic width 2|A|/P (px) */
    double c_eff;              /* Effective interior/inter-stroke clearance (px) */
    double f_grid;             /* Measured pixel-grid alignment fraction [0..1] */
    int    bypassed;           /* 1 if compensation was skipped (opt-out, pixel-grid, degenerate, or overflow) */
    int    scratch_overflow;   /* 1 if outline exceeded scratch point/contour capacity (safe no-op) */
    int    fallback_hydraulic; /* 1 if H/V segment table filled and PGOC fell back to hydraulic width */
    int    ft_error;           /* Non-zero FT_Error if FreeType returned an error */
} PgocResult;

/* Caller-owned scratch workspace for zero-allocation execution. */
#define PGOC_MAX_FLAT_PTS  4096
#define PGOC_MAX_CONTOURS  256
#define PGOC_MAX_SEGS      128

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
    int     overflow_pts;
    int     overflow_contours;
    int     overflow_segs;
    int     decompose_error;
} PgocScratch;

/* Populate default PGOC parameters for the chosen mode and strength.
 * Non-finite strength is clamped to 0.0. */
PgocParams pgoc_default_params(PgocMode mode, double strength);

/* Populate the experimentally selected weak sRGB candidate (PGOC, strength = 0.35). */
PgocParams pgoc_weak_srgb_candidate_params(void);

/* Strictly validate all PgocParams fields. Returns PGOC_OK (0) if valid,
 * PGOC_ERR_NULL or PGOC_ERR_INVALID_PARAM otherwise. */
int pgoc_validate_params(const PgocParams *params);

/* Measure pixel-grid alignment fraction f_grid on a single outline.
 * Returns 0.0 on invalid outline or scratch overflow. */
double pgoc_measure_outline_grid_fraction(const FT_Outline *outline, PgocScratch *sc);

/* Face/strike-level pixel-grid detector (0/936 false positives on ordinary fonts).
 * Samples representative glyphs at `ppem` via FT_LOAD_NO_SCALE and returns 1 if
 * mean f_grid >= 0.85 across sampled axis-aligned glyphs, else 0. */
int pgoc_detect_face_pixel_grid(FT_Face face, double ppem, PgocScratch *sc,
                                double *out_mean_fgrid);

/* Compute and apply centered in-place optical compensation on `outline`.
 * Zero heap allocations. Returns PGOC_OK (0) on success or negative PgocStatus on error.
 * Guarantees `outline` is never left half-mutated if an error occurs. */
int pgoc_compensate_outline(FT_Outline *outline, const PgocParams *params,
                            PgocScratch *sc, PgocResult *out);

#ifdef __cplusplus
}
#endif

#endif /* CLEARSTEM_PGOC_GEOM_H */
