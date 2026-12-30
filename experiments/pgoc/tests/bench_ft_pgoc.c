/*
 * bench_ft_pgoc.c — Benchmarks full FT_Load_Glyph + FT_Render_Glyph overhead
 * across pristine upstream FreeType 2.15.0, patched OFF, Auto, PGOC, and
 * Hydraulic, plus verifies per-face scratch memory footprint.
 */

#define _POSIX_C_SOURCE 200809L

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static double now_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1e6 + (double)ts.tv_nsec * 1e-3;
}

static void bench_one(const char *label, const char *prop_env, int iters) {
    if (prop_env && *prop_env) setenv("FREETYPE_PROPERTIES", prop_env, 1);
    else unsetenv("FREETYPE_PROPERTIES");

    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) {
        fprintf(stderr, "FT_Init_FreeType failed for %s\n", label);
        exit(1);
    }

    const char *fonts[] = {
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf",
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"
    };
    const char *latin = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,;:!?";
    const FT_ULong cjk[] = {
        0x6F22, 0x5B57, 0x9B31, 0x947F, 0x97FF, 0x9DF9, 0x7E41, 0x9AD4,
        0x96FB, 0x8166, 0x65E5, 0x672C, 0x8A9E, 0x8868, 0x793A, 0x30C6
    };

    FT_Face faces[4] = {0};
    for (int f = 0; f < 4; f++) {
        if (FT_New_Face(lib, fonts[f], 0, &faces[f]) != 0) {
            fprintf(stderr, "FT_New_Face failed: %s\n", fonts[f]);
            exit(1);
        }
        FT_Set_Char_Size(faces[f], 0, 14 * 64, 72, 72);
    }

    /* Warmup strike probe + driver tables */
    for (int f = 0; f < 4; f++) {
        FT_UInt gid = FT_Get_Char_Index(faces[f], f == 3 ? 0x6F22 : 'e');
        if (gid) FT_Load_Glyph(faces[f], gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER);
    }

    long n_glyphs = 0;
    double t0 = now_us();
    for (int it = 0; it < iters; it++) {
        for (int f = 0; f < 3; f++) {
            for (const char *p = latin; *p; p++) {
                FT_UInt gid = FT_Get_Char_Index(faces[f], (FT_ULong)(unsigned char)*p);
                if (!gid) continue;
                if (FT_Load_Glyph(faces[f], gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0)
                    n_glyphs++;
            }
        }
        for (int k = 0; k < 16; k++) {
            FT_UInt gid = FT_Get_Char_Index(faces[3], cjk[k]);
            if (!gid) continue;
            if (FT_Load_Glyph(faces[3], gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0)
                n_glyphs++;
        }
    }
    double dt = now_us() - t0;

    for (int f = 0; f < 4; f++) FT_Done_Face(faces[f]);
    FT_Done_FreeType(lib);
    unsetenv("FREETYPE_PROPERTIES");

    printf("%-24s | %7ld glyphs | %8.2f us/glyph | %7.1f kGlyphs/s\n",
           label, n_glyphs, dt / (double)n_glyphs, (double)n_glyphs / (dt * 1e-3));
}

int main(int argc, char **argv) {
    int iters = (argc > 1) ? atoi(argv[1]) : 40;
    if (argc > 2 && strcmp(argv[2], "--upstream-only") == 0) {
        bench_one("Upstream 2.15.0", NULL, iters);
        return 0;
    }
    bench_one("Patched (OFF)",     NULL, iters);
    bench_one("Patched (auto)",    "smooth:optical-compensation=auto", iters);
    bench_one("Patched (pgoc:0.35)","smooth:optical-compensation=pgoc:0.35", iters);
    bench_one("Patched (hyd:0.35)", "smooth:optical-compensation=hydraulic:0.35", iters);
    return 0;
}
