/*
 * Renders a single same-font ('Inter') panel for a given Clearstem mode
 * (controlled via environment variables) to a PNG file for side-by-side
 * visual comparison in docs/modes-comparison.png.
 */

#include <cairo.h>
#include <pango/pangocairo.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void draw_block(cairo_t *cr, double x, double y, double w, double h,
                       int dark, const char *mode_title, const char *subtitle) {
  if (dark)
    cairo_set_source_rgb(cr, 0.04, 0.04, 0.04);
  else
    cairo_set_source_rgb(cr, 1.0, 1.0, 1.0);
  cairo_rectangle(cr, x, y, w, h);
  cairo_fill(cr);

  cairo_font_options_t *opts = cairo_font_options_create();
  cairo_font_options_set_antialias(opts, CAIRO_ANTIALIAS_GRAY);
  cairo_font_options_set_hint_style(opts, CAIRO_HINT_STYLE_NONE);
  cairo_font_options_set_hint_metrics(opts, CAIRO_HINT_METRICS_OFF);

  PangoLayout *layout = pango_cairo_create_layout(cr);
  pango_cairo_context_set_font_options(pango_layout_get_context(layout), opts);

  /* Header */
  PangoFontDescription *d_hdr = pango_font_description_from_string("Inter SemiBold 11");
  pango_layout_set_font_description(layout, d_hdr);
  pango_layout_set_text(layout, mode_title, -1);
  if (dark) cairo_set_source_rgb(cr, 0.96, 0.96, 0.97);
  else      cairo_set_source_rgb(cr, 0.08, 0.08, 0.09);
  cairo_move_to(cr, x + 16, y + 12);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(d_hdr);

  /* Subtitle (accent color tests Rec.709 luminance) */
  PangoFontDescription *d_sub = pango_font_description_from_string("Inter 9");
  pango_layout_set_font_description(layout, d_sub);
  pango_layout_set_text(layout, subtitle, -1);
  if (dark) cairo_set_source_rgb(cr, 0.35, 0.68, 1.0);
  else      cairo_set_source_rgb(cr, 0.0, 0.44, 0.92);
  cairo_move_to(cr, x + 16, y + 32);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(d_sub);

  /* UI Body 10.5pt */
  PangoFontDescription *d_body = pango_font_description_from_string("Inter 10.5");
  pango_layout_set_font_description(layout, d_body);
  pango_layout_set_text(layout,
    "The quick brown fox jumps over the lazy dog.\n"
    "Typography should feel effortless at 10.5pt: 0123456789.", -1);
  if (dark) cairo_set_source_rgb(cr, 0.92, 0.92, 0.94);
  else      cairo_set_source_rgb(cr, 0.10, 0.10, 0.12);
  cairo_move_to(cr, x + 16, y + 52);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(d_body);

  /* Small 8.5pt micro-text */
  PangoFontDescription *d_sm = pango_font_description_from_string("Inter 8.5");
  pango_layout_set_font_description(layout, d_sm);
  pango_layout_set_text(layout, "Micro UI 8.5pt — stem darkening + coverage compositing", -1);
  if (dark) cairo_set_source_rgb(cr, 0.72, 0.72, 0.76);
  else      cairo_set_source_rgb(cr, 0.28, 0.28, 0.32);
  cairo_move_to(cr, x + 16, y + 96);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(d_sm);

  g_object_unref(layout);
  cairo_font_options_destroy(opts);
}

static int stitch_2x2(const char *out_png, char **inputs) {
  cairo_surface_t *imgs[4];
  for (int i = 0; i < 4; i++) {
    imgs[i] = cairo_image_surface_create_from_png(inputs[i]);
    if (cairo_surface_status(imgs[i]) != CAIRO_STATUS_SUCCESS) {
      fprintf(stderr, "Failed to read %s\n", inputs[i]);
      return 1;
    }
  }
  const int pw = cairo_image_surface_get_width(imgs[0]);
  const int ph = cairo_image_surface_get_height(imgs[0]);
  const int pad = 12, zoom_h = 72;
  const int W = 2 * pw + 3 * pad;
  const int H = 2 * (ph + zoom_h) + 3 * pad;

  cairo_surface_t *canvas = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
  cairo_t *cr = cairo_create(canvas);
  cairo_set_source_rgb(cr, 0.094, 0.094, 0.110);
  cairo_paint(cr);

  for (int idx = 0; idx < 4; idx++) {
    int r = idx / 2, c = idx % 2;
    int ox = pad + c * (pw + pad);
    int oy = pad + r * (ph + zoom_h + pad);

    /* Main 1x panel */
    cairo_set_source_surface(cr, imgs[idx], ox, oy);
    cairo_rectangle(cr, ox, oy, pw, ph);
    cairo_fill(cr);

    /* 4x nearest-neighbor zoom: light text strip (left half) */
    cairo_save(cr);
    cairo_rectangle(cr, ox, oy + ph, 208, zoom_h);
    cairo_clip(cr);
    cairo_translate(cr, ox, oy + ph);
    cairo_scale(cr, 4.0, 4.0);
    cairo_set_source_surface(cr, imgs[idx], -14, -52);
    cairo_pattern_set_filter(cairo_get_source(cr), CAIRO_FILTER_NEAREST);
    cairo_paint(cr);
    cairo_restore(cr);

    /* 4x nearest-neighbor zoom: dark OLED text strip (right half) */
    cairo_save(cr);
    cairo_rectangle(cr, ox + 212, oy + ph, 208, zoom_h);
    cairo_clip(cr);
    cairo_translate(cr, ox + 212, oy + ph);
    cairo_scale(cr, 4.0, 4.0);
    cairo_set_source_surface(cr, imgs[idx], -14, -176);
    cairo_pattern_set_filter(cairo_get_source(cr), CAIRO_FILTER_NEAREST);
    cairo_paint(cr);
    cairo_restore(cr);

    /* Subtle frame */
    cairo_set_source_rgb(cr, 0.25, 0.25, 0.29);
    cairo_set_line_width(cr, 1.0);
    cairo_rectangle(cr, ox - 0.5, oy - 0.5, pw + 1.0, ph + zoom_h + 1.0);
    cairo_stroke(cr);
  }

  cairo_surface_write_to_png(canvas, out_png);
  cairo_destroy(cr);
  cairo_surface_destroy(canvas);
  for (int i = 0; i < 4; i++)
    cairo_surface_destroy(imgs[i]);
  printf("Saved %s (%dx%d)\n", out_png, W, H);
  return 0;
}

int main(int argc, char **argv) {
  if (argc == 7 && strcmp(argv[1], "--stitch") == 0)
    return stitch_2x2(argv[2], &argv[3]);

  if (argc < 4) {
    fprintf(stderr, "Usage: %s <out.png> <title> <subtitle>\n"
                    "       %s --stitch <out.png> <p1> <p2> <p3> <p4>\n",
            argv[0], argv[0]);
    return 1;
  }
  const int W = 420, H = 248;
  cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
  cairo_t *cr = cairo_create(surf);

  draw_block(cr, 0, 0, W, 124, 0, argv[2], argv[3]);
  draw_block(cr, 0, 124, W, 124, 1, argv[2], argv[3]);

  cairo_surface_write_to_png(surf, argv[1]);
  cairo_destroy(cr);
  cairo_surface_destroy(surf);
  return 0;
}
