/*
 * pixel_aligned_detector.c — Implementation + optional CLI corpus sweep tool.
 *
 * Build standalone sweep binary:
 *   gcc -O2 -Wall -Wextra -DPIXEL_ALIGNED_DETECTOR_MAIN pixel_aligned_detector.c \
 *       $(pkg-config --cflags freetype2) -L.../ft-build -lfreetype -lm \
 *       -o pixel_aligned_detector
 */

#include "pixel_aligned_detector.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include FT_OUTLINE_H
#include FT_MODULE_H
#include FT_MULTIPLE_MASTERS_H

#define PIXEL_TOL_PX            (1.0 / 64.0 + 1e-6)  /* <= 1/64 px (0.015625 px) */
#define MIN_GLYPHS_REQUIRED     20
#define MIN_HV_EDGES_REQUIRED   100
#define MIN_HV_ALIGNED_RATIO    0.98
#define MAX_DESIGN_GRID_PER_EM  32
#define MAX_DETECTION_PPEM      36

static long
gcd_long(long a, long b)
{
    if (a < 0) a = -a;
    if (b < 0) b = -b;
    while (b != 0) {
        long t = a % b;
        a = b;
        b = t;
    }
    return a;
}

const char *
clearstem_pixel_class_name(PixelAlignedClass cls)
{
    switch (cls) {
    case PIXEL_CLASS_STRICT_GRID:   return "STRICT_GRID";
    case PIXEL_CLASS_ALIGNED_STEMS: return "ALIGNED_STEMS";
    case PIXEL_CLASS_NONE:
    default:                        return "NONE";
    }
}

PixelAlignedClass
clearstem_detect_pixel_aligned(FT_Face             face,
                               int                 ppem,
                               PixelAlignedReport *out_report)
{
    PixelAlignedReport rep;
    memset(&rep, 0, sizeof(rep));
    rep.cls  = PIXEL_CLASS_NONE;
    rep.ppem = ppem;

    if (!face || ppem < 4 || !FT_IS_SCALABLE(face) || face->units_per_EM == 0) {
        if (out_report) *out_report = rep;
        return PIXEL_CLASS_NONE;
    }

    int upem = (int)face->units_per_EM;
    rep.upem = upem;

    /* Collect representative glyphs: prefer ASCII alphanumeric (62 glyphs),
     * fall back to first 62 non-space mapped glyphs for non-Latin fonts. */
    FT_UInt gids[64];
    int ng = 0;
    const char *ascii_alnum =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    for (const char *p = ascii_alnum; *p && ng < 62; p++) {
        FT_UInt gi = FT_Get_Char_Index(face, (FT_ULong)(unsigned char)*p);
        if (gi != 0)
            gids[ng++] = gi;
    }
    if (ng < MIN_GLYPHS_REQUIRED) {
        ng = 0;
        FT_UInt gi = 0;
        FT_ULong ch = FT_Get_First_Char(face, &gi);
        while (gi != 0 && ng < 62) {
            if (ch > 0x20)
                gids[ng++] = gi;
            ch = FT_Get_Next_Char(face, ch, &gi);
        }
    }

    long aligned_fu_gcd = 0;
    double scale = (double)ppem / (double)upem;

    for (int g = 0; g < ng; g++) {
        /* FT_LOAD_NO_SCALE bypasses hinting and stem darkening, reading exact
         * raw outline coordinates in FUnits regardless of FT_Library settings. */
        if (FT_Load_Glyph(face, gids[g], FT_LOAD_NO_SCALE | FT_LOAD_NO_BITMAP))
            continue;
        if (face->glyph->format != FT_GLYPH_FORMAT_OUTLINE)
            continue;
        FT_Outline *o = &face->glyph->outline;
        if (o->n_points <= 0 || o->n_contours <= 0)
            continue;

        rep.glyphs_sampled++;

        /* Advance width alignment check (in device pixels at active ppem) */
        double adv_px = (double)face->glyph->metrics.horiAdvance * scale;
        double adv_err = fabs(adv_px - round(adv_px));
        if (adv_err > rep.max_adv_err_px)
            rep.max_adv_err_px = adv_err;
        if (adv_err <= PIXEL_TOL_PX)
            rep.advances_aligned++;

        int start = 0;
        for (int c = 0; c < o->n_contours; c++) {
            int end = o->contours[c];
            int cnt = end - start + 1;
            if (cnt <= 0) {
                start = end + 1;
                continue;
            }
            for (int i = 0; i < cnt; i++) {
                int idx = start + i;
                int nxt = start + ((i + 1) % cnt);
                FT_Pos x0 = o->points[idx].x;
                FT_Pos y0 = o->points[idx].y;
                FT_Pos x1 = o->points[nxt].x;
                FT_Pos y1 = o->points[nxt].y;
                int on0 = (o->tags[idx] & 1) != 0;
                int on1 = (o->tags[nxt] & 1) != 0;

                rep.total_points++;
                if (!on0)
                    rep.off_curve_points++;

                double x_px = (double)x0 * scale;
                double y_px = (double)y0 * scale;
                double ex = fabs(x_px - round(x_px));
                double ey = fabs(y_px - round(y_px));
                if (ex <= PIXEL_TOL_PX && ey <= PIXEL_TOL_PX)
                    rep.all_pts_aligned++;

                FT_Pos dx = x1 - x0;
                FT_Pos dy = y1 - y0;
                if (dx == 0 && dy == 0)
                    continue;

                rep.total_segments++;
                if (dx == 0 || dy == 0) {
                    rep.hv_segments++;
                    if (on0 && on1) {
                        rep.hv_oncurve_edges++;
                        double err = (dx == 0) ? ex : ey;
                        long coord_fu = (dx == 0) ? (long)x0 : (long)y0;
                        if (err > rep.max_hv_err_px)
                            rep.max_hv_err_px = err;
                        if (err <= PIXEL_TOL_PX) {
                            rep.hv_oncurve_aligned++;
                            if (coord_fu != 0)
                                aligned_fu_gcd = gcd_long(aligned_fu_gcd, coord_fu);
                        }
                    }
                } else {
                    rep.diag_segments++;
                }
            }
            start = end + 1;
        }
    }

    if (rep.hv_oncurve_edges > 0)
        rep.hv_aligned_ratio = (double)rep.hv_oncurve_aligned / (double)rep.hv_oncurve_edges;
    if (rep.total_points > 0)
        rep.all_pts_aligned_ratio = (double)rep.all_pts_aligned / (double)rep.total_points;

    /* Compute coarse design grid periodicity from aligned FUnit coordinates */
    if (aligned_fu_gcd > 0) {
        long step = gcd_long((long)upem, aligned_fu_gcd);
        rep.funit_grid_step = step;
        if (step > 0 && (upem % step) == 0) {
            int grid = (int)(upem / step);
            rep.design_grid_per_em = grid;
            if (grid >= 4 && grid <= MAX_DESIGN_GRID_PER_EM && (ppem % grid) == 0)
                rep.exact_period_match = 1;
        }
    }

    int all_advances_ok = (rep.glyphs_sampled >= MIN_GLYPHS_REQUIRED &&
                           rep.advances_aligned == rep.glyphs_sampled);

    /*
     * Tier 1: STRICT_GRID
     *   - 100% on-curve vertices (0 quadratic/cubic off-curve control points)
     *   - 100% horizontal/vertical segments (0 diagonal segments)
     *   - 100% vertices & advances on exact integer pixels (<= 1/64 px)
     *   - Coarse integer grid periodicity (design_grid_per_em <= 32, ppem % grid == 0)
     */
    if (ppem <= MAX_DETECTION_PPEM &&
        all_advances_ok &&
        rep.hv_oncurve_edges >= MIN_HV_EDGES_REQUIRED &&
        rep.off_curve_points == 0 &&
        rep.diag_segments == 0 &&
        rep.all_pts_aligned == rep.total_points &&
        rep.hv_oncurve_aligned == rep.hv_oncurve_edges &&
        rep.exact_period_match) {
        rep.cls = PIXEL_CLASS_STRICT_GRID;
    }
    /*
     * Tier 2: ALIGNED_STEMS (Unbroken-class pixel-aligned stem outlines)
     *   - >= 98.0% of all on-curve H/V stem edges within <= 1/64 px of integer pixels
     *   - 100% of sampled glyph advances within <= 1/64 px of integer pixels
     *   - Coarse integer grid periodicity (design_grid_per_em <= 32, ppem % grid == 0)
     */
    else if (ppem <= MAX_DETECTION_PPEM &&
             all_advances_ok &&
             rep.hv_oncurve_edges >= MIN_HV_EDGES_REQUIRED &&
             rep.hv_aligned_ratio >= MIN_HV_ALIGNED_RATIO &&
             rep.exact_period_match) {
        rep.cls = PIXEL_CLASS_ALIGNED_STEMS;
    }

    if (out_report)
        *out_report = rep;
    return rep.cls;
}

#ifdef PIXEL_ALIGNED_DETECTOR_MAIN

static void
apply_var_weight(FT_Library lib, FT_Face face, int wght)
{
    if (wght <= 0)
        return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) == 0 && mm) {
        FT_Fixed *coords = (FT_Fixed *)calloc(mm->num_axis, sizeof(FT_Fixed));
        if (coords) {
            for (FT_UInt a = 0; a < mm->num_axis; a++) {
                coords[a] = mm->axis[a].def;
                if (mm->axis[a].tag == FT_MAKE_TAG('w', 'g', 'h', 't'))
                    coords[a] = (FT_Fixed)wght << 16;
            }
            FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
            free(coords);
        }
        FT_Done_MM_Var(lib, mm);
    }
}

static int
sweep_face(FT_Library  lib,
           FILE       *csv,
           const char *group,
           const char *id,
           const char *path,
           int         face_idx,
           int         wght,
           int         pmin,
           int         pmax,
           int        *out_hits,
           double     *out_max_hv_ratio)
{
    FT_Face face = NULL;
    if (FT_New_Face(lib, path, face_idx, &face) != 0) {
        fprintf(stderr, "WARN: could not open %s (face %d)\n", path, face_idx);
        return -1;
    }
    apply_var_weight(lib, face, wght);

    int hits = 0;
    double best_ratio = 0.0;
    for (int ppem = pmin; ppem <= pmax; ppem++) {
        PixelAlignedReport rep;
        PixelAlignedClass cls = clearstem_detect_pixel_aligned(face, ppem, &rep);
        if (cls != PIXEL_CLASS_NONE)
            hits++;
        if (rep.hv_aligned_ratio > best_ratio)
            best_ratio = rep.hv_aligned_ratio;

        if (csv) {
            fprintf(csv,
                    "%s,%s,%d,%d,%s,%d,%d,%d,%d,%d,%d,%d,%.6f,%.6f,%.6f,%ld,%d,%d\n",
                    group, id, ppem, rep.upem, clearstem_pixel_class_name(cls),
                    rep.glyphs_sampled, rep.total_points, rep.off_curve_points,
                    rep.hv_oncurve_edges, rep.hv_oncurve_aligned,
                    rep.diag_segments, rep.advances_aligned,
                    rep.hv_aligned_ratio, rep.max_hv_err_px, rep.max_adv_err_px,
                    rep.funit_grid_step, rep.design_grid_per_em, rep.exact_period_match);
        }
    }

    FT_Done_Face(face);
    if (out_hits) *out_hits = hits;
    if (out_max_hv_ratio) *out_max_hv_ratio = best_ratio;
    return 0;
}

int
main(int argc, char **argv)
{
    const char *manifest_path =
        "/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem/"
        "research/font-corpus/results/manifest.tsv";
    const char *csv_path = "results/detector_corpus_sweep.csv";
    if (argc >= 2) csv_path = argv[1];
    if (argc >= 3) manifest_path = argv[2];

    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) {
        fprintf(stderr, "ERROR: FT_Init_FreeType failed\n");
        return 1;
    }

    FILE *csv = fopen(csv_path, "w");
    if (!csv) {
        fprintf(stderr, "ERROR: cannot open %s for writing\n", csv_path);
        FT_Done_FreeType(lib);
        return 1;
    }
    fprintf(csv,
            "group,face_id,ppem,upem,detected_class,glyphs_sampled,total_points,"
            "off_curve_points,hv_oncurve_edges,hv_oncurve_aligned,diag_segments,"
            "advances_aligned,hv_aligned_ratio,max_hv_err_px,max_adv_err_px,"
            "funit_grid_step,design_grid_per_em,exact_period_match\n");

    printf("=== 1. Pixel-Aligned Font Sweep (8..32 ppem) ===\n");
    struct { const char *group; const char *id; const char *path; } pixel_fonts[] = {
        {"synthetic", "SyntheticPixel6x10",       "fixtures/SyntheticPixel6x10.ttf"},
        {"synthetic", "SyntheticPixel12x20Retina","fixtures/SyntheticPixel12x20Retina.ttf"},
        {"unbroken",  "Unbroken-Regular",         ".fonts/UnbrokenFont/Unbroken-Regular.ttf"},
        {"unbroken",  "Unbroken-Bold",            ".fonts/UnbrokenFont/Unbroken-Bold.ttf"},
        {"unbroken",  "Unbroken-Italic",          ".fonts/UnbrokenFont/Unbroken-Italic.ttf"},
        {"unbroken",  "Unbroken-Retina-Regular",  ".fonts/UnbrokenFont/Unbroken-Retina-Regular.ttf"},
        {"unbroken",  "Unbroken-Retina-Bold",     ".fonts/UnbrokenFont/Unbroken-Retina-Bold.ttf"},
        {"unbroken",  "Unbroken-Retina-Italic",   ".fonts/UnbrokenFont/Unbroken-Retina-Italic.ttf"},
        {"unbroken",  "Unbroken12-Retina-Regular",".fonts/UnbrokenFont/Unbroken12-Retina-Regular.ttf"},
        {"unbroken",  "Unbroken12-Retina-Bold",   ".fonts/UnbrokenFont/Unbroken12-Retina-Bold.ttf"},
        {"unbroken",  "Unbroken12-Retina-Italic", ".fonts/UnbrokenFont/Unbroken12-Retina-Italic.ttf"},
    };
    for (size_t i = 0; i < sizeof(pixel_fonts) / sizeof(pixel_fonts[0]); i++) {
        FT_Face f = NULL;
        if (FT_New_Face(lib, pixel_fonts[i].path, 0, &f) != 0) {
            printf("  SKIP %-28s (not found)\n", pixel_fonts[i].id);
            continue;
        }
        FT_Done_Face(f);
        int hits = 0;
        double max_r = 0.0;
        sweep_face(lib, csv, pixel_fonts[i].group, pixel_fonts[i].id,
                   pixel_fonts[i].path, 0, 0, 8, 32, &hits, &max_r);

        /* Also print exact detected ppem list */
        FT_New_Face(lib, pixel_fonts[i].path, 0, &f);
        printf("  %-26s hits=%2d/25 max_hv=%.4f detected_ppems=[",
               pixel_fonts[i].id, hits, max_r);
        int first = 1;
        for (int p = 8; p <= 32; p++) {
            PixelAlignedReport r;
            PixelAlignedClass c = clearstem_detect_pixel_aligned(f, p, &r);
            if (c != PIXEL_CLASS_NONE) {
                printf("%s%d(%s)", first ? "" : ",", p,
                       c == PIXEL_CLASS_STRICT_GRID ? "GRID" : "STEM");
                first = 0;
            }
        }
        printf("]\n");
        FT_Done_Face(f);
    }

    printf("\n=== 2. 69-Face Normal Corpus False-Positive Sweep (8..32 ppem) ===\n");
    FILE *mfp = fopen(manifest_path, "r");
    if (!mfp) {
        fprintf(stderr, "ERROR: cannot open manifest %s\n", manifest_path);
        fclose(csv);
        FT_Done_FreeType(lib);
        return 1;
    }
    char line[1024];
    if (!fgets(line, sizeof(line), mfp)) {
        fclose(mfp);
        fclose(csv);
        FT_Done_FreeType(lib);
        return 1;
    }
    int corpus_faces = 0;
    int corpus_fp_faces = 0;
    int corpus_fp_tests = 0;
    double corpus_max_hv = 0.0;
    char corpus_max_id[128] = "";

    while (fgets(line, sizeof(line), mfp)) {
        char id[128], path[512];
        int fi = 0, wght = 0;
        if (sscanf(line, "%127[^\t]\t%511[^\t]\t%d\t%d", id, path, &fi, &wght) == 4) {
            int hits = 0;
            double max_r = 0.0;
            if (sweep_face(lib, csv, "corpus", id, path, fi, wght, 8, 32, &hits, &max_r) == 0) {
                corpus_faces++;
                if (hits > 0) {
                    corpus_fp_faces++;
                    corpus_fp_tests += hits;
                    printf("  FALSE POSITIVE: %s (%d hits)\n", id, hits);
                }
                if (max_r > corpus_max_hv) {
                    corpus_max_hv = max_r;
                    snprintf(corpus_max_id, sizeof(corpus_max_id), "%s", id);
                }
            }
        }
    }
    fclose(mfp);

    /* Extra system monospace stress tests (Liberation Mono & Noto Sans Mono) */
    struct { const char *id; const char *path; } extra_mono[] = {
        {"liberation_mono_reg", "/usr/share/fonts/liberation/LiberationMono-Regular.ttf"},
        {"noto_sans_mono_reg",  "/usr/share/fonts/noto/NotoSansMono-Regular.ttf"},
    };
    int extra_faces = 0, extra_fp = 0;
    for (size_t i = 0; i < sizeof(extra_mono) / sizeof(extra_mono[0]); i++) {
        int hits = 0;
        double max_r = 0.0;
        if (sweep_face(lib, csv, "extra-mono", extra_mono[i].id,
                       extra_mono[i].path, 0, 0, 8, 32, &hits, &max_r) == 0) {
            extra_faces++;
            extra_fp += hits;
            printf("  Extra mono %-22s hits=%d/25 max_hv=%.4f\n",
                   extra_mono[i].id, hits, max_r);
        }
    }

    fclose(csv);
    FT_Done_FreeType(lib);

    printf("\nSUMMARY:\n");
    printf("  Corpus faces swept: %d x 25 ppems = %d tests\n", corpus_faces, corpus_faces * 25);
    printf("  Corpus false positives: %d/%d faces (%d/%d tests)\n",
           corpus_fp_faces, corpus_faces, corpus_fp_tests, corpus_faces * 25);
    printf("  Corpus max H/V alignment ratio: %.4f (%s) vs >= 0.9800 threshold\n",
           corpus_max_hv, corpus_max_id);
    printf("  Extra mono faces swept: %d (false positives: %d)\n", extra_faces, extra_fp);
    printf("  CSV written to: %s\n", csv_path);

    return (corpus_fp_faces == 0 && extra_fp == 0) ? 0 : 2;
}

#endif /* PIXEL_ALIGNED_DETECTOR_MAIN */
