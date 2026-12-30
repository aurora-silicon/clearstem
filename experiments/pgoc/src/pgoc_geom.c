/*
 * pgoc_geom.c — Hardened standalone PGOC & Hydraulic optical stem compensation
 */

#include "pgoc_geom.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

static double clamp_d(double v, double lo, double hi) {
    if (!isfinite(v)) return lo;
    return v < lo ? lo : (v > hi ? hi : v);
}

static int cmp_double(const void *a, const void *b) {
    double da = *(const double *)a, db = *(const double *)b;
    return (da > db) - (da < db);
}

PgocParams pgoc_default_params(PgocMode mode, double strength) {
    PgocParams p;
    p.mode              = mode;
    p.strength          = clamp_d(strength, 0.0, 2.0);
    p.w0_px             = 1.80;
    p.delta_max_px      = 0.16;
    p.w_min_px          = 0.55;
    p.rho_thin          = 0.14;
    p.beta_clear        = 0.16;
    p.force_bypass      = 0;
    p.pixel_grid_bypass = 0;
    return p;
}

PgocParams pgoc_weak_srgb_candidate_params(void) {
    return pgoc_default_params(PGOC_MODE_PGOC, PGOC_WEAK_SRGB_CANDIDATE_STRENGTH);
}

int pgoc_validate_params(const PgocParams *params) {
    if (!params) return PGOC_ERR_NULL;
    if (params->mode != PGOC_MODE_OFF &&
        params->mode != PGOC_MODE_PGOC &&
        params->mode != PGOC_MODE_HYDRAULIC) {
        return PGOC_ERR_INVALID_PARAM;
    }
    if (!isfinite(params->strength) || params->strength < 0.0 || params->strength > 2.0)
        return PGOC_ERR_INVALID_PARAM;
    if (!isfinite(params->w0_px) || params->w0_px < 0.25 || params->w0_px > 16.0)
        return PGOC_ERR_INVALID_PARAM;
    if (!isfinite(params->delta_max_px) || params->delta_max_px < 0.0 || params->delta_max_px > 1.0)
        return PGOC_ERR_INVALID_PARAM;
    if (!isfinite(params->w_min_px) || params->w_min_px < 0.05 || params->w_min_px > 4.0)
        return PGOC_ERR_INVALID_PARAM;
    if (!isfinite(params->rho_thin) || params->rho_thin < 0.0 || params->rho_thin > 0.5)
        return PGOC_ERR_INVALID_PARAM;
    if (!isfinite(params->beta_clear) || params->beta_clear < 0.0 || params->beta_clear > 0.5)
        return PGOC_ERR_INVALID_PARAM;
    return PGOC_OK;
}

static int validate_outline(const FT_Outline *o) {
    if (!o) return PGOC_ERR_NULL;
    if (o->n_points == 0 || o->n_contours == 0) return PGOC_OK;
    if (!o->points || !o->tags || !o->contours) return PGOC_ERR_INVALID_OUTLINE;

    /* Validate contour endpoints monotonically within [0, n_points - 1]. */
    int prev = -1;
    for (int c = 0; c < o->n_contours; c++) {
        int end = (int)o->contours[c];
        if (end <= prev || end >= o->n_points) return PGOC_ERR_INVALID_OUTLINE;
        prev = end;
    }
    if (prev != o->n_points - 1) return PGOC_ERR_INVALID_OUTLINE;

    /* Guard against extreme/overflow 26.6 coordinates. */
    for (int i = 0; i < o->n_points; i++) {
        FT_Pos x = o->points[i].x;
        FT_Pos y = o->points[i].y;
        if (x > PGOC_MAX_COORD_26_6 || x < -PGOC_MAX_COORD_26_6 ||
            y > PGOC_MAX_COORD_26_6 || y < -PGOC_MAX_COORD_26_6) {
            return PGOC_ERR_INVALID_OUTLINE;
        }
    }

    if (FT_Outline_Check((FT_Outline *)o) != 0) return PGOC_ERR_INVALID_OUTLINE;
    return PGOC_OK;
}

/* ---- Zero-allocation outline flattening with explicit overflow tracking ---- */

static void flat_push(PgocScratch *sc, double x, double y) {
    if (sc->overflow_pts || sc->overflow_contours) return;
    if (sc->n_pts >= PGOC_MAX_FLAT_PTS) {
        sc->overflow_pts = 1;
        return;
    }
    if (sc->n_pts > sc->c_start[sc->n_contours]) {
        PgocPt prev = sc->pts[sc->n_pts - 1];
        if (fabs(prev.x - x) < 1e-6 && fabs(prev.y - y) < 1e-6) return;
    }
    sc->pts[sc->n_pts].x = x;
    sc->pts[sc->n_pts].y = y;
    sc->n_pts++;
}

static void flat_quad(PgocScratch *sc, PgocPt p0, PgocPt p1, PgocPt p2, double tol, int depth) {
    if (sc->overflow_pts || sc->overflow_contours) return;
    double mx = 0.25 * p0.x + 0.5 * p1.x + 0.25 * p2.x;
    double my = 0.25 * p0.y + 0.5 * p1.y + 0.25 * p2.y;
    double lx = 0.5 * (p0.x + p2.x), ly = 0.5 * (p0.y + p2.y);
    if (depth >= 7 || hypot(mx - lx, my - ly) <= tol) {
        flat_push(sc, p2.x, p2.y);
        return;
    }
    PgocPt q0 = { 0.5 * (p0.x + p1.x), 0.5 * (p0.y + p1.y) };
    PgocPt q1 = { 0.5 * (p1.x + p2.x), 0.5 * (p1.y + p2.y) };
    PgocPt m  = { mx, my };
    flat_quad(sc, p0, q0, m, tol, depth + 1);
    flat_quad(sc, m, q1, p2, tol, depth + 1);
}

static void flat_cubic(PgocScratch *sc, PgocPt p0, PgocPt p1, PgocPt p2, PgocPt p3, double tol, int depth) {
    if (sc->overflow_pts || sc->overflow_contours) return;
    double dx = p3.x - p0.x, dy = p3.y - p0.y;
    double len = hypot(dx, dy);
    double d1, d2;
    if (len < 1e-6) {
        d1 = hypot(p1.x - p0.x, p1.y - p0.y);
        d2 = hypot(p2.x - p0.x, p2.y - p0.y);
    } else {
        d1 = fabs((p1.x - p0.x) * dy - (p1.y - p0.y) * dx) / len;
        d2 = fabs((p2.x - p0.x) * dy - (p2.y - p0.y) * dx) / len;
    }
    if (depth >= 7 || fmax(d1, d2) <= tol) {
        flat_push(sc, p3.x, p3.y);
        return;
    }
    PgocPt p01   = { 0.5 * (p0.x + p1.x), 0.5 * (p0.y + p1.y) };
    PgocPt p12   = { 0.5 * (p1.x + p2.x), 0.5 * (p1.y + p2.y) };
    PgocPt p23   = { 0.5 * (p2.x + p3.x), 0.5 * (p2.y + p3.y) };
    PgocPt p012  = { 0.5 * (p01.x + p12.x), 0.5 * (p01.y + p12.y) };
    PgocPt p123  = { 0.5 * (p12.x + p23.x), 0.5 * (p12.y + p23.y) };
    PgocPt p0123 = { 0.5 * (p012.x + p123.x), 0.5 * (p012.y + p123.y) };
    flat_cubic(sc, p0, p01, p012, p0123, tol, depth + 1);
    flat_cubic(sc, p0123, p123, p23, p3, tol, depth + 1);
}

typedef struct {
    PgocScratch *sc;
    PgocPt       cur;
    double       tol;
    int          in_contour;
} FlatCtx;

static int cb_move(const FT_Vector *to, void *user) {
    FlatCtx *c = (FlatCtx *)user;
    if (c->in_contour && c->sc->n_contours < PGOC_MAX_CONTOURS) {
        c->sc->c_end[c->sc->n_contours] = c->sc->n_pts;
        c->sc->n_contours++;
    }
    if (c->sc->n_contours >= PGOC_MAX_CONTOURS) {
        c->sc->overflow_contours = 1;
        c->in_contour = 0;
        return 0;
    }
    c->sc->c_start[c->sc->n_contours] = c->sc->n_pts;
    c->in_contour = 1;
    c->cur.x = to->x / 64.0;
    c->cur.y = to->y / 64.0;
    flat_push(c->sc, c->cur.x, c->cur.y);
    return 0;
}

static int cb_line(const FT_Vector *to, void *user) {
    FlatCtx *c = (FlatCtx *)user;
    if (!c->in_contour || c->sc->overflow_pts || c->sc->overflow_contours) return 0;
    c->cur.x = to->x / 64.0;
    c->cur.y = to->y / 64.0;
    flat_push(c->sc, c->cur.x, c->cur.y);
    return 0;
}

static int cb_conic(const FT_Vector *ctrl, const FT_Vector *to, void *user) {
    FlatCtx *c = (FlatCtx *)user;
    if (!c->in_contour || c->sc->overflow_pts || c->sc->overflow_contours) return 0;
    PgocPt p1 = { ctrl->x / 64.0, ctrl->y / 64.0 };
    PgocPt p2 = { to->x / 64.0,   to->y / 64.0 };
    flat_quad(c->sc, c->cur, p1, p2, c->tol, 0);
    c->cur = p2;
    return 0;
}

static int cb_cubic(const FT_Vector *c1, const FT_Vector *c2, const FT_Vector *to, void *user) {
    FlatCtx *c = (FlatCtx *)user;
    if (!c->in_contour || c->sc->overflow_pts || c->sc->overflow_contours) return 0;
    PgocPt p1 = { c1->x / 64.0, c1->y / 64.0 };
    PgocPt p2 = { c2->x / 64.0, c2->y / 64.0 };
    PgocPt p3 = { to->x / 64.0, to->y / 64.0 };
    flat_cubic(c->sc, c->cur, p1, p2, p3, c->tol, 0);
    c->cur = p3;
    return 0;
}

static int flatten_outline(const FT_Outline *o, double tol, PgocScratch *sc) {
    sc->n_pts             = 0;
    sc->n_contours        = 0;
    sc->n_vsegs           = 0;
    sc->n_hsegs           = 0;
    sc->overflow_pts      = 0;
    sc->overflow_contours = 0;
    sc->overflow_segs     = 0;
    sc->decompose_error   = 0;

    FlatCtx ctx = { sc, {0, 0}, tol, 0 };
    FT_Outline_Funcs funcs = { cb_move, cb_line, cb_conic, cb_cubic, 0, 0 };
    FT_Error err = FT_Outline_Decompose((FT_Outline *)o, &funcs, &ctx);
    if (err != 0) {
        sc->decompose_error = (int)err;
        return PGOC_ERR_FREETYPE;
    }
    if (ctx.in_contour && sc->n_contours < PGOC_MAX_CONTOURS) {
        sc->c_end[sc->n_contours] = sc->n_pts;
        sc->n_contours++;
    }
    return PGOC_OK;
}

/* ---- Outline geometric analysis ---- */

typedef struct {
    double w_x;
    double w_y;
    double w_hyd;
    double c_eff;
    double f_grid;
    double bbox_w;
    double bbox_h;
    int    degenerate;
    int    scratch_overflow;
    int    fallback_hydraulic;
} OutlineStats;

static int analyze_outline(const FT_Outline *o, int compute_hv_pairs,
                           PgocScratch *sc, OutlineStats *st) {
    memset(st, 0, sizeof(*st));
    st->w_x = st->w_y = st->w_hyd = 1.5;
    st->c_eff = 100.0;

    int flat_rc = flatten_outline(o, 0.15, sc);
    if (flat_rc != PGOC_OK) return flat_rc;

    /* If points or contours overflowed scratch capacity, hole contours or outer
     * boundaries may have been truncated. Never compute partial/corrupted geometry:
     * signal explicit safe no-op. */
    if (sc->overflow_pts || sc->overflow_contours) {
        st->scratch_overflow = 1;
        return PGOC_OK;
    }

    if (sc->n_contours == 0 || sc->n_pts < 3) {
        st->degenerate = 1;
        return PGOC_OK;
    }

    double total_signed_area = 0.0;
    double total_perim = 0.0;
    double gx0 = 1e12, gy0 = 1e12, gx1 = -1e12, gy1 = -1e12;
    double c_area[PGOC_MAX_CONTOURS];
    double c_perim[PGOC_MAX_CONTOURS];
    double c_minx[PGOC_MAX_CONTOURS], c_maxx[PGOC_MAX_CONTOURS];
    double c_miny[PGOC_MAX_CONTOURS], c_maxy[PGOC_MAX_CONTOURS];

    sc->n_vsegs = 0;
    sc->n_hsegs = 0;
    double grid_aligned_len = 0.0, total_edge_len = 0.0;

    for (int ci = 0; ci < sc->n_contours; ci++) {
        int s = sc->c_start[ci], e = sc->c_end[ci];
        int n = e - s;
        if (n < 2) {
            c_area[ci] = 0.0; c_perim[ci] = 0.0;
            c_minx[ci] = c_maxx[ci] = c_miny[ci] = c_maxy[ci] = 0.0;
            continue;
        }
        double a = 0.0, p = 0.0;
        double mx0 = 1e12, my0 = 1e12, mx1 = -1e12, my1 = -1e12;
        for (int k = 0; k < n; k++) {
            PgocPt p0 = sc->pts[s + k];
            PgocPt p1 = sc->pts[s + (k + 1) % n];
            a += p0.x * p1.y - p1.x * p0.y;
            double dx = p1.x - p0.x, dy = p1.y - p0.y;
            double len = hypot(dx, dy);
            p += len;
            total_edge_len += len;

            if (p0.x < mx0) mx0 = p0.x;
            if (p0.x > mx1) mx1 = p0.x;
            if (p0.y < my0) my0 = p0.y;
            if (p0.y > my1) my1 = p0.y;

            if (len >= 0.40) {
                if (fabs(dx) < 0.06 * len) {
                    double frac = fabs(p0.x - round(p0.x));
                    if (frac < 1.0 / 32.0) grid_aligned_len += len;
                    if (compute_hv_pairs) {
                        if (sc->n_vsegs < PGOC_MAX_SEGS) {
                            sc->vsegs[sc->n_vsegs++] = (PgocSeg){
                                0.5 * (p0.x + p1.x), fmin(p0.y, p1.y), fmax(p0.y, p1.y),
                                (dy > 0.0) ? 1 : -1
                            };
                        } else {
                            sc->overflow_segs = 1;
                        }
                    }
                } else if (fabs(dy) < 0.06 * len) {
                    double frac = fabs(p0.y - round(p0.y));
                    if (frac < 1.0 / 32.0) grid_aligned_len += len;
                    if (compute_hv_pairs) {
                        if (sc->n_hsegs < PGOC_MAX_SEGS) {
                            sc->hsegs[sc->n_hsegs++] = (PgocSeg){
                                0.5 * (p0.y + p1.y), fmin(p0.x, p1.x), fmax(p0.x, p1.x),
                                (dx > 0.0) ? 1 : -1
                            };
                        } else {
                            sc->overflow_segs = 1;
                        }
                    }
                }
            }
        }
        c_area[ci] = 0.5 * a;
        c_perim[ci] = p;
        c_minx[ci] = mx0; c_maxx[ci] = mx1;
        c_miny[ci] = my0; c_maxy[ci] = my1;
        if (mx0 < gx0) gx0 = mx0;
        if (mx1 > gx1) gx1 = mx1;
        if (my0 < gy0) gy0 = my0;
        if (my1 > gy1) gy1 = my1;
        total_signed_area += c_area[ci];
        total_perim += p;
    }

    double abs_area = fabs(total_signed_area);
    if (abs_area < 1e-4 || total_perim < 1e-4 || gx1 <= gx0 || gy1 <= gy0) {
        st->degenerate = 1;
        return PGOC_OK;
    }

    st->bbox_w = gx1 - gx0;
    st->bbox_h = gy1 - gy0;
    st->f_grid = (total_edge_len > 1e-6) ? (grid_aligned_len / total_edge_len) : 0.0;
    st->w_hyd  = 2.0 * abs_area / total_perim;

    int main_sign = (total_signed_area >= 0.0) ? 1 : -1;

    /* Interior hole clearance bound */
    double min_hole = 100.0;
    for (int ci = 0; ci < sc->n_contours; ci++) {
        if (c_area[ci] * main_sign < -0.02 && c_perim[ci] > 1e-3) {
            double hw = c_maxx[ci] - c_minx[ci];
            double hh = c_maxy[ci] - c_miny[ci];
            double hd = 4.0 * fabs(c_area[ci]) / c_perim[ci];
            double cl = fmin(fmin(hw, hh), hd);
            if (cl > 0.05 && cl < min_hole) min_hole = cl;
        }
    }

    /* Multi-stroke inter-stroke white channel bound (dense CJK/Indic) */
    double c_fill = 100.0;
    if (sc->n_contours >= 3 && st->bbox_w > 1.0 && st->bbox_h > 1.0) {
        double white_area = fmax(0.0, st->bbox_w * st->bbox_h - abs_area);
        if (total_perim > 1e-6) {
            c_fill = 2.0 * white_area / total_perim;
            if (c_fill < 0.25) c_fill = 0.25;
        }
    }
    st->c_eff = fmin(min_hole, c_fill);

    /* If segment table overflowed (very dense glyph), ALL contours/area/clearance
     * are still exact; fall back cleanly to hydraulic width rather than skewed
     * partial segment pairs. */
    if (!compute_hv_pairs || sc->overflow_segs) {
        st->w_x = st->w_hyd;
        st->w_y = st->w_hyd;
        if (compute_hv_pairs && sc->overflow_segs) st->fallback_hydraulic = 1;
        return PGOC_OK;
    }

    /* Opposite-direction vertical & horizontal segment pairing */
    double vw_samples[PGOC_MAX_SEGS];
    int n_vw = 0;
    for (int i = 0; i < sc->n_vsegs && n_vw < PGOC_MAX_SEGS; i++) {
        double best_d = 1e9;
        double in_dir = (double)(-main_sign * sc->vsegs[i].dir);
        for (int j = 0; j < sc->n_vsegs; j++) {
            if (i == j || sc->vsegs[i].dir == sc->vsegs[j].dir) continue;
            double ov = fmin(sc->vsegs[i].hi, sc->vsegs[j].hi)
                      - fmax(sc->vsegs[i].lo, sc->vsegs[j].lo);
            if (ov <= 0.25) continue;
            double diff = sc->vsegs[j].coord - sc->vsegs[i].coord;
            if (diff * in_dir > 0.15 && fabs(diff) < best_d) best_d = fabs(diff);
        }
        if (best_d < 1e8 && best_d < 0.65 * fmax(st->bbox_w, 1.0)) {
            vw_samples[n_vw++] = best_d;
        }
    }

    double hw_samples[PGOC_MAX_SEGS];
    int n_hw = 0;
    for (int i = 0; i < sc->n_hsegs && n_hw < PGOC_MAX_SEGS; i++) {
        double best_d = 1e9;
        double in_dir = (double)(main_sign * sc->hsegs[i].dir);
        for (int j = 0; j < sc->n_hsegs; j++) {
            if (i == j || sc->hsegs[i].dir == sc->hsegs[j].dir) continue;
            double ov = fmin(sc->hsegs[i].hi, sc->hsegs[j].hi)
                      - fmax(sc->hsegs[i].lo, sc->hsegs[j].lo);
            if (ov <= 0.25) continue;
            double diff = sc->hsegs[j].coord - sc->hsegs[i].coord;
            if (diff * in_dir > 0.15 && fabs(diff) < best_d) best_d = fabs(diff);
        }
        if (best_d < 1e8 && best_d < 0.65 * fmax(st->bbox_h, 1.0)) {
            hw_samples[n_hw++] = best_d;
        }
    }

    if (n_vw >= 2) {
        qsort(vw_samples, (size_t)n_vw, sizeof(double), cmp_double);
        st->w_x = vw_samples[n_vw / 2];
    } else {
        st->w_x = st->w_hyd;
    }

    if (n_hw >= 2) {
        qsort(hw_samples, (size_t)n_hw, sizeof(double), cmp_double);
        st->w_y = hw_samples[n_hw / 2];
    } else {
        st->w_y = st->w_hyd;
    }
    return PGOC_OK;
}

static double pgoc_delta_opt(double w_px, const PgocParams *p) {
    if (p->strength <= 0.0 || !isfinite(w_px) || w_px <= 1e-4) return 0.0;
    double r = w_px / p->w0_px;
    double thin_ramp = 1.0 - exp(-(w_px * w_px) / (p->w_min_px * p->w_min_px));
    double raw = p->strength * (p->delta_max_px / (1.0 + r * r)) * thin_ramp;
    double rel_cap = p->strength * p->rho_thin * w_px;
    if (rel_cap > 1e-6) raw = rel_cap * tanh(raw / rel_cap);
    return isfinite(raw) && raw > 0.0 ? raw : 0.0;
}

double pgoc_measure_outline_grid_fraction(const FT_Outline *outline, PgocScratch *sc) {
    if (!outline || !sc) return 0.0;
    if (validate_outline(outline) != PGOC_OK) return 0.0;
    OutlineStats st;
    if (analyze_outline(outline, 0, sc, &st) != PGOC_OK) return 0.0;
    if (st.scratch_overflow || st.degenerate) return 0.0;
    return st.f_grid;
}

int pgoc_detect_face_pixel_grid(FT_Face face, double ppem, PgocScratch *sc,
                                double *out_mean_fgrid) {
    if (out_mean_fgrid) *out_mean_fgrid = 0.0;
    if (!face || !sc || !FT_IS_SCALABLE(face) || face->units_per_EM == 0 ||
        !isfinite(ppem) || ppem <= 0.0 || ppem > 4096.0) {
        return 0;
    }

    static const unsigned long probes[] = {
        'H', 'E', 'F', 'L', 'T', 'I', 'O', 'a', 'e', 'n', 'o', 'm', '0', '8'
    };
    const int n_probes = (int)(sizeof(probes) / sizeof(probes[0]));
    double scale = (ppem * 64.0) / (double)face->units_per_EM;

    double sum_f = 0.0;
    int counted = 0;
    FT_Vector      tmp_pts[PGOC_MAX_FLAT_PTS];
    unsigned char  tmp_tags[PGOC_MAX_FLAT_PTS];
    unsigned short tmp_cont[PGOC_MAX_CONTOURS];

    for (int i = 0; i < n_probes; i++) {
        FT_UInt gid = FT_Get_Char_Index(face, probes[i]);
        if (!gid) continue;
        if (FT_Load_Glyph(face, gid,
                          FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING |
                          FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE |
                          FT_LOAD_IGNORE_TRANSFORM) != 0)
            continue;
        if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE) continue;
        const FT_Outline *src = &face->glyph->outline;
        if (src->n_points <= 0 || src->n_contours <= 0 ||
            !src->points || !src->tags || !src->contours ||
            src->n_points > PGOC_MAX_FLAT_PTS || src->n_contours > PGOC_MAX_CONTOURS)
            continue;

        FT_Outline scaled;
        scaled.n_points   = src->n_points;
        scaled.n_contours = src->n_contours;
        scaled.flags      = src->flags;
        scaled.points     = tmp_pts;
        scaled.tags       = tmp_tags;
        scaled.contours   = tmp_cont;
        int coord_ok = 1;
        for (int k = 0; k < src->n_points; k++) {
            double sx = (double)src->points[k].x * scale;
            double sy = (double)src->points[k].y * scale;
            if (!isfinite(sx) || !isfinite(sy) ||
                fabs(sx) > (double)PGOC_MAX_COORD_26_6 ||
                fabs(sy) > (double)PGOC_MAX_COORD_26_6) {
                coord_ok = 0;
                break;
            }
            tmp_pts[k].x = (FT_Pos)llround(sx);
            tmp_pts[k].y = (FT_Pos)llround(sy);
            tmp_tags[k]  = src->tags[k];
        }
        if (!coord_ok) continue;
        memcpy(tmp_cont, src->contours, (size_t)src->n_contours * sizeof(unsigned short));

        sum_f += pgoc_measure_outline_grid_fraction(&scaled, sc);
        counted++;
    }

    if (counted < 3) return 0;
    double mean_f = sum_f / (double)counted;
    if (out_mean_fgrid) *out_mean_fgrid = mean_f;
    return (mean_f >= 0.85) ? 1 : 0;
}

int pgoc_compensate_outline(FT_Outline *outline, const PgocParams *params,
                            PgocScratch *sc, PgocResult *out) {
    if (out) memset(out, 0, sizeof(*out));
    if (!outline || !params || !sc) return PGOC_ERR_NULL;

    int p_rc = pgoc_validate_params(params);
    if (p_rc != PGOC_OK) return p_rc;

    int o_rc = validate_outline(outline);
    if (o_rc != PGOC_OK) return o_rc;

    if (outline->n_points == 0 || outline->n_contours == 0) {
        if (out) out->bypassed = 1;
        return PGOC_OK;
    }

    if (params->mode == PGOC_MODE_OFF || params->strength <= 0.0 ||
        params->force_bypass || params->pixel_grid_bypass) {
        if (out) out->bypassed = (params->force_bypass || params->pixel_grid_bypass) ? 1 : 0;
        return PGOC_OK;
    }

    OutlineStats st;
    int use_hv = (params->mode == PGOC_MODE_PGOC);
    int a_rc = analyze_outline(outline, use_hv, sc, &st);
    if (a_rc != PGOC_OK) {
        if (out) out->ft_error = sc->decompose_error;
        return a_rc;
    }

    if (st.scratch_overflow || st.degenerate) {
        if (out) {
            out->bypassed         = 1;
            out->scratch_overflow = st.scratch_overflow;
        }
        return PGOC_OK;
    }

    if (out) {
        out->w_x                = st.w_x;
        out->w_y                = st.w_y;
        out->w_hyd              = st.w_hyd;
        out->c_eff              = st.c_eff;
        out->f_grid             = st.f_grid;
        out->fallback_hydraulic = st.fallback_hydraulic;
    }

    double dx_raw = 0.0, dy_raw = 0.0;
    if (params->mode == PGOC_MODE_HYDRAULIC || st.fallback_hydraulic) {
        double d = pgoc_delta_opt(st.w_hyd, params);
        dx_raw = d;
        dy_raw = d;
    } else {
        dx_raw = pgoc_delta_opt(st.w_x, params);
        dy_raw = pgoc_delta_opt(st.w_y, params);
        /* Protect high-contrast serif hairlines when horizontal stems are much thinner than vertical */
        if (st.w_x > 1e-3 && st.w_y > 1e-3) {
            double dom = pgoc_delta_opt(fmax(st.w_x, st.w_y), params);
            double ratio = clamp_d(st.w_y / st.w_x, 0.35, 1.15);
            double y_cap = fmax(dx_raw, dom) * ratio;
            if (dy_raw > y_cap) dy_raw = y_cap;
        }
    }

    /* Smooth interior hole & inter-stroke clearance cap */
    double c_cap = params->beta_clear * st.c_eff;
    double dx_edge = (c_cap > 1e-4) ? (c_cap * tanh(dx_raw / c_cap)) : 0.0;
    double dy_edge = (c_cap > 1e-4) ? (c_cap * tanh(dy_raw / c_cap)) : 0.0;

    FT_Pos xstr = (FT_Pos)llround(2.0 * dx_edge * 64.0);
    FT_Pos ystr = (FT_Pos)llround(2.0 * dy_edge * 64.0);
    if (xstr > 0 || ystr > 0) {
        /* FT_Outline_EmboldenXY validates orientation before modifying any points;
         * checking its return code guarantees no half-mutated outline on error. */
        FT_Error err = FT_Outline_EmboldenXY(outline, xstr, ystr);
        if (err != 0) {
            if (out) out->ft_error = (int)err;
            return PGOC_ERR_FREETYPE;
        }
        FT_Outline_Translate(outline, -xstr / 2, -ystr / 2);
    }

    if (out) {
        out->dx_px = xstr / 64.0;
        out->dy_px = ystr / 64.0;
    }
    return PGOC_OK;
}
