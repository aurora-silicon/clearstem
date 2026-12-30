/*
 * probe_ft_cairo_pango_gtk4.c
 *
 * End-to-end Fontconfig `stemdarkening=false` propagation probe for:
 *   - fc          : Fontconfig FcFontMatch inspection
 *   - ft          : Direct FreeType (with/without FT_Face_Properties FT_PARAM_TAG_STEM_DARKENING=0)
 *   - cairo-fc    : Cairo cairo_ft_font_face_create_for_pattern(matched_FcPattern)
 *   - pango-cairo : Pango + Cairo (PangoFcFont -> FcPattern -> Cairo)
 *   - gtk4-gsk    : GTK4 GSK renderer (GPU gl/vulkan or cairo) via GtkSnapshot + PangoLayout
 *
 * Outputs machine-readable key=value lines and hex pixel buffers to stdout so
 * run_toolkit_propagation_audit.py can compare every configuration byte-for-byte
 * against its stock baseline in isolated fresh subprocesses.
 */

#include <cairo/cairo-ft.h>
#include <cairo/cairo.h>
#include <fontconfig/fontconfig.h>
#include <ft2build.h>
#include FT_DRIVER_H
#include FT_FREETYPE_H
#include FT_MODULE_H
#include <gtk/gtk.h>
#include <pango/pangocairo.h>
#include <pango/pangofc-font.h>

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define IMG_W 48
#define IMG_H 48

static void
print_hex(const char *tag, const uint8_t *buf, size_t n)
{
    printf("HEX %s %zu ", tag, n);
    for (size_t i = 0; i < n; i++) {
        printf("%02x", buf[i]);
    }
    printf("\n");
}

static int
inspect_fc_pattern(FcPattern *pat, const char *prefix)
{
    FcChar8 *fam = NULL;
    FcChar8 *file = NULL;
    FcBool sd = FcTrue, aa = FcTrue, hint = FcTrue, autohint = FcFalse;
    int hintstyle = -1, rgba = -1;
    FcResult sd_res;

    FcPatternGetString(pat, FC_FAMILY, 0, &fam);
    FcPatternGetString(pat, FC_FILE, 0, &file);
    sd_res = FcPatternGetBool(pat, "stemdarkening", 0, &sd);
    FcPatternGetBool(pat, FC_ANTIALIAS, 0, &aa);
    FcPatternGetBool(pat, FC_HINTING, 0, &hint);
    FcPatternGetInteger(pat, FC_HINT_STYLE, 0, &hintstyle);
    FcPatternGetBool(pat, FC_AUTOHINT, 0, &autohint);
    FcPatternGetInteger(pat, FC_RGBA, 0, &rgba);

    printf("%sfamily=%s\n", prefix, fam ? (const char *)fam : "(null)");
    printf("%sfile=%s\n", prefix, file ? (const char *)file : "(null)");
    printf("%sfc_stemdarkening_present=%d\n", prefix, sd_res == FcResultMatch ? 1 : 0);
    printf("%sfc_stemdarkening_val=%d\n", prefix, (sd_res == FcResultMatch) ? (sd ? 1 : 0) : -1);
    printf("%sfc_antialias=%d\n", prefix, aa ? 1 : 0);
    printf("%sfc_hinting=%d\n", prefix, hint ? 1 : 0);
    printf("%sfc_hintstyle=%d\n", prefix, hintstyle);
    printf("%sfc_autohint=%d\n", prefix, autohint ? 1 : 0);
    printf("%sfc_rgba=%d\n", prefix, rgba);
    return (sd_res == FcResultMatch && !sd) ? 1 : 0;
}

static FcPattern *
match_unbroken(int px)
{
    char spec[128];
    snprintf(spec, sizeof(spec), "Unbroken:pixelsize=%d:weight=regular:slant=roman", px);
    FcPattern *req = FcNameParse((const FcChar8 *)spec);
    FcConfigSubstitute(NULL, req, FcMatchPattern);
    FcDefaultSubstitute(req);
    FcResult res;
    FcPattern *matched = FcFontMatch(NULL, req, &res);
    FcPatternDestroy(req);
    return matched;
}

static int
run_mode_fc(int px)
{
    if (!FcInit()) {
        fprintf(stderr, "FcInit failed\n");
        return 1;
    }
    FcPattern *pat = match_unbroken(px);
    if (!pat) {
        fprintf(stderr, "FcFontMatch failed\n");
        return 1;
    }
    inspect_fc_pattern(pat, "");
    FcPatternDestroy(pat);
    return 0;
}

static int
run_mode_ft(const char *font_path, int px, int face_prop_off)
{
    FT_Library lib = NULL;
    FT_Face face = NULL;
    if (FT_Init_FreeType(&lib) != 0) {
        fprintf(stderr, "FT_Init_FreeType failed\n");
        return 1;
    }
    FT_Bool tt_nsd = 2;
    FT_Error prop_err = FT_Property_Get(lib, "truetype", "no-stem-darkening", &tt_nsd);
    printf("ft_tt_prop_err=%d\n", (int)prop_err);
    printf("ft_tt_no_stem_darkening=%d\n", (int)tt_nsd);

    if (FT_New_Face(lib, font_path, 0, &face) != 0) {
        fprintf(stderr, "FT_New_Face failed: %s\n", font_path);
        return 1;
    }
    if (face_prop_off) {
        FT_Bool darken = 0;
        FT_Parameter param;
        param.tag = FT_PARAM_TAG_STEM_DARKENING;
        param.data = &darken;
        FT_Error err = FT_Face_Properties(face, 1, &param);
        printf("ft_face_prop_err=%d\n", (int)err);
    }
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)px);

    const char glyphs[2] = { 'H', 'o' };
    for (int g = 0; g < 2; g++) {
        FT_UInt gid = FT_Get_Char_Index(face, (FT_ULong)glyphs[g]);
        if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING) != 0 ||
            FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) != 0) {
            fprintf(stderr, "FT load/render failed for %c\n", glyphs[g]);
            return 1;
        }
        uint8_t canvas[IMG_W * IMG_H];
        memset(canvas, 0, sizeof(canvas));
        FT_Bitmap *bm = &face->glyph->bitmap;
        int ox = 10 + face->glyph->bitmap_left;
        int oy = 32 - face->glyph->bitmap_top;
        int pitch = bm->pitch < 0 ? -bm->pitch : bm->pitch;
        for (unsigned y = 0; y < bm->rows; y++) {
            const uint8_t *row = (bm->pitch >= 0)
                ? bm->buffer + (size_t)y * (size_t)pitch
                : bm->buffer + (size_t)(bm->rows - 1 - y) * (size_t)pitch;
            for (unsigned x = 0; x < bm->width; x++) {
                int dx = ox + (int)x;
                int dy = oy + (int)y;
                if (dx >= 0 && dx < IMG_W && dy >= 0 && dy < IMG_H)
                    canvas[dy * IMG_W + dx] = row[x];
            }
        }
        /* Emit BoW and WoB naive sRGB composited grayscale canvases (identical to 255-a and a) */
        uint8_t bow[IMG_W * IMG_H];
        uint8_t wob[IMG_W * IMG_H];
        for (int i = 0; i < IMG_W * IMG_H; i++) {
            wob[i] = canvas[i];
            bow[i] = (uint8_t)(255 - canvas[i]);
        }
        char tag[32];
        snprintf(tag, sizeof(tag), "%c_BoW", glyphs[g]);
        print_hex(tag, bow, sizeof(bow));
        snprintf(tag, sizeof(tag), "%c_WoB", glyphs[g]);
        print_hex(tag, wob, sizeof(wob));
    }

    FT_Done_Face(face);
    FT_Done_FreeType(lib);
    return 0;
}

static void
extract_cairo_luma(cairo_surface_t *surf, uint8_t out[IMG_W * IMG_H])
{
    cairo_surface_flush(surf);
    const uint8_t *data = cairo_image_surface_get_data(surf);
    int stride = cairo_image_surface_get_stride(surf);
    for (int y = 0; y < IMG_H; y++) {
        const uint32_t *row = (const uint32_t *)(data + (size_t)y * (size_t)stride);
        for (int x = 0; x < IMG_W; x++) {
            uint32_t px = row[x];
            uint8_t r = (uint8_t)((px >> 16) & 0xff);
            uint8_t g = (uint8_t)((px >> 8) & 0xff);
            uint8_t b = (uint8_t)(px & 0xff);
            out[y * IMG_W + x] = (uint8_t)((2126 * r + 7152 * g + 722 * b + 5000) / 10000);
        }
    }
}

static int
run_mode_cairo_fc(int px)
{
    if (!FcInit()) return 1;
    FcPattern *pat = match_unbroken(px);
    if (!pat) return 1;
    inspect_fc_pattern(pat, "");

    cairo_font_face_t *ff = cairo_ft_font_face_create_for_pattern(pat);
    cairo_font_options_t *fopts = cairo_font_options_create();
    cairo_font_options_set_antialias(fopts, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_style(fopts, CAIRO_HINT_STYLE_NONE);
    cairo_font_options_set_hint_metrics(fopts, CAIRO_HINT_METRICS_OFF);

    const char *glyphs[2] = { "H", "o" };
    const char *pols[2] = { "BoW", "WoB" };

    for (int g = 0; g < 2; g++) {
        for (int p = 0; p < 2; p++) {
            cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, IMG_W, IMG_H);
            cairo_t *cr = cairo_create(surf);
            if (p == 0) {
                cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
                cairo_paint(cr);
                cairo_set_source_rgb(cr, 0.0, 0.0, 0.0);
            } else {
                cairo_set_source_rgb(cr, 0.0, 0.0, 0.0);
                cairo_paint(cr);
                cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
            }
            cairo_set_font_face(cr, ff);
            cairo_set_font_size(cr, (double)px);
            cairo_set_font_options(cr, fopts);
            cairo_move_to(cr, 10.0, 32.0);
            cairo_show_text(cr, glyphs[g]);
            cairo_destroy(cr);

            uint8_t luma[IMG_W * IMG_H];
            extract_cairo_luma(surf, luma);
            char tag[32];
            snprintf(tag, sizeof(tag), "%s_%s", glyphs[g], pols[p]);
            print_hex(tag, luma, sizeof(luma));
            cairo_surface_destroy(surf);
        }
    }

    cairo_font_options_destroy(fopts);
    cairo_font_face_destroy(ff);
    FcPatternDestroy(pat);
    return 0;
}

static void
inspect_pango_layout_fc_pattern(PangoLayout *layout)
{
    PangoLayoutIter *iter = pango_layout_get_iter(layout);
    PangoLayoutRun *run = pango_layout_iter_get_run_readonly(iter);
    if (run && run->item && run->item->analysis.font) {
        PangoFont *font = run->item->analysis.font;
        if (PANGO_IS_FC_FONT(font)) {
            FcPattern *pat = pango_fc_font_get_pattern(PANGO_FC_FONT(font));
            if (pat) {
                inspect_fc_pattern(pat, "pango_");
            }
        }
    }
    pango_layout_iter_free(iter);
}

static int
run_mode_pango_cairo(int px)
{
    cairo_font_options_t *fopts = cairo_font_options_create();
    cairo_font_options_set_antialias(fopts, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_style(fopts, CAIRO_HINT_STYLE_NONE);
    cairo_font_options_set_hint_metrics(fopts, CAIRO_HINT_METRICS_OFF);

    PangoFontMap *fm = pango_cairo_font_map_get_default();
    PangoContext *pctx = pango_font_map_create_context(fm);
    pango_cairo_context_set_font_options(pctx, fopts);
    pango_cairo_context_set_resolution(pctx, 96.0);

    PangoFontDescription *desc = pango_font_description_new();
    pango_font_description_set_family(desc, "Unbroken");
    pango_font_description_set_weight(desc, PANGO_WEIGHT_NORMAL);
    pango_font_description_set_style(desc, PANGO_STYLE_NORMAL);
    pango_font_description_set_absolute_size(desc, px * PANGO_SCALE);

    const char *glyphs[2] = { "H", "o" };
    const char *pols[2] = { "BoW", "WoB" };
    int inspected = 0;

    for (int g = 0; g < 2; g++) {
        for (int p = 0; p < 2; p++) {
            cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, IMG_W, IMG_H);
            cairo_t *cr = cairo_create(surf);
            if (p == 0) {
                cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
                cairo_paint(cr);
                cairo_set_source_rgb(cr, 0.0, 0.0, 0.0);
            } else {
                cairo_set_source_rgb(cr, 0.0, 0.0, 0.0);
                cairo_paint(cr);
                cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
            }
            PangoLayout *layout = pango_layout_new(pctx);
            pango_layout_set_font_description(layout, desc);
            pango_layout_set_text(layout, glyphs[g], -1);
            if (!inspected) {
                inspect_pango_layout_fc_pattern(layout);
                inspected = 1;
            }
            cairo_move_to(cr, 10.0, 10.0);
            pango_cairo_show_layout(cr, layout);
            g_object_unref(layout);
            cairo_destroy(cr);

            uint8_t luma[IMG_W * IMG_H];
            extract_cairo_luma(surf, luma);
            char tag[32];
            snprintf(tag, sizeof(tag), "%s_%s", glyphs[g], pols[p]);
            print_hex(tag, luma, sizeof(luma));
            cairo_surface_destroy(surf);
        }
    }

    pango_font_description_free(desc);
    g_object_unref(pctx);
    cairo_font_options_destroy(fopts);
    return 0;
}

static int
run_mode_gtk4_gsk(int px)
{
    if (!gtk_init_check()) {
        fprintf(stderr, "gtk_init_check failed\n");
        return 1;
    }
    GdkDisplay *display = gdk_display_get_default();
    if (!display) {
        fprintf(stderr, "no GdkDisplay\n");
        return 1;
    }
    GdkSurface *surface = gdk_surface_new_toplevel(display);
    GskRenderer *renderer = gsk_renderer_new_for_surface(surface);
    if (!renderer) {
        fprintf(stderr, "gsk_renderer_new_for_surface failed\n");
        return 1;
    }
    printf("gsk_renderer=%s\n", G_OBJECT_TYPE_NAME(renderer));

    PangoContext *pctx = pango_font_map_create_context(pango_cairo_font_map_get_default());
    cairo_font_options_t *fopts = cairo_font_options_create();
    cairo_font_options_set_antialias(fopts, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_style(fopts, CAIRO_HINT_STYLE_NONE);
    cairo_font_options_set_hint_metrics(fopts, CAIRO_HINT_METRICS_OFF);
    pango_cairo_context_set_font_options(pctx, fopts);
    pango_cairo_context_set_resolution(pctx, 96.0);

    PangoFontDescription *desc = pango_font_description_new();
    pango_font_description_set_family(desc, "Unbroken");
    pango_font_description_set_weight(desc, PANGO_WEIGHT_NORMAL);
    pango_font_description_set_style(desc, PANGO_STYLE_NORMAL);
    pango_font_description_set_absolute_size(desc, px * PANGO_SCALE);

    const char *glyphs[2] = { "H", "o" };
    const char *pols[2] = { "BoW", "WoB" };
    int inspected = 0;

    for (int g = 0; g < 2; g++) {
        for (int p = 0; p < 2; p++) {
            GdkRGBA bg = (p == 0) ? (GdkRGBA){1, 1, 1, 1} : (GdkRGBA){0, 0, 0, 1};
            GdkRGBA fg = (p == 0) ? (GdkRGBA){0, 0, 0, 1} : (GdkRGBA){1, 1, 1, 1};

            GtkSnapshot *snap = gtk_snapshot_new();
            gtk_snapshot_append_color(snap, &bg, &GRAPHENE_RECT_INIT(0, 0, IMG_W, IMG_H));
            PangoLayout *layout = pango_layout_new(pctx);
            pango_layout_set_font_description(layout, desc);
            pango_layout_set_text(layout, glyphs[g], -1);
            if (!inspected) {
                inspect_pango_layout_fc_pattern(layout);
                inspected = 1;
            }
            gtk_snapshot_save(snap);
            gtk_snapshot_translate(snap, &GRAPHENE_POINT_INIT(10.0f, 10.0f));
            gtk_snapshot_append_layout(snap, layout, &fg);
            gtk_snapshot_restore(snap);
            g_object_unref(layout);

            GskRenderNode *root = gtk_snapshot_free_to_node(snap);
            graphene_rect_t vp = GRAPHENE_RECT_INIT(0, 0, IMG_W, IMG_H);
            GdkTexture *tex = gsk_renderer_render_texture(renderer, root, &vp);
            if (!tex) {
                fprintf(stderr, "gsk_renderer_render_texture failed\n");
                return 1;
            }

            uint8_t bgra[IMG_W * IMG_H * 4];
            gdk_texture_download(tex, bgra, IMG_W * 4);
            uint8_t luma[IMG_W * IMG_H];
            for (int i = 0; i < IMG_W * IMG_H; i++) {
                uint8_t b = bgra[i * 4 + 0];
                uint8_t gr = bgra[i * 4 + 1];
                uint8_t r = bgra[i * 4 + 2];
                luma[i] = (uint8_t)((2126 * r + 7152 * gr + 722 * b + 5000) / 10000);
            }
            char tag[32];
            snprintf(tag, sizeof(tag), "%s_%s", glyphs[g], pols[p]);
            print_hex(tag, luma, sizeof(luma));

            g_object_unref(tex);
            gsk_render_node_unref(root);
        }
    }

    pango_font_description_free(desc);
    cairo_font_options_destroy(fopts);
    g_object_unref(pctx);
    gsk_renderer_unrealize(renderer);
    g_object_unref(renderer);
    gdk_surface_destroy(surface);
    return 0;
}

int
main(int argc, char **argv)
{
    const char *mode = "fc";
    const char *font_path = ".fonts/UnbrokenFont/Unbroken-Regular.ttf";
    int px = 10;
    int face_prop_off = 0;

    for (int i = 1; i < argc; i++) {
        if (strncmp(argv[i], "--mode=", 7) == 0)
            mode = argv[i] + 7;
        else if (strncmp(argv[i], "--font=", 7) == 0)
            font_path = argv[i] + 7;
        else if (strncmp(argv[i], "--px=", 5) == 0)
            px = atoi(argv[i] + 5);
        else if (strcmp(argv[i], "--face-prop-off") == 0)
            face_prop_off = 1;
    }

    if (strcmp(mode, "fc") == 0)
        return run_mode_fc(px);
    if (strcmp(mode, "ft") == 0)
        return run_mode_ft(font_path, px, face_prop_off);
    if (strcmp(mode, "cairo-fc") == 0)
        return run_mode_cairo_fc(px);
    if (strcmp(mode, "pango-cairo") == 0)
        return run_mode_pango_cairo(px);
    if (strcmp(mode, "gtk4-gsk") == 0)
        return run_mode_gtk4_gsk(px);

    fprintf(stderr, "Unknown mode: %s\n", mode);
    return 2;
}
