/*
 * Live Pango 1.58.2 + Cairo 1.18.6 + GTK4 4.24.1 Positioning & Quantization Probe
 *
 * Uses exact corpus font InterVariable.ttf (loaded via custom FcConfig) to measure:
 *   1. Pairwise kerning & 520-char paragraph advance drift under:
 *        - pango_gtk4_manual_default  (HINT_METRICS_ON, round=TRUE, HINT_STYLE_SLIGHT)
 *        - pango_gtk4_auto_default    (HINT_METRICS_OFF, round=FALSE, HINT_STYLE_SLIGHT)
 *        - pango_clearstem_hintnone   (HINT_METRICS_OFF, round=FALSE, HINT_STYLE_NONE)
 *        - pango_lcd_subpixel_auto    (HINT_METRICS_OFF, round=FALSE, HINT_STYLE_NONE, SUBPIXEL)
 *   2. Scaling invariance across 100%, 125%, 133%, 150%, 175%, 200%
 *   3. Rendered pixel centroids across dx = k/16 (k=0..15) for:
 *        - Cairo OPERATOR_OVER (normal text path)
 *        - Cairo OPERATOR_SOURCE (GSK Clearstem atlas path -> exposes upstream Cairo 1.18.6 extent clip bug!)
 *        - Cairo OPERATOR_OVER on overlapping kerned "AV" (exposes same Cairo 1.18.6 clip bug on normal OVER!)
 *        - GTK4 GskTextNode rendered via GskCairoRenderer
 */

#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>

#include <fontconfig/fontconfig.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include <hb.h>
#include <hb-ft.h>
#include <hb-ot.h>
#include <cairo/cairo.h>
#include <pango/pangocairo.h>
#include <pango/pangofc-fontmap.h>
#include <gtk/gtk.h>

static const char *INTER_PATH = "/usr/share/fonts/inter/InterVariable.ttf";
static const char *LATIN_PARAGRAPH =
    "Typography in modern desktop environments depends on two distinct stages: "
    "OpenType shaping and glyph rasterization. When a layout engine prematurely rounds "
    "each glyph advance to an integer pixel boundary, subtle kerning pairs such as AV, "
    "To, Wa, Ty, LT, Ve, Yo, P., and F, collapse into coarse staircase steps. Across a "
    "full line of ordinary prose, individual rounding residuals accumulate into visible "
    "word-spacing jitter, uneven rhythm around narrow characters like i, l, r, t, and f, "
    "and unexpected line-break reflows whenever display scaling changes from 100% to 125%, "
    "133%, 150%, 175%, or 200%.";

static const char *KERN_PAIRS[] = { "AV", "To", "Wa", "Ty", "LT", "Ve", "Yo", "P.", "F,", "Te", "Va", "We" };
static const int NUM_PAIRS = 12;

static double design_advance(FT_Face face, const char *text, double ppem) {
    hb_font_t *hf = hb_ft_font_create_referenced(face);
    hb_ot_font_set_funcs(hf);
    int upem = (int)face->units_per_EM;
    hb_font_set_scale(hf, upem, upem);
    hb_variation_t var = { HB_TAG('w','g','h','t'), 400.0f };
    hb_font_set_variations(hf, &var, 1);

    hb_buffer_t *buf = hb_buffer_create();
    hb_buffer_add_utf8(buf, text, -1, 0, -1);
    hb_buffer_guess_segment_properties(buf);
    hb_shape(hf, buf, NULL, 0);

    unsigned int n = 0;
    hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &n);
    double sum = 0.0;
    for (unsigned int i = 0; i < n; i++) sum += pos[i].x_advance;
    hb_buffer_destroy(buf);
    hb_font_destroy(hf);
    return sum * (ppem / (double)upem);
}

static PangoContext *make_pango_ctx(PangoFontMap *fm, cairo_hint_metrics_t hm,
                                    cairo_hint_style_t hs, cairo_antialias_t aa,
                                    gboolean round_pos) {
    PangoContext *ctx = pango_font_map_create_context(fm);
    cairo_font_options_t *opts = cairo_font_options_create();
    cairo_font_options_set_antialias(opts, aa);
    cairo_font_options_set_hint_style(opts, hs);
    cairo_font_options_set_hint_metrics(opts, hm);
    if (aa == CAIRO_ANTIALIAS_SUBPIXEL)
        cairo_font_options_set_subpixel_order(opts, CAIRO_SUBPIXEL_ORDER_RGB);
    pango_cairo_context_set_font_options(ctx, opts);
    pango_context_set_round_glyph_positions(ctx, round_pos);
    cairo_font_options_destroy(opts);
    return ctx;
}

static double pango_text_advance_scaled(PangoContext *ctx, double logical_px, double scale,
                                        const char *text, int *out_lines, double wrap_logical_px) {
    /* True GTK4 HiDPI scaling: logical size = logical_px (preserving opsz=14),
       device scale = scale via pango_cairo_context_set_resolution(72 * scale) */
    pango_cairo_context_set_resolution(ctx, 72.0 * scale);
    PangoLayout *layout = pango_layout_new(ctx);
    PangoFontDescription *desc = pango_font_description_new();
    pango_font_description_set_family(desc, "Inter Variable");
    pango_font_description_set_weight(desc, PANGO_WEIGHT_NORMAL);
    pango_font_description_set_size(desc, (int)llround(logical_px * PANGO_SCALE));
    pango_layout_set_font_description(layout, desc);
    if (wrap_logical_px > 0.0)
        pango_layout_set_width(layout, (int)llround(wrap_logical_px * scale * PANGO_SCALE));
    pango_layout_set_text(layout, text, -1);

    PangoRectangle logical;
    pango_layout_get_extents(layout, NULL, &logical);
    if (out_lines) *out_lines = pango_layout_get_line_count(layout);

    pango_font_description_free(desc);
    g_object_unref(layout);
    return (logical.width / (double)PANGO_SCALE) / scale;
}

static void measure_surface(cairo_surface_t *s, double *out_sum, double *out_xcom, int *out_minx, int *out_maxx, uint32_t *out_hash) {
    cairo_surface_flush(s);
    int w = cairo_image_surface_get_width(s);
    int h = cairo_image_surface_get_height(s);
    int stride = cairo_image_surface_get_stride(s);
    const unsigned char *data = cairo_image_surface_get_data(s);
    double sum = 0.0, sx = 0.0;
    int minx = 9999, maxx = -1;
    uint32_t hash = 2166136261u;
    for (int y = 0; y < h; y++) {
        const uint32_t *row = (const uint32_t *)(data + y * stride);
        for (int x = 0; x < w; x++) {
            unsigned char a = (row[x] >> 24) & 0xff;
            hash = (hash ^ a) * 16777619u;
            if (a) {
                if (x < minx) minx = x;
                if (x > maxx) maxx = x;
                sum += a / 255.0;
                sx += (x + 0.5) * (a / 255.0);
            }
        }
    }
    *out_sum = sum;
    *out_xcom = sum > 0 ? sx / sum : -1.0;
    *out_minx = minx;
    *out_maxx = maxx;
    *out_hash = hash;
}

int main(int argc, char **argv) {
    const char *out_csv = "results/live_pango_gtk4_probe.csv";
    const char *clip_csv = "results/cairo_extent_clip_bug.csv";
    if (argc > 1) out_csv = argv[1];
    if (argc > 2) clip_csv = argv[2];

    /* Isolate Fontconfig to ONLY InterVariable.ttf so Pango uses the exact corpus font binary */
    FcConfig *fc = FcConfigCreate();
    FcConfigAppFontAddFile(fc, (const FcChar8 *)INTER_PATH);
    PangoFontMap *fm = pango_cairo_font_map_new_for_font_type(CAIRO_FONT_TYPE_FT);
    pango_fc_font_map_set_config(PANGO_FC_FONT_MAP(fm), fc);

    FT_Library ftlib;
    FT_Face ftface;
    FT_Init_FreeType(&ftlib);
    FT_New_Face(ftlib, INTER_PATH, 0, &ftface);

    struct {
        const char *name;
        cairo_hint_metrics_t hm;
        cairo_hint_style_t hs;
        cairo_antialias_t aa;
        gboolean round_pos;
    } modes[] = {
        { "pango_gtk4_manual_default", CAIRO_HINT_METRICS_ON,  CAIRO_HINT_STYLE_SLIGHT, CAIRO_ANTIALIAS_GRAY,     TRUE  },
        { "pango_gtk4_auto_default",   CAIRO_HINT_METRICS_OFF, CAIRO_HINT_STYLE_SLIGHT, CAIRO_ANTIALIAS_GRAY,     FALSE },
        { "pango_clearstem_hintnone",  CAIRO_HINT_METRICS_OFF, CAIRO_HINT_STYLE_NONE,   CAIRO_ANTIALIAS_GRAY,     FALSE },
        { "pango_lcd_subpixel_auto",   CAIRO_HINT_METRICS_OFF, CAIRO_HINT_STYLE_NONE,   CAIRO_ANTIALIAS_SUBPIXEL, FALSE }
    };

    FILE *fp = fopen(out_csv, "w");
    fprintf(fp, "stack,mode,metric_type,logical_px,scale,device_ppem,design_val,measured_val,abs_err,rel_err_pct,lines,extra\n");

    const double scales[] = { 1.0, 1.25, 4.0/3.0, 1.5, 1.75, 2.0 };
    const double lpx = 14.0;

    for (int mi = 0; mi < 4; mi++) {
        PangoContext *ctx = make_pango_ctx(fm, modes[mi].hm, modes[mi].hs, modes[mi].aa, modes[mi].round_pos);

        /* Pairwise kerning at 14px (1x) */
        double pair_err_sum = 0.0, pair_err_max = 0.0;
        for (int p = 0; p < NUM_PAIRS; p++) {
            double d = design_advance(ftface, KERN_PAIRS[p], 14.0);
            double m = pango_text_advance_scaled(ctx, 14.0, 1.0, KERN_PAIRS[p], NULL, 0.0);
            double e = fabs(m - d);
            pair_err_sum += e;
            if (e > pair_err_max) pair_err_max = e;
            fprintf(fp, "pango_cairo,%s,pair_%s,14.0,1.0000,14.000,%.4f,%.4f,%.4f,%.3f,1,\n",
                    modes[mi].name, KERN_PAIRS[p], d, m, e, d > 0 ? e / d * 100.0 : 0.0);
        }

        /* Paragraph advance & scaling invariance across 100%..200% */
        double d_para_14 = design_advance(ftface, LATIN_PARAGRAPH, 14.0);
        for (int si = 0; si < 6; si++) {
            double sc = scales[si];
            double ppem = lpx * sc;
            int lines = 0;
            double m_para = pango_text_advance_scaled(ctx, lpx, sc, LATIN_PARAGRAPH, NULL, 0.0);
            pango_text_advance_scaled(ctx, lpx, sc, LATIN_PARAGRAPH, &lines, 420.0);
            double err = fabs(m_para - d_para_14);
            fprintf(fp, "pango_cairo,%s,paragraph_logical_w,%.1f,%.4f,%.3f,%.3f,%.3f,%.3f,%.4f,%d,wrap420\n",
                    modes[mi].name, lpx, sc, ppem, d_para_14, m_para, err, err / d_para_14 * 100.0, lines);
        }
        pango_cairo_context_set_resolution(ctx, 72.0);

        /* Rendered pixel centroid across dx = k/16 under CAIRO_OPERATOR_OVER */
        PangoLayout *ly = pango_layout_new(ctx);
        PangoFontDescription *desc = pango_font_description_new();
        pango_font_description_set_family(desc, "Inter Variable");
        pango_font_description_set_weight(desc, PANGO_WEIGHT_NORMAL);
        pango_font_description_set_absolute_size(desc, 14.0 * PANGO_SCALE);
        pango_layout_set_font_description(ly, desc);
        pango_layout_set_text(ly, "H", -1);
        PangoLayoutLine *line = pango_layout_get_line_readonly(ly, 0);
        PangoGlyphItem *run = (PangoGlyphItem *)line->runs->data;
        PangoFont *pfont = run->item->analysis.font;
        PangoGlyph glyph = run->glyphs->glyphs[0].glyph;

        double x0 = 0.0, max_ce = 0.0, sum_ce2 = 0.0;
        uint32_t hashes[16];
        int distinct = 0;
        for (int k = 0; k < 16; k++) {
            double dx = k / 16.0;
            cairo_surface_t *s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32);
            cairo_t *cr = cairo_create(s);
            cairo_set_operator(cr, CAIRO_OPERATOR_OVER);
            cairo_set_source_rgba(cr, 0, 0, 0, 1);
            cairo_move_to(cr, 8.0 + dx, 20.0);
            PangoGlyphInfo gi = { .glyph = glyph, .geometry = { 0, 0, 0 } };
            PangoGlyphString gs = { .num_glyphs = 1, .glyphs = &gi };
            pango_cairo_show_glyph_string(cr, pfont, &gs);
            double sum, xcom; int minx, maxx; uint32_t h;
            measure_surface(s, &sum, &xcom, &minx, &maxx, &h);
            if (k == 0) x0 = xcom;
            double ce = fabs(xcom - (x0 + dx));
            if (ce > max_ce) max_ce = ce;
            sum_ce2 += ce * ce;
            int seen = 0;
            for (int j = 0; j < distinct; j++) if (hashes[j] == h) seen = 1;
            if (!seen) hashes[distinct++] = h;
            cairo_destroy(cr);
            cairo_surface_destroy(s);
        }
        fprintf(fp, "pango_cairo,%s,centroid_phase_err,14.0,1.0000,14.000,0.0000,%.4f,%.4f,0.000,%d,rms=%.4f;distinct_hashes=%d\n",
                modes[mi].name, max_ce, max_ce, distinct, sqrt(sum_ce2 / 16.0), distinct);

        printf("Pango %-26s | pair_mean_err=%.4fpx max=%.4fpx | centroid_max=%.4fpx rms=%.4fpx distinct_phases=%d\n",
               modes[mi].name, pair_err_sum / NUM_PAIRS, pair_err_max, max_ce, sqrt(sum_ce2 / 16.0), distinct);

        pango_font_description_free(desc);
        g_object_unref(ly);
        g_object_unref(ctx);
    }

    /* Upstream Cairo 1.18.6 extent-clipping bug quantitative table (OVER vs SOURCE vs overlapping AV) */
    FILE *fc_bug = fopen(clip_csv, "w");
    fprintf(fc_bug, "case_name,phase,sum_alpha,x_com,bbox_minx,bbox_maxx,ink_loss_vs_p0_pct\n");
    {
        PangoContext *ctx = make_pango_ctx(fm, CAIRO_HINT_METRICS_OFF, CAIRO_HINT_STYLE_NONE, CAIRO_ANTIALIAS_GRAY, FALSE);
        PangoLayout *ly = pango_layout_new(ctx);
        PangoFontDescription *desc = pango_font_description_new();
        pango_font_description_set_family(desc, "Inter Variable");
        pango_font_description_set_weight(desc, PANGO_WEIGHT_NORMAL);
        pango_font_description_set_absolute_size(desc, 14.0 * PANGO_SCALE);
        pango_layout_set_font_description(ly, desc);

        const char *cases[] = { "H_OVER", "H_SOURCE", "HAV_OVER_OVERLAP" };
        for (int ci = 0; ci < 3; ci++) {
            pango_layout_set_text(ly, ci == 2 ? "HAV" : "H", -1);
            PangoLayoutLine *line = pango_layout_get_line_readonly(ly, 0);
            PangoGlyphItem *run = (PangoGlyphItem *)line->runs->data;
            PangoFont *pfont = run->item->analysis.font;
            double base_sum = 0.0;
            for (int k = 0; k < 16; k++) {
                double dx = k / 16.0;
                cairo_surface_t *s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 64, 32);
                cairo_t *cr = cairo_create(s);
                cairo_set_operator(cr, ci == 1 ? CAIRO_OPERATOR_SOURCE : CAIRO_OPERATOR_OVER);
                cairo_set_source_rgba(cr, 1, 1, 1, 1);
                cairo_move_to(cr, 8.0 + dx, 20.0);
                pango_cairo_show_glyph_string(cr, pfont, run->glyphs);
                double sum, xcom; int minx, maxx; uint32_t h;
                measure_surface(s, &sum, &xcom, &minx, &maxx, &h);
                if (k == 0) base_sum = sum;
                double loss = base_sum > 0 ? (sum - base_sum) / base_sum * 100.0 : 0.0;
                fprintf(fc_bug, "%s,%.4f,%.4f,%.4f,%d,%d,%.3f\n",
                        cases[ci], dx, sum, xcom, minx, maxx, loss);
                cairo_destroy(cr);
                cairo_surface_destroy(s);
            }
        }

        /* Also test actual GTK4 GskTextNode rendered via GskCairoRenderer (headless) */
        pango_layout_set_text(ly, "H", -1);
        PangoLayoutLine *line = pango_layout_get_line_readonly(ly, 0);
        PangoGlyphItem *run = (PangoGlyphItem *)line->runs->data;
        PangoFont *pfont = run->item->analysis.font;
        GdkRGBA black = { 0, 0, 0, 1 };
        double gx0 = 0.0, gmax_ce = 0.0, gsum_ce2 = 0.0;
        uint32_t ghashes[16]; int gdist = 0;
        for (int k = 0; k < 16; k++) {
            double dx = k / 16.0;
            graphene_point_t pt = GRAPHENE_POINT_INIT(8.0f + (float)dx, 20.0f);
            GskRenderNode *tnode = gsk_text_node_new(pfont, run->glyphs, &black, &pt);
            cairo_surface_t *s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32);
            cairo_t *cr = cairo_create(s);
            gsk_render_node_draw(tnode, cr);
            double sum, xcom; int minx, maxx; uint32_t h;
            measure_surface(s, &sum, &xcom, &minx, &maxx, &h);
            if (k == 0) gx0 = xcom;
            double ce = fabs(xcom - (gx0 + dx));
            if (ce > gmax_ce) gmax_ce = ce;
            gsum_ce2 += ce * ce;
            int seen = 0;
            for (int j = 0; j < gdist; j++) if (ghashes[j] == h) seen = 1;
            if (!seen) ghashes[gdist++] = h;
            cairo_destroy(cr);
            cairo_surface_destroy(s);
            gsk_render_node_unref(tnode);
        }
        fprintf(fp, "gtk4_gsk_cairo,gtk4_text_node_hintnone,centroid_phase_err,14.0,1.0000,14.000,0.0000,%.4f,%.4f,0.000,%d,rms=%.4f;distinct_hashes=%d\n",
                gmax_ce, gmax_ce, gdist, sqrt(gsum_ce2 / 16.0), gdist);
        printf("GTK4 GskTextNode (Cairo)   | centroid_max=%.4fpx rms=%.4fpx distinct_phases=%d\n",
               gmax_ce, sqrt(gsum_ce2 / 16.0), gdist);

        pango_font_description_free(desc);
        g_object_unref(ly);
        g_object_unref(ctx);
    }
    fclose(fc_bug);
    fclose(fp);
    FT_Done_Face(ftface);
    FT_Done_FreeType(ftlib);
    g_object_unref(fm);
    FcConfigDestroy(fc);
    return 0;
}
