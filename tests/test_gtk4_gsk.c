/*
 * Clearstem v2 GTK4 GSK GPU End-to-End Verification & Cairo Parity Test
 *
 * Renders real text through GTK4's GskRenderer (Vulkan/GL GPU pipeline)
 * via gsk_renderer_render_texture() across all 4 modes + unset default,
 * reads back GPU pixels, and verifies:
 *   1. Unset env == stock mode (upstream-clean opt-in on GPU)
 *   2. accurate mode matches linear-light direction (lighter BoW, brighter WoB)
 *   3. oled mode matches perceptual direction (darker BoW, restrained WoB)
 *   4. Zero double-correction when both cairo-clearstem & gtk4-clearstem are active
 *   5. Cairo vs GTK4 GPU mean edge parity across light, dark, and colored text
 */

#include <gtk/gtk.h>
#include <cairo.h>
#include <pango/pangocairo.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

typedef struct {
  double bow_ink;   /* mean darkness (255 - gray) on white bg */
  double wob_ink;   /* mean brightness on black bg */
  double blue_ink;  /* mean (255 - R) for #007AFF on white bg */
} RenderStats;

static double measure_gtk_panel(GskRenderer *renderer,
                                const GdkRGBA *bg,
                                const GdkRGBA *fg,
                                int channel_darkness) {
  const int W = 320, H = 48;
  PangoFontMap *fm = pango_cairo_font_map_get_default();
  PangoContext *ctx = pango_font_map_create_context(fm);
  cairo_font_options_t *opts = cairo_font_options_create();
  cairo_font_options_set_antialias(opts, CAIRO_ANTIALIAS_GRAY);
  cairo_font_options_set_hint_style(opts, CAIRO_HINT_STYLE_NONE);
  cairo_font_options_set_hint_metrics(opts, CAIRO_HINT_METRICS_OFF);
  pango_cairo_context_set_font_options(ctx, opts);

  PangoLayout *layout = pango_layout_new(ctx);
  PangoFontDescription *desc = pango_font_description_from_string("Inter 11");
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, "The quick brown fox jumps 0123456789", -1);

  GtkSnapshot *snap = gtk_snapshot_new();
  graphene_rect_t rect = GRAPHENE_RECT_INIT(0, 0, W, H);
  gtk_snapshot_append_color(snap, bg, &rect);
  gtk_snapshot_save(snap);
  gtk_snapshot_translate(snap, &GRAPHENE_POINT_INIT(10, 12));
  gtk_snapshot_append_layout(snap, layout, fg);
  gtk_snapshot_restore(snap);

  GskRenderNode *node = gtk_snapshot_free_to_node(snap);
  GdkTexture *tex = gsk_renderer_render_texture(renderer, node, &rect);

  uint8_t *buf = g_malloc((size_t)W * (size_t)H * 4);
  gdk_texture_download(tex, buf, (gsize)W * 4);

  /* gdk_texture_download outputs B8G8R8A8_PREMULTIPLIED on little-endian */
  double sum = 0.0;
  for (int i = 0; i < W * H; i++) {
    uint8_t r = buf[i * 4 + 2];
    uint8_t g = buf[i * 4 + 1];
    uint8_t b = buf[i * 4 + 0];
    double gray = (r + g + b) / 3.0;
    if (channel_darkness == 0)
      sum += (255.0 - gray);
    else if (channel_darkness == 1)
      sum += gray;
    else
      sum += (255.0 - (double)r);
  }

  g_free(buf);
  g_object_unref(tex);
  gsk_render_node_unref(node);
  pango_font_description_free(desc);
  g_object_unref(layout);
  cairo_font_options_destroy(opts);
  g_object_unref(ctx);
  return sum / (double)(W * H);
}

static double measure_cairo_panel(const GdkRGBA *bg,
                                  const GdkRGBA *fg,
                                  int channel_darkness) {
  const int W = 320, H = 48;
  cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, W, H);
  cairo_t *cr = cairo_create(surf);

  cairo_set_source_rgb(cr, bg->red, bg->green, bg->blue);
  cairo_paint(cr);

  cairo_font_options_t *opts = cairo_font_options_create();
  cairo_font_options_set_antialias(opts, CAIRO_ANTIALIAS_GRAY);
  cairo_font_options_set_hint_style(opts, CAIRO_HINT_STYLE_NONE);
  cairo_font_options_set_hint_metrics(opts, CAIRO_HINT_METRICS_OFF);

  PangoLayout *layout = pango_cairo_create_layout(cr);
  pango_cairo_context_set_font_options(pango_layout_get_context(layout), opts);
  PangoFontDescription *desc = pango_font_description_from_string("Inter 11");
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, "The quick brown fox jumps 0123456789", -1);

  cairo_set_source_rgb(cr, fg->red, fg->green, fg->blue);
  cairo_move_to(cr, 10, 12);
  pango_cairo_show_layout(cr, layout);
  cairo_surface_flush(surf);

  const uint8_t *buf = cairo_image_surface_get_data(surf);
  int stride = cairo_image_surface_get_stride(surf);
  double sum = 0.0;
  for (int y = 0; y < H; y++) {
    const uint8_t *row = buf + y * stride;
    for (int x = 0; x < W; x++) {
      uint8_t b = row[x * 4 + 0];
      uint8_t g = row[x * 4 + 1];
      uint8_t r = row[x * 4 + 2];
      double gray = (r + g + b) / 3.0;
      if (channel_darkness == 0)
        sum += (255.0 - gray);
      else if (channel_darkness == 1)
        sum += gray;
      else
        sum += (255.0 - (double)r);
    }
  }

  pango_font_description_free(desc);
  g_object_unref(layout);
  cairo_font_options_destroy(opts);
  cairo_destroy(cr);
  cairo_surface_destroy(surf);
  return sum / (double)(W * H);
}

static int run_gtk_child(const char *backend,
                         const char *gtk_env, const char *cairo_env,
                         RenderStats *gtk_out, RenderStats *cairo_out) {
  int fd[2];
  if (pipe(fd) != 0) return -1;
  pid_t pid = fork();
  if (pid == 0) {
    close(fd[0]);
    unsetenv("CLEARSTEM_MODE");
    unsetenv("CLEARSTEM_GTK_GAMMA");
    unsetenv("CLEARSTEM_CAIRO_GAMMA");
    unsetenv("CAIRO_MACOS_GAMMA");
    unsetenv("CLEARSTEM_DARKEN");
    unsetenv("FREETYPE_MACOS_DARKEN");
    unsetenv("CLEARSTEM_FT_GAMMA");
    unsetenv("FREETYPE_MACOS_GAMMA");
    unsetenv("FREETYPE_PROPERTIES");
    if (gtk_env && !strcmp(gtk_env, "macos")) {
      setenv("CLEARSTEM_MODE", "macos", 1);
      setenv("CLEARSTEM_SMOOTHING", "1", 1);
    }
    if (gtk_env) setenv("CLEARSTEM_GTK_GAMMA", gtk_env, 1);
    if (cairo_env) setenv("CLEARSTEM_CAIRO_GAMMA", cairo_env, 1);

    if (!gtk_init_check())
      _exit(10);

    GskRenderer *renderer = (strcmp(backend, "vulkan") == 0)
                              ? gsk_vulkan_renderer_new()
                              : gsk_gl_renderer_new();
    if (!gsk_renderer_realize_for_display(renderer, gdk_display_get_default(), NULL)) {
      g_object_unref(renderer);
      _exit(11);
    }

    GdkRGBA white = {1, 1, 1, 1};
    GdkRGBA black = {0, 0, 0, 1};
    GdkRGBA blue  = {0.0f, 122.0f / 255.0f, 1.0f, 1.0f};

    RenderStats out[2];
    out[0].bow_ink  = measure_gtk_panel(renderer, &white, &black, 0);
    out[0].wob_ink  = measure_gtk_panel(renderer, &black, &white, 1);
    out[0].blue_ink = measure_gtk_panel(renderer, &white, &blue,  2);

    out[1].bow_ink  = measure_cairo_panel(&white, &black, 0);
    out[1].wob_ink  = measure_cairo_panel(&black, &white, 1);
    out[1].blue_ink = measure_cairo_panel(&white, &blue,  2);

    gsk_renderer_unrealize(renderer);
    g_object_unref(renderer);

    if (write(fd[1], out, sizeof(out)) != (ssize_t)sizeof(out))
      _exit(12);
    close(fd[1]);
    _exit(0);
  }
  close(fd[1]);
  RenderStats out[2];
  ssize_t n = read(fd[0], out, sizeof(out));
  close(fd[0]);
  int st = 0;
  waitpid(pid, &st, 0);
  if (n != (ssize_t)sizeof(out) || !WIFEXITED(st) || WEXITSTATUS(st) != 0)
    return WIFEXITED(st) ? WEXITSTATUS(st) : -1;
  *gtk_out = out[0];
  *cairo_out = out[1];
  return 0;
}

static int verify_backend(const char *backend, int strict,
                          RenderStats *acc_out, RenderStats *oled_out,
                          int *ran_out) {
  RenderStats g_unset, c_unset, g_stock, c_stock, g_acc, c_acc;
  RenderStats g_ct, c_ct, g_oled, c_oled, g_nodbl, c_nodbl;

  int rc = run_gtk_child(backend, NULL, NULL, &g_unset, &c_unset);
  if (rc == 10 || rc == 11) {
    *ran_out = 0;
    if (strict) {
      fprintf(stderr, "FAIL: [%s] required GPU backend unavailable (code=%d)\n", backend, rc);
      return 1;
    }
    printf("SKIP: [%s] GPU backend unavailable (code=%d)\n", backend, rc);
    return 0;
  }
  if (rc != 0) {
    fprintf(stderr, "FAIL: [%s] gtk child unset exited %d\n", backend, rc);
    return 1;
  }
  *ran_out = 1;

  int fails = 0;
  if (run_gtk_child(backend, "stock", "stock", &g_stock, &c_stock) != 0) return 1;
  if (run_gtk_child(backend, "accurate", "accurate", &g_acc, &c_acc) != 0) return 1;
  if (run_gtk_child(backend, "coretext", "coretext", &g_ct, &c_ct) != 0) return 1;
  if (run_gtk_child(backend, "oled", "oled", &g_oled, &c_oled) != 0) return 1;
  /* Zero double-correction test: GTK=accurate while Cairo=oled! */
  if (run_gtk_child(backend, "accurate", "oled", &g_nodbl, &c_nodbl) != 0) return 1;

  RenderStats g_mac, c_mac, g_conflict, c_conflict;
  if (run_gtk_child(backend, "macos", "0", &g_mac, &c_mac) ||
      run_gtk_child(backend, "macos", "oled", &g_conflict, &c_conflict)) return 1;
  printf("[%s] macos black/blue/white GTK %.4f %.4f %.4f Cairo %.4f %.4f %.4f\n",
         backend, g_mac.bow_ink, g_mac.blue_ink, g_mac.wob_ink,
         c_mac.bow_ink, c_mac.blue_ink, c_mac.wob_ink);
  if (!(g_mac.wob_ink > g_mac.blue_ink && g_mac.blue_ink > g_mac.bow_ink &&
        g_mac.bow_ink > g_stock.bow_ink) ||
      fabs(g_mac.wob_ink - g_conflict.wob_ink) > 0.001 ||
      fabs(c_mac.bow_ink - c_conflict.bow_ink) > 0.001) {
    fprintf(stderr, "FAIL: [%s] macos foreground routing or double correction\n", backend);
    fails++;
  }

  *acc_out = g_acc;
  *oled_out = g_oled;

  printf("GTK4 GSK [%s] vs Cairo real-text ('Inter 11') mean coverage ink:\n", backend);
  printf("  %-12s | GTK BoW  Cairo BoW | GTK WoB  Cairo WoB | GTK Blue Cairo Blue\n", "Mode");
  printf("  -------------+--------------------+--------------------+--------------------\n");
  printf("  %-12s | %7.3f  %9.3f | %7.3f  %9.3f | %8.3f %10.3f\n",
         "unset", g_unset.bow_ink, c_unset.bow_ink, g_unset.wob_ink, c_unset.wob_ink, g_unset.blue_ink, c_unset.blue_ink);
  printf("  %-12s | %7.3f  %9.3f | %7.3f  %9.3f | %8.3f %10.3f\n",
         "stock", g_stock.bow_ink, c_stock.bow_ink, g_stock.wob_ink, c_stock.wob_ink, g_stock.blue_ink, c_stock.blue_ink);
  printf("  %-12s | %7.3f  %9.3f | %7.3f  %9.3f | %8.3f %10.3f\n",
         "accurate", g_acc.bow_ink, c_acc.bow_ink, g_acc.wob_ink, c_acc.wob_ink, g_acc.blue_ink, c_acc.blue_ink);
  printf("  %-12s | %7.3f  %9.3f | %7.3f  %9.3f | %8.3f %10.3f\n",
         "coretext", g_ct.bow_ink, c_ct.bow_ink, g_ct.wob_ink, c_ct.wob_ink, g_ct.blue_ink, c_ct.blue_ink);
  printf("  %-12s | %7.3f  %9.3f | %7.3f  %9.3f | %8.3f %10.3f\n",
         "oled", g_oled.bow_ink, c_oled.bow_ink, g_oled.wob_ink, c_oled.wob_ink, g_oled.blue_ink, c_oled.blue_ink);

  /* 1. Unset == stock (opt-in) */
  if (fabs(g_unset.bow_ink - g_stock.bow_ink) > 0.01 ||
      fabs(g_unset.wob_ink - g_stock.wob_ink) > 0.01) {
    fprintf(stderr, "FAIL: [%s] GTK4 unset != stock\n", backend);
    fails++;
  }

  /* 2. Physical direction: accurate has LESS black-on-white darkness (brighter linear edges)
   *    and MORE white-on-black brightness than naive sRGB stock! */
  if (!(g_acc.bow_ink < g_stock.bow_ink && g_acc.wob_ink > g_stock.wob_ink)) {
    fprintf(stderr, "FAIL: [%s] GTK4 accurate mode wrong polarity direction\n", backend);
    fails++;
  }

  /* 3. Perceptual direction: oled has MORE black-on-white darkness and LESS white-on-black bloom */
  if (!(g_oled.bow_ink > g_stock.bow_ink && g_oled.wob_ink < g_stock.wob_ink)) {
    fprintf(stderr, "FAIL: [%s] GTK4 oled mode wrong polarity direction\n", backend);
    fails++;
  }

  /* 4. Zero double-correction: GTK4 atlas uses CAIRO_OPERATOR_SOURCE, so changing
   *    CLEARSTEM_CAIRO_GAMMA must NOT alter GTK4 GPU output at all! */
  if (fabs(g_nodbl.bow_ink - g_acc.bow_ink) > 0.001 ||
      fabs(g_nodbl.wob_ink - g_acc.wob_ink) > 0.001) {
    fprintf(stderr, "FAIL: [%s] double-correction detected between Cairo and GTK4 (%f vs %f)\n",
            backend, g_nodbl.bow_ink, g_acc.bow_ink);
    fails++;
  }

  /* 5. Cross-toolkit parity (Cairo vs GTK4 GPU within 4% relative across all modes & colors) */
  struct { const char *n; RenderStats g; RenderStats c; } pairs[] = {
    { "stock", g_stock, c_stock },
    { "accurate", g_acc, c_acc },
    { "coretext", g_ct, c_ct },
    { "oled", g_oled, c_oled },
    { "macos", g_mac, c_mac },
  };
  for (size_t i = 0; i < sizeof(pairs) / sizeof(*pairs); i++) {
    double d_bow  = fabs(pairs[i].g.bow_ink  - pairs[i].c.bow_ink)  / fmax(1.0, pairs[i].c.bow_ink);
    double d_wob  = fabs(pairs[i].g.wob_ink  - pairs[i].c.wob_ink)  / fmax(1.0, pairs[i].c.wob_ink);
    double d_blue = fabs(pairs[i].g.blue_ink - pairs[i].c.blue_ink) / fmax(1.0, pairs[i].c.blue_ink);
    if (d_bow > 0.04 || d_wob > 0.04 || d_blue > 0.04) {
      fprintf(stderr, "FAIL: [%s] Cairo/GTK4 parity drift >4%% in %s (bow=%.2f%% wob=%.2f%% blue=%.2f%%)\n",
              backend, pairs[i].n, d_bow * 100.0, d_wob * 100.0, d_blue * 100.0);
      fails++;
    }
  }
  return fails;
}

int main(int argc, char **argv) {
  int strict = 0;
  for (int i = 1; i < argc; i++) {
    if (strcmp(argv[i], "--strict") == 0)
      strict = 1;
  }

  RenderStats gl_acc = {0}, gl_oled = {0}, vk_acc = {0}, vk_oled = {0};
  int ran_gl = 0, ran_vk = 0;
  int fails = 0;

  fails += verify_backend("opengl", strict, &gl_acc, &gl_oled, &ran_gl);
  fails += verify_backend("vulkan", strict, &vk_acc, &vk_oled, &ran_vk);

  if (ran_gl && ran_vk) {
    /* Verify OpenGL (GLSL) and Vulkan (SPIR-V) shaders produce matching output */
    if (fabs(gl_acc.bow_ink - vk_acc.bow_ink) > 0.05 ||
        fabs(gl_acc.wob_ink - vk_acc.wob_ink) > 0.05 ||
        fabs(gl_oled.bow_ink - vk_oled.bow_ink) > 0.05 ||
        fabs(gl_oled.wob_ink - vk_oled.wob_ink) > 0.05) {
      fprintf(stderr, "FAIL: OpenGL vs Vulkan shader parity drift!\n");
      fails++;
    } else {
      printf("  [OpenGL vs Vulkan parity] GLSL & SPIR-V shaders match within <0.05 ink\n");
    }
  } else if (!ran_gl && !ran_vk) {
    if (strict) {
      fprintf(stderr, "FAIL: no GPU backend available under --strict\n");
      return 1;
    }
    printf("SKIP: test_gtk4_gsk (no OpenGL or Vulkan context available)\n");
    return 0;
  }

  if (fails == 0) {
    printf("PASS: test_gtk4_gsk (backends tested: %s%s%s; zero double-gamma & Cairo parity verified)\n",
           ran_gl ? "OpenGL" : "", (ran_gl && ran_vk) ? " + " : "", ran_vk ? "Vulkan" : "");
    return 0;
  }
  fprintf(stderr, "FAILED: test_gtk4_gsk (%d failures)\n", fails);
  return 1;
}
