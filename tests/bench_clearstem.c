/*
 * Clearstem v2 Benchmark Suite
 *
 * Measures actual runtime overhead across all three layers:
 *   1. FreeType glyph load + rasterize latency (stock vs truetype stem darkening)
 *   2. Cairo glyph compositing steady-state & multi-color throughput (stock vs accurate vs oled)
 *   3. GTK4 GSK GPU frame rendering time (stock vs accurate vs coretext vs oled)
 */

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H

#include <cairo.h>
#include <pango/pangocairo.h>
#include <gtk/gtk.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/wait.h>
#include <unistd.h>

static double now_ms(void) {
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec * 1e-6;
}

static void bench_freetype(const char *font_path) {
  FT_Library lib = NULL;
  FT_Face face = NULL;
  FT_Init_FreeType(&lib);
  FT_New_Face(lib, font_path, 0, &face);
  FT_Set_Pixel_Sizes(face, 0, 14);

  FT_UInt gids[95];
  for (int c = 32; c < 127; c++)
    gids[c - 32] = FT_Get_Char_Index(face, (FT_ULong)c);

  const int ITERS = 400; /* 400 * 95 = 38,000 glyph loads + renders */
  double ms[2] = {0};

  for (int mode = 0; mode < 2; mode++) {
    FT_Bool nsd = (mode == 0) ? 1 : 0;
    FT_Property_Set(lib, "truetype", "no-stem-darkening", &nsd);
    /* Warmup */
    for (int i = 0; i < 95; i++)
      FT_Load_Glyph(face, gids[i], FT_LOAD_NO_HINTING | FT_LOAD_RENDER);

    double t0 = now_ms();
    for (int it = 0; it < ITERS; it++) {
      for (int i = 0; i < 95; i++)
        FT_Load_Glyph(face, gids[i], FT_LOAD_NO_HINTING | FT_LOAD_RENDER);
    }
    ms[mode] = now_ms() - t0;
  }

  int total = ITERS * 95;
  printf("FreeType (%d glyph load+render @14ppem):\n", total);
  printf("  stock:    %7.2f ms (%.3f us/glyph)\n", ms[0], ms[0] * 1000.0 / total);
  printf("  darkened: %7.2f ms (%.3f us/glyph, %+.1f%%)\n",
         ms[1], ms[1] * 1000.0 / total, 100.0 * (ms[1] - ms[0]) / ms[0]);

  FT_Done_Face(face);
  FT_Done_FreeType(lib);
}

static double bench_cairo_child(const char *mode, int n_colors) {
  int fd[2];
  if (pipe(fd) != 0) return -1.0;
  pid_t pid = fork();
  if (pid == 0) {
    close(fd[0]);
    unsetenv("CLEARSTEM_MODE");
    unsetenv("CLEARSTEM_CAIRO_GAMMA");
    unsetenv("CAIRO_MACOS_GAMMA");
    unsetenv("FREETYPE_PROPERTIES");
    unsetenv("CLEARSTEM_DARKEN");
    setenv("CLEARSTEM_MODE", mode, 1);

    cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 640, 64);
    cairo_t *cr = cairo_create(surf);
    cairo_font_options_t *opts = cairo_font_options_create();
    cairo_font_options_set_antialias(opts, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_style(opts, CAIRO_HINT_STYLE_NONE);
    PangoLayout *layout = pango_cairo_create_layout(cr);
    pango_cairo_context_set_font_options(pango_layout_get_context(layout), opts);
    PangoFontDescription *desc = pango_font_description_from_string("Inter 11");
    pango_layout_set_font_description(layout, desc);
    pango_layout_set_text(layout, "The quick brown fox jumps over the lazy dog 0123456789", -1);

    /* Warm cache across all colors */
    for (int c = 0; c < n_colors; c++) {
      double v = (n_colors == 1) ? 0.0 : (double)c / (double)(n_colors - 1);
      cairo_set_source_rgb(cr, v, v, v);
      cairo_move_to(cr, 8, 12);
      pango_cairo_show_layout(cr, layout);
    }

    const int ITERS = 4000;
    double t0 = now_ms();
    for (int it = 0; it < ITERS; it++) {
      int c = it % n_colors;
      double v = (n_colors == 1) ? 0.0 : (double)c / (double)(n_colors - 1);
      cairo_set_source_rgb(cr, v, v, v);
      cairo_move_to(cr, 8, 12);
      pango_cairo_show_layout(cr, layout);
    }
    double dt = now_ms() - t0;

    pango_font_description_free(desc);
    g_object_unref(layout);
    cairo_font_options_destroy(opts);
    cairo_destroy(cr);
    cairo_surface_destroy(surf);

    (void)!write(fd[1], &dt, sizeof(dt));
    close(fd[1]);
    _exit(0);
  }
  close(fd[1]);
  double dt = -1.0;
  (void)!read(fd[0], &dt, sizeof(dt));
  close(fd[0]);
  waitpid(pid, NULL, 0);
  return dt;
}

static double bench_gtk4_child(const char *mode) {
  int fd[2];
  if (pipe(fd) != 0) return -1.0;
  pid_t pid = fork();
  if (pid == 0) {
    close(fd[0]);
    unsetenv("CLEARSTEM_MODE");
    unsetenv("CLEARSTEM_GTK_GAMMA");
    unsetenv("CLEARSTEM_CAIRO_GAMMA");
    unsetenv("FREETYPE_PROPERTIES");
    unsetenv("CLEARSTEM_DARKEN");
    setenv("CLEARSTEM_MODE", mode, 1);

    if (!gtk_init_check()) _exit(2);
    GskRenderer *renderer = gsk_gl_renderer_new();
    if (!gsk_renderer_realize_for_display(renderer, gdk_display_get_default(), NULL)) {
      g_object_unref(renderer);
      renderer = gsk_vulkan_renderer_new();
      if (!gsk_renderer_realize_for_display(renderer, gdk_display_get_default(), NULL))
        _exit(3);
    }

    const int W = 800, H = 400;
    PangoFontMap *fm = pango_cairo_font_map_get_default();
    PangoContext *ctx = pango_font_map_create_context(fm);
    PangoLayout *layout = pango_layout_new(ctx);
    PangoFontDescription *desc = pango_font_description_from_string("Inter 11");
    pango_layout_set_font_description(layout, desc);
    pango_layout_set_text(layout,
      "The quick brown fox jumps over the lazy dog. Pack my box with five dozen liquor jugs. 0123456789\n"
      "Clearstem v2 unified SkMaskGamma linear-light and perceptual OLED coverage benchmark line two.\n"
      "Sphinx of black quartz, judge my vow. How vexingly quick daft zebras jump! ABCDEFGHIJKLMNOPQRSTUVWXYZ\n",
      -1);

    GdkRGBA bg = {1, 1, 1, 1}, fg = {0.05f, 0.05f, 0.05f, 1};
    graphene_rect_t rect = GRAPHENE_RECT_INIT(0, 0, W, H);
    GtkSnapshot *snap = gtk_snapshot_new();
    gtk_snapshot_append_color(snap, &bg, &rect);
    for (int row = 0; row < 5; row++) {
      gtk_snapshot_save(snap);
      gtk_snapshot_translate(snap, &GRAPHENE_POINT_INIT(12, 12 + row * 72));
      gtk_snapshot_append_layout(snap, layout, &fg);
      gtk_snapshot_restore(snap);
    }
    GskRenderNode *node = gtk_snapshot_free_to_node(snap);

    /* Warmup */
    for (int i = 0; i < 10; i++) {
      GdkTexture *t = gsk_renderer_render_texture(renderer, node, &rect);
      g_object_unref(t);
    }

    const int FRAMES = 150;
    double t0 = now_ms();
    for (int i = 0; i < FRAMES; i++) {
      GdkTexture *t = gsk_renderer_render_texture(renderer, node, &rect);
      g_object_unref(t);
    }
    double ms_per_frame = (now_ms() - t0) / (double)FRAMES;

    gsk_render_node_unref(node);
    pango_font_description_free(desc);
    g_object_unref(layout);
    g_object_unref(ctx);
    gsk_renderer_unrealize(renderer);
    g_object_unref(renderer);

    (void)!write(fd[1], &ms_per_frame, sizeof(ms_per_frame));
    close(fd[1]);
    _exit(0);
  }
  close(fd[1]);
  double ms = -1.0;
  (void)!read(fd[0], &ms, sizeof(ms));
  close(fd[0]);
  int st = 0;
  waitpid(pid, &st, 0);
  if (!WIFEXITED(st) || WEXITSTATUS(st) != 0) return -1.0;
  return ms;
}

int main(void) {
  const char *font = "/usr/share/fonts/inter/InterVariable.ttf";
  if (access(font, R_OK) != 0)
    font = "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf";

  bench_freetype(font);

  double c_stock_1  = bench_cairo_child("stock", 1);
  double c_acc_1    = bench_cairo_child("accurate", 1);
  double c_oled_1   = bench_cairo_child("oled", 1);
  double c_stock_8  = bench_cairo_child("stock", 8);
  double c_acc_8    = bench_cairo_child("accurate", 8);
  double c_stock_16 = bench_cairo_child("stock", 16);
  double c_acc_16   = bench_cairo_child("accurate", 16);

  printf("\nCairo steady-state (4,000 text runs, 16-bucket LUT + static sRGB EOTF/OETF LUT):\n");
  printf("  1-color  stock:    %6.2f ms\n", c_stock_1);
  printf("  1-color  accurate: %6.2f ms (%+.1f%%)\n", c_acc_1, 100.0 * (c_acc_1 - c_stock_1) / c_stock_1);
  printf("  1-color  oled:     %6.2f ms (%+.1f%%)\n", c_oled_1, 100.0 * (c_oled_1 - c_stock_1) / c_stock_1);
  printf("  8-color  stock:    %6.2f ms\n", c_stock_8);
  printf("  8-color  accurate: %6.2f ms (%+.1f%%)\n", c_acc_8, 100.0 * (c_acc_8 - c_stock_8) / c_stock_8);
  printf("  16-color stock:    %6.2f ms\n", c_stock_16);
  printf("  16-color accurate: %6.2f ms (%+.1f%%)\n", c_acc_16, 100.0 * (c_acc_16 - c_stock_16) / c_stock_16);

  double g_stock = bench_gtk4_child("stock");
  if (g_stock > 0.0) {
    double g_acc  = bench_gtk4_child("accurate");
    double g_ct   = bench_gtk4_child("coretext");
    double g_oled = bench_gtk4_child("oled");
    printf("\nGTK4 GSK GPU wall-clock (150 frames, 800x400 dense text page, render + readback):\n");
    printf("  stock:    %.3f ms/frame\n", g_stock);
    printf("  accurate: %.3f ms/frame (%+.1f%%)\n", g_acc,  100.0 * (g_acc  - g_stock) / g_stock);
    printf("  coretext: %.3f ms/frame (%+.1f%%)\n", g_ct,   100.0 * (g_ct   - g_stock) / g_stock);
    printf("  oled:     %.3f ms/frame (%+.1f%%)\n", g_oled, 100.0 * (g_oled - g_stock) / g_stock);
  } else {
    printf("\nGTK4 GSK GPU benchmark skipped (no GPU display context).\n");
  }
  return 0;
}
