/*
 * pgoc_investigate.c — Focused experimental probes required before finalizing architecture:
 *   1. C2 Compositor Feasibility Audit:
 *      - C2_TRUE (actual-background exponent) vs C2_LUT (1D pre-blend SkMaskGamma-style)
 *        vs SkMaskGamma(1.8,0.25) vs C0_sRGB vs C1_Linear
 *      - Opaque solid colors, chromatic fringes, low-contrast mid-gray surfaces,
 *        transparent offscreen FBO -> backdrop compositing, and 2-glyph overlapping edges.
 *   2. Weak / Simpler Geometry + sRGB Sweep:
 *      - Can weaker PGOC (strength 0.15..0.60) or simpler Hydraulic + sRGB preserve
 *        PGOC+sRGB's contrast stability (PhCV) without +7.6%..+10.5% weight inflation?
 *   3. Geometric Counter Destruction vs Threshold-Dependent Optical Stroke Breakage:
 *      - Separately reports raw cov>=128 geometric hole loss vs post-composited BoW
 *        optical stroke-wall breakage across Stock, CoreText (with TRUE native CFF!),
 *        PR #13 macos, PGOC+sRGB, WeakPGOC+sRGB, PGOC+C2_LUT, PGOC+C2_TRUE, PGOC+Linear,
 *        and Hydraulic+C2_LUT across TT and CFF fonts (unseen 24 faces).
 */

#include "clearstem_baselines.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MULTIPLE_MASTERS_H
#include FT_FONT_FORMATS_H
#include <hb.h>
#include <hb-ft.h>

static double now_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec * 1e6 + ts.tv_nsec * 1e-3;
}

static void run_c2_compositor_audit(const CsContext *ctx, const char *out_csv) {
    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }
    fprintf(fp, "scenario,comp_mode,opaque_mean_dE,opaque_max_dE,transp_fbo_mean_dE,transp_fbo_max_dE,transp_vs_opaque_max_dE,overlap2_mean_dE,overlap2_vs_union_max_dE\n");

    struct { const char *name; CsRGB fg; double fg_a; CsRGB bg; } cases[] = {
        { "BoW_0_on_1",         {0.0,0.0,0.0}, 1.0, {1.0,1.0,1.0} },
        { "WoB_1_on_0",         {1.0,1.0,1.0}, 1.0, {0.0,0.0,0.0} },
        { "Black_on_MidGray50", {0.0,0.0,0.0}, 1.0, {0.5,0.5,0.5} },
        { "White_on_MidGray50", {1.0,1.0,1.0}, 1.0, {0.5,0.5,0.5} },
        { "DarkGray_on_Light",  {0.2,0.2,0.2}, 1.0, {0.9,0.9,0.9} },
        { "Red_on_Green",       {1.0,0.0,0.0}, 1.0, {0.0,1.0,0.0} },
        { "Blue_on_White",      {0.1,0.3,0.9}, 1.0, {1.0,1.0,1.0} },
        { "Amber_on_DarkUI",    {1.0,0.75,0.2},1.0, {0.1,0.1,0.12}},
        { "Semi50_BoW",         {0.0,0.0,0.0}, 0.5, {1.0,1.0,1.0} },
        { "Semi50_WoB",         {1.0,1.0,1.0}, 0.5, {0.0,0.0,0.0} },
    };
    const int nc = (int)(sizeof(cases) / sizeof(cases[0]));

    struct { const char *name; CsCompMode mode; } modes[] = {
        { "C0_sRGB",        CS_COMP_SRGB        },
        { "C1_Linear_GT",   CS_COMP_LINEAR      },
        { "SkMaskGamma",    CS_COMP_SKMASKGAMMA },
        { "C2_LUT_1D",      CS_COMP_C2_LUT      },
        { "C2_TRUE_BgDep",  CS_COMP_C2_TRUE     },
    };
    const int nm = (int)(sizeof(modes) / sizeof(modes[0]));

    printf("\n=== 1. C2 COMPOSITOR ARCHITECTURE AUDIT (Opaque vs Transparent FBO vs 2-Glyph Overlap) ===\n");
    printf("%-19s %-14s  OpqΔE(avg/max)  TrFBO_ΔE(avg/max)  Tr≠Opq_maxΔE  Ovlp2_avgΔE\n", "Scenario", "Mode");
    for (int ci = 0; ci < nc; ci++) {
        for (int mi = 0; mi < nm; mi++) {
            double s_op = 0, m_op = 0, s_tr = 0, m_tr = 0, m_diff = 0, s_ov = 0, m_ov_u = 0;
            int cnt = 0;
            for (int a = 1; a <= 254; a++) {
                CsRGB gt_op = cs_composite_opaque(ctx, CS_COMP_LINEAR, (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                CsRGB op    = cs_composite_opaque(ctx, modes[mi].mode, (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                CsRGB tr    = cs_composite_via_transparent(ctx, modes[mi].mode, (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);

                double d_op = cs_rgb_to_deltaE76(op, gt_op);
                double d_tr = cs_rgb_to_deltaE76(tr, gt_op);
                double d_to = cs_rgb_to_deltaE76(tr, op); /* Self-inconsistency when rendered via transparent layer! */

                s_op += d_op; if (d_op > m_op) m_op = d_op;
                s_tr += d_tr; if (d_tr > m_tr) m_tr = d_tr;
                if (d_to > m_diff) m_diff = d_to;

                /* Overlapping glyph edge: two adjacent glyphs each contributing coverage a */
                CsRGB gt_ov = cs_composite_overlap2(ctx, CS_COMP_LINEAR, (uint8_t)a, (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                CsRGB ov    = cs_composite_overlap2(ctx, modes[mi].mode, (uint8_t)a, (uint8_t)a, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                double d_ov = cs_rgb_to_deltaE76(ov, gt_ov);
                s_ov += d_ov;

                /* Porter-Duff union cov = 1 - (1-a)^2 vs 2-pass sequential draw */
                double af = a / 255.0;
                uint8_t u_cov = (uint8_t)llround((1.0 - (1.0 - af) * (1.0 - af)) * 255.0);
                CsRGB un = cs_composite_opaque(ctx, modes[mi].mode, u_cov, cases[ci].fg, cases[ci].fg_a, cases[ci].bg, 0);
                double d_un = cs_rgb_to_deltaE76(ov, un);
                if (d_un > m_ov_u) m_ov_u = d_un;
                cnt++;
            }
            fprintf(fp, "%s,%s,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f\n",
                    cases[ci].name, modes[mi].name,
                    s_op / cnt, m_op, s_tr / cnt, m_tr, m_diff, s_ov / cnt, m_ov_u);
            if (modes[mi].mode != CS_COMP_LINEAR) {
                printf("%-19s %-14s  %5.2f / %5.2f     %5.2f / %5.2f        %6.2f       %5.2f\n",
                       cases[ci].name, modes[mi].name,
                       s_op / cnt, m_op, s_tr / cnt, m_tr, m_diff, s_ov / cnt);
            }
        }
    }
    fclose(fp);
}

typedef struct {
    char id[64];
    char category[64];
    char script[32];
    char path[512];
    int  face_index;
    int  wght_override;
} ManifestFace;

static int load_manifest(const char *path, ManifestFace *out, int max_n) {
    FILE *fp = fopen(path, "r");
    if (!fp) { perror(path); return 0; }
    char line[1024];
    int n = 0;
    while (fgets(line, sizeof(line), fp) && n < max_n) {
        if (line[0] == '#' || line[0] == '\n') continue;
        if (strncmp(line, "id\t", 3) == 0 || strncmp(line, "face_id", 7) == 0) continue;
        ManifestFace *f = &out[n];
        memset(f, 0, sizeof(*f));
        char *p = line;
        char *toks[10] = {0};
        int nt = 0;
        while (p && nt < 10) {
            toks[nt++] = p;
            char *t = strchr(p, '\t');
            if (t) { *t = '\0'; p = t + 1; }
            else {
                char *nl = strpbrk(p, "\r\n");
                if (nl) *nl = '\0';
                break;
            }
        }
        if (nt < 6) continue;
        snprintf(f->id, sizeof(f->id), "%s", toks[0]);
        snprintf(f->path, sizeof(f->path), "%s", toks[1]);
        f->face_index = atoi(toks[2]);
        f->wght_override = atoi(toks[3]);
        snprintf(f->category, sizeof(f->category), "%s", toks[4]);
        snprintf(f->script, sizeof(f->script), "%s", toks[5]);
        n++;
    }
    fclose(fp);
    return n;
}

static const char *sample_for_script(const char *script) {
    if (strcmp(script, "arabic") == 0)   return "العربية جميلة 123";
    if (strcmp(script, "tamil") == 0)    return "தமிழ் எழுத்து 123";
    if (strcmp(script, "bengali") == 0)  return "বাংলা লিপি ১২৩";
    if (strcmp(script, "armenian") == 0) return "Հայերեն տառեր";
    if (strcmp(script, "georgian") == 0) return "ქართული დამწერლობა";
    if (strcmp(script, "thai") == 0)     return "ภาษาไทย ตัวอักษร";
    if (strcmp(script, "cjk") == 0)      return "日本語漢字永愛酬鬱";
    return "Hamburgefonstiv aeog80#";
}

static void apply_var_wght_local(FT_Face face, int wght) {
    if (!face || wght <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed coords[16];
    FT_UInt n = mm->num_axis < 16 ? mm->num_axis : 16;
    for (FT_UInt i = 0; i < n; i++) {
        coords[i] = mm->axis[i].def;
        if (mm->axis[i].tag == FT_MAKE_TAG('w','g','h','t')) {
            FT_Fixed v = (FT_Fixed)wght << 16;
            if (v < mm->axis[i].minimum) v = mm->axis[i].minimum;
            if (v > mm->axis[i].maximum) v = mm->axis[i].maximum;
            coords[i] = v;
        }
    }
    FT_Set_Var_Design_Coordinates(face, n, coords);
    FT_Done_MM_Var(face->glyph->library, mm);
}

static double measure_gt_area_unit(FT_Face face, FT_UInt gid, PgocScratch *sc) {
    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_BITMAP | FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_SCALE) != 0)
        return 0.0;
    const FT_Outline *src = &face->glyph->outline;
    if (src->n_points <= 0 || src->n_contours <= 0) return 0.0;
    /* Shoelace on 64-unit scaled outline */
    double inv_upem = 1.0 / (double)face->units_per_EM;
    /* Use PGOC flatten at 100 ppem to get accurate curve area */
    static FT_Vector      pts[PGOC_MAX_FLAT_PTS];
    static unsigned char  tags[PGOC_MAX_FLAT_PTS];
    static unsigned short cont[PGOC_MAX_CONTOURS];
    if (src->n_points > PGOC_MAX_FLAT_PTS || src->n_contours > PGOC_MAX_CONTOURS) return 0.0;
    FT_Outline o = *src;
    o.points = pts; o.tags = tags; o.contours = cont;
    double scale = 100.0 * 64.0 * inv_upem;
    for (int i = 0; i < src->n_points; i++) {
        pts[i].x = (FT_Pos)llround(src->points[i].x * scale);
        pts[i].y = (FT_Pos)llround(src->points[i].y * scale);
        tags[i]  = src->tags[i];
    }
    memcpy(cont, src->contours, (size_t)src->n_contours * sizeof(short));
    (void)sc;
    /* Analytic rasterization at 100 ppem gives exact coverage sum / 10000 */
    FT_BBox b;
    FT_Outline_Get_CBox(&o, &b);
    int x0 = (int)floor(b.xMin / 64.0) - 2, y0 = (int)floor(b.yMin / 64.0) - 2;
    int x1 = (int)ceil(b.xMax / 64.0) + 2,  y1 = (int)ceil(b.yMax / 64.0) + 2;
    int w = x1 - x0, h = y1 - y0;
    if (w <= 0 || h <= 0 || w > 300 || h > 300) return 0.0;
    FT_Outline_Translate(&o, -(FT_Pos)x0 * 64, -(FT_Pos)y0 * 64);
    static uint8_t buf[300 * 300];
    memset(buf, 0, (size_t)(w * h));
    FT_Bitmap bmp = { (unsigned)h, (unsigned)w, w, buf, 256, FT_PIXEL_MODE_GRAY, 0, NULL };
    FT_Raster_Params rp = { &bmp, NULL, FT_RASTER_FLAG_AA, NULL, NULL, NULL, NULL, NULL, {0,0,0,0} };
    if (FT_Outline_Render(face->glyph->library, &o, &rp) != 0) return 0.0;
    double sum = 0.0;
    for (int i = 0; i < w * h; i++) sum += buf[i] / 255.0;
    return sum / 10000.0;
}

static void measure_image(const CsContext *ctx, const CsGlyphMask *m, CsCompMode comp,
                          CsRGB fg, CsRGB bg, int bypass,
                          double *out_ink, double *out_peak, double *out_shh) {
    int w = m->width, h = m->height;
    double bgL = cs_linear_to_Lstar01(cs_srgb_to_linear(bg.r));
    double fgL = cs_linear_to_Lstar01(cs_srgb_to_linear(fg.r));
    double span = fabs(bgL - fgL); if (span < 1e-6) span = 1.0;
    static double L[256 * 256];
    double sum = 0.0, peak = 0.0;
    for (int i = 0; i < w * h; i++) {
        CsRGB y = cs_composite_opaque(ctx, comp, m->cov[i], fg, 1.0, bg, bypass);
        double lv = cs_linear_to_Lstar01(cs_srgb_to_linear(y.r));
        L[i] = lv;
        double d = fabs(bgL - lv) / span;
        sum += d;
        if (d > peak) peak = d;
    }
    double shh_sum = 0.0; int shh_n = 0;
    for (int r = 1; r < h - 1; r++) {
        for (int c = 1; c < w - 1; c++) {
            double gy = fabs(L[(r + 1) * w + c] - L[(r - 1) * w + c]) / (2.0 * span);
            if (gy > 0.15) { shh_sum += gy; shh_n++; }
        }
    }
    *out_ink  = sum;
    *out_peak = peak;
    *out_shh  = shh_n ? (shh_sum / shh_n) : 0.0;
}

typedef struct {
    const char *name;
    CsPipeline  pipe;
} NamedPipe;

static void run_corpus_probes(CsContext *ctx, const char *manifest_tsv, const char *out_csv) {
    ManifestFace faces[64];
    int nf = load_manifest(manifest_tsv, faces, 64);
    if (nf == 0) return;

    const NamedPipe pipes[] = {
        { "Stock_sRGB",          { CS_HINT_NONE,   CS_GEOM_STOCK,     CS_COMP_SRGB,        0.00, 1.80, 0.16, 0 } },
        { "Stock_Slight_sRGB",   { CS_HINT_SLIGHT, CS_GEOM_STOCK,     CS_COMP_SRGB,        0.00, 1.80, 0.16, 0 } },
        { "CoreText_ProdParity", { CS_HINT_NONE,   CS_GEOM_CORETEXT,  CS_COMP_SKMASKGAMMA, 1.00, 1.80, 0.16, 0 } },
        { "macOS_PR13_Encoded",  { CS_HINT_NONE,   CS_GEOM_MACOS13,   CS_COMP_SRGB,        1.00, 1.80, 0.16, 0 } },
        /* Weak / subtle PGOC + sRGB sweep (Item: preserve contrast stability without excessive weight) */
        { "PGOC_0.20_sRGB",      { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_SRGB,        0.20, 1.80, 0.16, 0 } },
        { "PGOC_0.35_sRGB",      { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_SRGB,        0.35, 1.80, 0.16, 0 } },
        { "PGOC_0.50_sRGB",      { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_SRGB,        0.50, 1.80, 0.16, 0 } },
        { "PGOC_1.00_sRGB",      { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_SRGB,        1.00, 1.80, 0.16, 0 } },
        { "Hyd_0.35_sRGB",       { CS_HINT_NONE,   CS_GEOM_HYDRAULIC, CS_COMP_SRGB,        0.35, 1.80, 0.16, 0 } },
        /* Full PGOC & Hydraulic across C2_LUT (cacheable 1D), C2_TRUE (bg-dep), SkMaskGamma, Linear */
        { "PGOC_1.00_C2_LUT",    { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_C2_LUT,      1.00, 1.80, 0.16, 0 } },
        { "PGOC_1.00_C2_TRUE",   { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_C2_TRUE,     1.00, 1.80, 0.16, 0 } },
        { "Hyd_1.00_C2_LUT",     { CS_HINT_NONE,   CS_GEOM_HYDRAULIC, CS_COMP_C2_LUT,      1.00, 1.80, 0.16, 0 } },
        { "PGOC_1.00_Linear",    { CS_HINT_NONE,   CS_GEOM_PGOC,      CS_COMP_LINEAR,      1.00, 1.80, 0.16, 0 } },
    };
    const int np = (int)(sizeof(pipes) / sizeof(pipes[0]));
    const double sizes[] = { 10, 12, 14, 16, 20, 24, 28, 32 };
    const int nsz = 8;

    FILE *fp = fopen(out_csv, "w");
    if (!fp) { perror(out_csv); return; }
    fprintf(fp, "face_id,format,category,ppem,config,dx_px,phase_cv_pct,ink_vs_gt,wob_bow,shh,"
                "ref_geom_holes,cand_geom_holes,geom_destroyed_pct,cand_opt_holes,opt_wall_broken_pct,total_opt_loss_pct\n");

    double acc_dx[32] = {0}, acc_cv[32] = {0}, acc_ink[32] = {0}, acc_wob[32] = {0}, acc_shh[32] = {0};
    double acc_cv_sm[32] = {0}, acc_ink_sm[32] = {0};
    int acc_n[32] = {0}, acc_n_sm[32] = {0};
    long tot_ref_gh[32] = {0}, tot_geom_dest[32] = {0}, tot_opt_brk[32] = {0}, tot_opt_loss[32] = {0};
    /* Track CFF-only vs TT-only for CoreText production parity verification */
    double cff_ink[32] = {0}, cff_dx[32] = {0}, tt_ink[32] = {0}, tt_dx[32] = {0};
    int cff_n[32] = {0}, tt_n[32] = {0};

    double t0 = now_us();
    static CsGlyphMask m0, m;

    for (int fi = 0; fi < nf; fi++) {
        FT_Face cf = NULL, cff_f = NULL;
        if (FT_New_Face(ctx->lib_clean, faces[fi].path, faces[fi].face_index, &cf) != 0) continue;
        apply_var_wght_local(cf, faces[fi].wght_override);
        const char *fmt = FT_Get_Font_Format(cf);
        int is_cff = (fmt && (strcmp(fmt, "CFF") == 0 || strcmp(fmt, "Type 1") == 0));
        if (is_cff) {
            if (FT_New_Face(ctx->lib_cff_coretext, faces[fi].path, faces[fi].face_index, &cff_f) == 0)
                apply_var_wght_local(cff_f, faces[fi].wght_override);
        }

        FT_Set_Pixel_Sizes(cf, 0, 16);
        hb_font_t *hbf = hb_ft_font_create_referenced(cf);
        hb_buffer_t *buf = hb_buffer_create();
        const char *txt = sample_for_script(faces[fi].script);
        hb_buffer_add_utf8(buf, txt, -1, 0, -1);
        hb_buffer_guess_segment_properties(buf);
        hb_shape(hbf, buf, NULL, 0);
        unsigned int ns = 0;
        hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &ns);
        FT_UInt gids[20]; int ng = 0;
        for (unsigned int k = 0; k < ns && ng < 16; k++) {
            FT_UInt g = infos[k].codepoint; if (!g) continue;
            int dup = 0; for (int d = 0; d < ng; d++) if (gids[d] == g) dup = 1;
            if (dup) continue;
            if (FT_Load_Glyph(cf, g, FT_LOAD_NO_BITMAP|FT_LOAD_NO_HINTING|FT_LOAD_NO_AUTOHINT|FT_LOAD_NO_SCALE) == 0 &&
                cf->glyph->format == FT_GLYPH_FORMAT_OUTLINE && cf->glyph->outline.n_contours > 0)
                gids[ng++] = g;
        }
        hb_buffer_destroy(buf); hb_font_destroy(hbf);
        if (ng == 0) { if (cff_f) FT_Done_Face(cff_f); FT_Done_Face(cf); continue; }

        double gt_unit[20];
        for (int gi = 0; gi < ng; gi++) gt_unit[gi] = measure_gt_area_unit(cf, gids[gi], &ctx->pgoc_sc);

        for (int si = 0; si < nsz; si++) {
            double ppem = sizes[si];
            int px_byp = pgoc_detect_face_pixel_grid(cf, ppem, &ctx->pgoc_sc, NULL);

            /* Reference raw geometric hole count from Stock unhinted */
            int ref_gh[20] = {0};
            for (int gi = 0; gi < ng; gi++) {
                if (cs_rasterize_glyph(ctx, faces[fi].path, faces[fi].face_index, faces[fi].wght_override,
                                       cf, NULL, gids[gi], ppem, 0.0, &pipes[0].pipe,
                                       (CsRGB){0,0,0}, px_byp, &m0, NULL) == 0) {
                    CsCounterSplit cs;
                    cs_measure_counters_split(ctx, &m0, CS_COMP_SRGB, px_byp, &cs);
                    ref_gh[gi] = cs.geom_holes;
                }
            }

            for (int pi = 0; pi < np; pi++) {
                double s_dx = 0, s_cv = 0, s_bow = 0, s_wob = 0, s_gt = 0, s_shh = 0;
                int r_gh = 0, c_gh = 0, g_dest = 0, c_oh = 0, o_brk = 0, o_loss = 0;

                for (int gi = 0; gi < ng; gi++) {
                    double peaks[4], g_bow = 0, g_shh = 0, g_dx = 0;
                    for (int ph = 0; ph < 4; ph++) {
                        PgocResult pr = {0};
                        if (cs_rasterize_glyph(ctx, faces[fi].path, faces[fi].face_index, faces[fi].wght_override,
                                               cf, cff_f, gids[gi], ppem, ph * 0.25, &pipes[pi].pipe,
                                               (CsRGB){0,0,0}, px_byp, &m, &pr) != 0) {
                            peaks[ph] = 0; continue;
                        }
                        if (ph == 0) {
                            g_dx = pr.dx_px;
                            CsCounterSplit cs;
                            cs_measure_counters_split(ctx, &m, pipes[pi].pipe.comp, px_byp, &cs);
                            r_gh += ref_gh[gi];
                            c_gh += cs.geom_holes;
                            int gd = (ref_gh[gi] > cs.geom_holes) ? (ref_gh[gi] - cs.geom_holes) : 0;
                            g_dest += gd;
                            c_oh += cs.opt_holes;
                            /* Split cleanly so GeomDest + OptWallBrk = TotLoss (for holes that existed in ref):
                             *   surviving_ref = min(ref_gh, cs.geom_holes)
                             *   opt_surviving = min(surviving_ref, cs.opt_holes)
                             *   opt_wall_broken = surviving_ref - opt_surviving */
                            int surv_geom = (cs.geom_holes < ref_gh[gi]) ? cs.geom_holes : ref_gh[gi];
                            int surv_opt  = (cs.opt_holes < surv_geom) ? cs.opt_holes : surv_geom;
                            int ob = surv_geom - surv_opt;
                            o_brk += ob;
                            o_loss += (ref_gh[gi] - surv_opt);
                        }
                        double ink, pk, sh;
                        measure_image(ctx, &m, pipes[pi].pipe.comp, (CsRGB){0,0,0}, (CsRGB){1,1,1}, px_byp, &ink, &pk, &sh);
                        peaks[ph] = pk; g_bow += ink; g_shh += sh;
                    }
                    double mp = 0.25 * (peaks[0] + peaks[1] + peaks[2] + peaks[3]);
                    double vp = 0; for (int ph = 0; ph < 4; ph++) vp += (peaks[ph] - mp) * (peaks[ph] - mp);
                    double cv = (mp > 1e-6) ? (100.0 * sqrt(vp * 0.25) / mp) : 0.0;
                    g_bow *= 0.25; g_shh *= 0.25;

                    /* WoB at 2 phases */
                    double g_wob = 0;
                    for (int ph = 0; ph < 2; ph++) {
                        if (cs_rasterize_glyph(ctx, faces[fi].path, faces[fi].face_index, faces[fi].wght_override,
                                               cf, cff_f, gids[gi], ppem, ph * 0.5, &pipes[pi].pipe,
                                               (CsRGB){1,1,1}, px_byp, &m, NULL) == 0) {
                            double ink, pk, sh;
                            measure_image(ctx, &m, pipes[pi].pipe.comp, (CsRGB){1,1,1}, (CsRGB){0,0,0}, px_byp, &ink, &pk, &sh);
                            g_wob += ink;
                        }
                    }
                    g_wob *= 0.5;
                    s_dx += g_dx; s_cv += cv; s_bow += g_bow; s_wob += g_wob;
                    s_gt += gt_unit[gi] * ppem * ppem; s_shh += g_shh;
                }

                double inv_ng = 1.0 / (double)ng;
                double dx_m  = s_dx * inv_ng;
                double cv_m  = s_cv * inv_ng;
                double ink_r = (s_gt > 1e-6) ? (s_bow / s_gt) : 0.0;
                double wob_r = (s_bow > 1e-6) ? (s_wob / s_bow) : 0.0;
                double shh_m = s_shh * inv_ng;
                double gd_p  = r_gh ? (100.0 * g_dest / r_gh) : 0.0;
                double ob_p  = r_gh ? (100.0 * o_brk / r_gh) : 0.0;
                double tl_p  = r_gh ? (100.0 * o_loss / r_gh) : 0.0;

                fprintf(fp, "%s,%s,%s,%.0f,%s,%.4f,%.3f,%.4f,%.4f,%.4f,%d,%d,%.2f,%d,%.2f,%.2f\n",
                        faces[fi].id, is_cff ? "CFF" : "TT", faces[fi].category, ppem, pipes[pi].name,
                        dx_m, cv_m, ink_r, wob_r, shh_m, r_gh, c_gh, gd_p, c_oh, ob_p, tl_p);

                acc_dx[pi] += dx_m; acc_cv[pi] += cv_m; acc_ink[pi] += ink_r;
                acc_wob[pi] += wob_r; acc_shh[pi] += shh_m; acc_n[pi]++;
                if (ppem <= 16.0) { acc_cv_sm[pi] += cv_m; acc_ink_sm[pi] += ink_r; acc_n_sm[pi]++; }
                tot_ref_gh[pi] += r_gh; tot_geom_dest[pi] += g_dest;
                tot_opt_brk[pi] += o_brk; tot_opt_loss[pi] += o_loss;
                if (is_cff) { cff_ink[pi] += ink_r; cff_dx[pi] += dx_m; cff_n[pi]++; }
                else        { tt_ink[pi]  += ink_r; tt_dx[pi]  += dx_m; tt_n[pi]++; }
            }
        }
        if (cff_f) FT_Done_Face(cff_f);
        FT_Done_Face(cf);
    }
    fclose(fp);

    printf("\n=== 2 & 3. UNSEEN 24-FACE PROBE: WEAK PGOC+sRGB, C2_LUT vs C2_TRUE, & SPLIT COUNTER LOSS (%.1fs) ===\n",
           (now_us() - t0) / 1e6);
    printf("%-20s  dx_px   PhCV   PhCV10-16  Ink/GT  Ink10-16  WoB/BoW   ShH   GeomDest%%  OptWallBrk%%  TotLoss%%\n", "Config");
    for (int pi = 0; pi < np; pi++) {
        double n = acc_n[pi] ? (double)acc_n[pi] : 1.0;
        double ns = acc_n_sm[pi] ? (double)acc_n_sm[pi] : 1.0;
        double rh = tot_ref_gh[pi] ? (double)tot_ref_gh[pi] : 1.0;
        printf("%-20s  %5.3f  %5.2f%%    %5.2f%%    %5.3f    %5.3f    %5.3f   %5.3f    %5.2f%%      %5.2f%%      %5.2f%%\n",
               pipes[pi].name,
               acc_dx[pi] / n, acc_cv[pi] / n, acc_cv_sm[pi] / ns,
               acc_ink[pi] / n, acc_ink_sm[pi] / ns,
               acc_wob[pi] / n, acc_shh[pi] / n,
               100.0 * tot_geom_dest[pi] / rh,
               100.0 * tot_opt_brk[pi] / rh,
               100.0 * tot_opt_loss[pi] / rh);
    }

    printf("\n--- CFF (%d face-sizes) vs TrueType (%d face-sizes) Breakdown (Production CFF Parity) ---\n",
           cff_n[0], tt_n[0]);
    for (int pi = 0; pi < np; pi++) {
        if (pi == 0 || pi == 2 || pi == 3 || pi == 5 || pi == 9 || pi == 11) {
            printf("  %-20s  CFF: dx=%.3f Ink/GT=%.3f  |  TT: dx=%.3f Ink/GT=%.3f\n",
                   pipes[pi].name,
                   cff_n[pi] ? cff_dx[pi] / cff_n[pi] : 0.0,
                   cff_n[pi] ? cff_ink[pi] / cff_n[pi] : 0.0,
                   tt_n[pi] ? tt_dx[pi] / tt_n[pi] : 0.0,
                   tt_n[pi] ? tt_ink[pi] / tt_n[pi] : 0.0);
        }
    }
}

int main(int argc, char **argv) {
    const char *manifest = (argc > 1) ? argv[1] : "unseen_audit_manifest.tsv";
    const char *out_dir  = (argc > 2) ? argv[2] : "results";
    CsContext ctx;
    if (cs_context_init(&ctx) != 0) {
        fprintf(stderr, "Failed to initialize CsContext\n");
        return 1;
    }
    char c2_csv[512], probe_csv[512];
    snprintf(c2_csv, sizeof(c2_csv), "%s/c2_compositor_feasibility.csv", out_dir);
    snprintf(probe_csv, sizeof(probe_csv), "%s/pgoc_experimental_probes.csv", out_dir);

    run_c2_compositor_audit(&ctx, c2_csv);
    run_corpus_probes(&ctx, manifest, probe_csv);

    cs_context_fini(&ctx);
    return 0;
}
