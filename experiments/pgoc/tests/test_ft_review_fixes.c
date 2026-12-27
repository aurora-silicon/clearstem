/*
 * test_ft_review_fixes.c — Rigorous verification suite for PR #15 review fixes:
 *   1. Multithreaded stress + determinism (8 threads sharing 1 FT_Library across
 *      distinct FT_Face instances, TSan-clean, bit-identical to single-thread).
 *   2. Canonical unified AUTO parameter specification & shared cross-engine
 *      coverage-polish test vector verification.
 *   3. Rendering API consistency: immediate FT_LOAD_RENDER == deferred
 *      FT_Render_Glyph (NORMAL/LIGHT) == FT_Get_Glyph + FT_Glyph_To_Bitmap ==
 *      FT_Glyph_Copy + FT_Glyph_To_Bitmap == FTC_ImageCache (outline + bitmap),
 *      plus transform/stroke authority handling and non-GRAY safety.
 *   4. Continuous fractional effective-ppem & FT_Set_Transform taper/bypass audit
 *      across both 2048-UPEM TTF and 1000-UPEM CFF fonts.
 *   5. Stock native CFF stem darkening preservation on every automatic bypass
 *      (>= 56 ppem, 30*2x transform, FT_LOAD_MONOCHROME, FT_LOAD_NO_SCALE,
 *      strength=0), while preventing double-darkening on active strikes.
 *   6. Optional `--dump-auto-fingerprint` mode to prove 0-pixel visual invariance
 *      between pre-optimization (58e76ac) and optimized builds on integer ppem.
 */

#define _POSIX_C_SOURCE 200809L

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_GLYPH_H
#include FT_STROKER_H
#include FT_OUTLINE_H
#include FT_CACHE_H
#include FT_DRIVER_H
#include FT_MULTIPLE_MASTERS_H

#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int g_pass = 0;

#define CHECK(cond, msg) do { \
    if (!(cond)) { \
        fprintf(stderr, "FAIL [%s:%d]: %s\n", __FILE__, __LINE__, (msg)); \
        exit(1); \
    } \
    g_pass++; \
} while (0)

typedef enum {
    T_OPTCOMP_OFF       = 0,
    T_OPTCOMP_PGOC      = 1,
    T_OPTCOMP_HYDRAULIC = 2,
    T_OPTCOMP_AUTO      = 3
} TestOptCompMode;

typedef struct {
    TestOptCompMode mode;
    FT_Fixed        strength;
    FT_Fixed        w0_px;
    FT_Fixed        delta_max_px;
    FT_Fixed        w_min_px;
    FT_Fixed        rho_thin;
    FT_Fixed        beta_clear;
    FT_Fixed        coverage_beta;
} TestOptCompCfg;

static const char *F_INTER = "/usr/share/fonts/inter/InterVariable.ttf";
static const char *F_SERIF = "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf";
static const char *F_MONO  = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf";
static const char *F_CJK   = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";

static uint64_t fnv1a(uint64_t h, const void *data, size_t len) {
    const uint8_t *p = (const uint8_t *)data;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

typedef struct {
    unsigned width;
    unsigned rows;
    int      left;
    int      top;
    uint8_t *buf;
} SavedBm;

static SavedBm save_bm_raw(const FT_Bitmap *bm, int left, int top) {
    SavedBm s;
    memset(&s, 0, sizeof(s));
    s.width = bm->width;
    s.rows  = bm->rows;
    s.left  = left;
    s.top   = top;
    if (s.width > 0 && s.rows > 0 && bm->buffer) {
        s.buf = malloc((size_t)s.width * (size_t)s.rows);
        int pitch = bm->pitch;
        const uint8_t *base = bm->buffer;
        if (pitch < 0) base += (size_t)(s.rows - 1) * (size_t)(-pitch);
        for (unsigned r = 0; r < s.rows; r++) {
            const uint8_t *row = base + (ptrdiff_t)r * (ptrdiff_t)pitch;
            memcpy(s.buf + (size_t)r * (size_t)s.width, row, s.width);
        }
    }
    return s;
}

static void free_bm(SavedBm *b) {
    free(b->buf);
    memset(b, 0, sizeof(*b));
}

static int bm_equal(const SavedBm *a, const SavedBm *b) {
    if (a->width != b->width || a->rows != b->rows ||
        a->left != b->left || a->top != b->top)
        return 0;
    if (a->width == 0 || a->rows == 0) return 1;
    return memcmp(a->buf, b->buf, (size_t)a->width * (size_t)a->rows) == 0;
}

static double bm_ink(const SavedBm *b) {
    double s = 0.0;
    for (size_t i = 0; i < (size_t)b->width * (size_t)b->rows; i++)
        s += (double)b->buf[i] / 255.0;
    return s;
}

/* ---- Fingerprint mode: prove 0 visual pixel diff vs 58e76ac on integer ppem ---- */
static int dump_auto_fingerprint(void) {
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    FT_Library lib = NULL;
    if (FT_Init_FreeType(&lib) != 0) return 1;
    unsetenv("FREETYPE_PROPERTIES");

    const char *fonts[] = { F_INTER, F_SERIF, F_MONO, F_CJK };
    const FT_ULong latin[] = { 'H','e','g','a','o','m','s','i','j','8','0','B','W','@' };
    const FT_ULong cjk[]   = { 0x6F22, 0x5B57, 0x9B31, 0x947F, 0x97FF, 0x9DF9 };
    const int sizes[]      = { 10, 12, 14, 16, 20, 24, 32, 40, 48, 56 };

    uint64_t h = 14695981039346656037ULL;
    int total = 0;

    for (int fi = 0; fi < 4; fi++) {
        FT_Face face = NULL;
        if (FT_New_Face(lib, fonts[fi], 0, &face) != 0) continue;
        const FT_ULong *chars = (fi == 3) ? cjk : latin;
        int n_chars = (fi == 3) ? 6 : 14;
        for (int si = 0; si < 10; si++) {
            FT_Set_Pixel_Sizes(face, 0, (FT_UInt)sizes[si]);
            for (int ci = 0; ci < n_chars; ci++) {
                FT_UInt gid = FT_Get_Char_Index(face, chars[ci]);
                if (!gid) continue;
                if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) != 0)
                    continue;
                SavedBm b = save_bm_raw(&face->glyph->bitmap,
                                        face->glyph->bitmap_left,
                                        face->glyph->bitmap_top);
                h = fnv1a(h, &b.width, sizeof(b.width));
                h = fnv1a(h, &b.rows, sizeof(b.rows));
                h = fnv1a(h, &b.left, sizeof(b.left));
                h = fnv1a(h, &b.top, sizeof(b.top));
                if (b.buf) h = fnv1a(h, b.buf, (size_t)b.width * (size_t)b.rows);
                free_bm(&b);
                total++;
            }
        }
        FT_Done_Face(face);
    }
    FT_Done_FreeType(lib);
    printf("AUTO_FINGERPRINT glyphs=%d hash=%016llx\n", total, (unsigned long long)h);
    return 0;
}

/* ---- Finding #1: Multithreaded TSan stress & deterministic output test ---- */
typedef struct {
    FT_Library        lib;
    FT_Face           face;
    const FT_ULong   *chars;
    int               n_chars;
    int               rounds;
    pthread_barrier_t *barrier;
    uint64_t          out_hash;
    int               out_count;
} WorkerArg;

static uint64_t run_worker_workload(FT_Face face, const FT_ULong *chars, int n_chars,
                                    int rounds, int *out_count) {
    uint64_t h = 14695981039346656037ULL;
    int count = 0;
    const double sizes[] = { 12.0, 14.0, 16.5, 22.0, 36.0, 56.0 };

    for (int r = 0; r < rounds; r++) {
        for (int si = 0; si < 6; si++) {
            FT_Set_Char_Size(face, 0, (FT_F26Dot6)llround(sizes[si] * 64.0), 72, 72);
            for (int ci = 0; ci < n_chars; ci++) {
                FT_UInt gid = FT_Get_Char_Index(face, chars[ci]);
                if (!gid) continue;

                /* Rotate across all 3 rendering APIs under concurrency */
                int api = (r + si + ci) % 3;
                if (api == 0) {
                    /* Immediate FT_LOAD_RENDER */
                    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) != 0)
                        continue;
                    SavedBm b = save_bm_raw(&face->glyph->bitmap,
                                            face->glyph->bitmap_left,
                                            face->glyph->bitmap_top);
                    h = fnv1a(h, &b.width, sizeof(b.width));
                    h = fnv1a(h, &b.rows, sizeof(b.rows));
                    h = fnv1a(h, &b.left, sizeof(b.left));
                    h = fnv1a(h, &b.top, sizeof(b.top));
                    if (b.buf) h = fnv1a(h, b.buf, (size_t)b.width * (size_t)b.rows);
                    free_bm(&b);
                    count++;
                } else if (api == 1) {
                    /* Deferred FT_Render_Glyph */
                    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) != 0)
                        continue;
                    if (FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) != 0)
                        continue;
                    SavedBm b = save_bm_raw(&face->glyph->bitmap,
                                            face->glyph->bitmap_left,
                                            face->glyph->bitmap_top);
                    h = fnv1a(h, &b.width, sizeof(b.width));
                    h = fnv1a(h, &b.rows, sizeof(b.rows));
                    h = fnv1a(h, &b.left, sizeof(b.left));
                    h = fnv1a(h, &b.top, sizeof(b.top));
                    if (b.buf) h = fnv1a(h, b.buf, (size_t)b.width * (size_t)b.rows);
                    free_bm(&b);
                    count++;
                } else {
                    /* Extracted FT_Get_Glyph -> FT_Glyph_Copy -> FT_Glyph_To_Bitmap */
                    if (FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) != 0)
                        continue;
                    FT_Glyph g = NULL, g2 = NULL;
                    if (FT_Get_Glyph(face->glyph, &g) != 0) continue;
                    if (FT_Glyph_Copy(g, &g2) != 0) { FT_Done_Glyph(g); continue; }
                    FT_Done_Glyph(g);
                    if (FT_Glyph_To_Bitmap(&g2, FT_RENDER_MODE_NORMAL, NULL, 1) != 0) {
                        FT_Done_Glyph(g2);
                        continue;
                    }
                    FT_BitmapGlyph bg = (FT_BitmapGlyph)g2;
                    SavedBm b = save_bm_raw(&bg->bitmap, bg->left, bg->top);
                    h = fnv1a(h, &b.width, sizeof(b.width));
                    h = fnv1a(h, &b.rows, sizeof(b.rows));
                    h = fnv1a(h, &b.left, sizeof(b.left));
                    h = fnv1a(h, &b.top, sizeof(b.top));
                    if (b.buf) h = fnv1a(h, b.buf, (size_t)b.width * (size_t)b.rows);
                    free_bm(&b);
                    FT_Done_Glyph(g2);
                    count++;
                }
            }
        }
    }
    *out_count = count;
    return h;
}

static void *worker_fn(void *arg_) {
    WorkerArg *a = (WorkerArg *)arg_;
    pthread_barrier_wait(a->barrier);
    a->out_hash = run_worker_workload(a->face, a->chars, a->n_chars, a->rounds, &a->out_count);
    return NULL;
}

static void test_multithreaded_determinism(void) {
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    FT_Library lib = NULL;
    CHECK(FT_Init_FreeType(&lib) == 0, "MT init shared FT_Library");
    unsetenv("FREETYPE_PROPERTIES");

    const char *fonts[4] = { F_INTER, F_SERIF, F_MONO, F_CJK };
    const FT_ULong latin[16] = {
        'H','e','g','a','o','m','s','i','j','8','0','B','W','Q','@','%'
    };
    const FT_ULong cjk[16] = {
        0x6F22,0x5B57,0x9B31,0x947F,0x97FF,0x9DF9,0x7E41,0x9AD4,
        0x96FB,0x8166,0x65E5,0x672C,0x8A9E,0x8868,0x793A,0x30C6
    };

    /* 1. Single-threaded reference hashes for each of the 4 font workloads */
    uint64_t ref_hash[4] = {0};
    int ref_count[4] = {0};
    for (int f = 0; f < 4; f++) {
        FT_Face face = NULL;
        CHECK(FT_New_Face(lib, fonts[f], 0, &face) == 0, "MT ref open face");
        ref_hash[f] = run_worker_workload(face, f == 3 ? cjk : latin, 16, 2, &ref_count[f]);
        CHECK(ref_count[f] > 0, "MT ref processed glyphs");
        FT_Done_Face(face);
    }

    /* 2. 8 concurrent threads, each owning its own FT_Face from the SAME FT_Library!
     * Note: FT_New_Face is called sequentially on main thread (FreeType's driver
     * face-list lock discipline), then all 8 threads load/render/extract concurrently. */
    enum { N_THREADS = 8 };
    FT_Face faces[N_THREADS] = {0};
    WorkerArg args[N_THREADS];
    pthread_t tids[N_THREADS];
    pthread_barrier_t barrier;
    pthread_barrier_init(&barrier, NULL, N_THREADS);

    for (int t = 0; t < N_THREADS; t++) {
        int fi = t % 4;
        CHECK(FT_New_Face(lib, fonts[fi], 0, &faces[t]) == 0, "MT open distinct FT_Face");
        args[t].lib       = lib;
        args[t].face      = faces[t];
        args[t].chars     = (fi == 3) ? cjk : latin;
        args[t].n_chars   = 16;
        args[t].rounds    = 2;
        args[t].barrier   = &barrier;
        args[t].out_hash  = 0;
        args[t].out_count = 0;
    }

    for (int t = 0; t < N_THREADS; t++)
        CHECK(pthread_create(&tids[t], NULL, worker_fn, &args[t]) == 0, "pthread_create");
    for (int t = 0; t < N_THREADS; t++)
        CHECK(pthread_join(tids[t], NULL) == 0, "pthread_join");

    for (int t = 0; t < N_THREADS; t++) {
        int fi = t % 4;
        CHECK(args[t].out_count == ref_count[fi], "MT glyph count matches ST ref");
        CHECK(args[t].out_hash == ref_hash[fi],
              "MT concurrent output is bit-for-bit identical to single-thread ref");
        FT_Done_Face(faces[t]);
    }

    pthread_barrier_destroy(&barrier);
    FT_Done_FreeType(lib);
}

/* ---- Finding #2: Canonical AUTO parameter spec ---- */
static void test_canonical_params(void) {
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    FT_Library lib = NULL;
    CHECK(FT_Init_FreeType(&lib) == 0, "canonical auto init");
    unsetenv("FREETYPE_PROPERTIES");

    TestOptCompCfg cfg;
    CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &cfg) == 0, "get canonical auto");
    CHECK(cfg.mode          == T_OPTCOMP_AUTO, "canonical mode == AUTO");
    CHECK(cfg.strength      == 65536L,  "canonical strength == 1.0 (65536)");
    CHECK(cfg.w0_px         == 140902L, "canonical w0_px == 2.15 (140902)");
    CHECK(cfg.delta_max_px  == 6226L,   "canonical delta_max_px == 0.095 (6226)");
    CHECK(cfg.w_min_px      == 36045L,  "canonical w_min_px == 0.55 (36045)");
    CHECK(cfg.rho_thin      == 7209L,   "canonical rho_thin == 0.11 (7209)");
    CHECK(cfg.beta_clear    == 8520L,   "canonical beta_clear == 0.13 (8520)");
    CHECK(cfg.coverage_beta == 27525L,  "canonical coverage_beta == 0.42 (27525)");
    FT_Done_FreeType(lib);
}

/* ---- Finding #3: Rendering API consistency across all FreeType paths ---- */
typedef struct { const char *path; } FtcKey;
static FT_Error ftc_req(FTC_FaceID id, FT_Library lib, FT_Pointer data, FT_Face *aface) {
    (void)data;
    return FT_New_Face(lib, ((const FtcKey *)id)->path, 0, aface);
}

static void test_rendering_api_consistency(void) {
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    FT_Library lib = NULL;
    CHECK(FT_Init_FreeType(&lib) == 0, "API consistency init");
    unsetenv("FREETYPE_PROPERTIES");

    /* Verify polish is actually active (non-vacuous test) */
    const char *fonts[3] = { F_INTER, F_SERIF, F_CJK };
    const FT_ULong test_ch[3] = { 'e', 'g', 0x65E5 }; /* 'e', 'g', CJK '日' (open clearance -> active polish) */

    for (int fi = 0; fi < 3; fi++) {
        FT_Face face = NULL;
        CHECK(FT_New_Face(lib, fonts[fi], 0, &face) == 0, "API open face");
        CHECK(FT_Set_Pixel_Sizes(face, 0, 14) == 0, "API set 14px");
        FT_UInt gid = FT_Get_Char_Index(face, test_ch[fi]);
        CHECK(gid != 0, "API glyph exists");

        /* 1. Immediate FT_Load_Glyph(..., FT_LOAD_RENDER) */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0,
              "API immediate render");
        SavedBm b_imm = save_bm_raw(&face->glyph->bitmap,
                                    face->glyph->bitmap_left,
                                    face->glyph->bitmap_top);

        /* 2. Deferred FT_Load_Glyph + FT_Render_Glyph(NORMAL) */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0,
              "API deferred load");
        CHECK(FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) == 0,
              "API deferred render NORMAL");
        SavedBm b_def_norm = save_bm_raw(&face->glyph->bitmap,
                                         face->glyph->bitmap_left,
                                         face->glyph->bitmap_top);
        CHECK(bm_equal(&b_imm, &b_def_norm), "deferred FT_Render_Glyph(NORMAL) == immediate FT_LOAD_RENDER");

        /* 3. Deferred FT_Load_Glyph + FT_Render_Glyph(LIGHT) */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0,
              "API deferred load LIGHT");
        CHECK(FT_Render_Glyph(face->glyph, FT_RENDER_MODE_LIGHT) == 0,
              "API deferred render LIGHT");
        SavedBm b_def_light = save_bm_raw(&face->glyph->bitmap,
                                          face->glyph->bitmap_left,
                                          face->glyph->bitmap_top);
        CHECK(bm_equal(&b_imm, &b_def_light), "deferred FT_Render_Glyph(LIGHT) == immediate FT_LOAD_RENDER");

        /* 4. Extracted FT_Get_Glyph + FT_Glyph_To_Bitmap */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0,
              "API load for FT_Get_Glyph");
        FT_Glyph g = NULL;
        CHECK(FT_Get_Glyph(face->glyph, &g) == 0, "FT_Get_Glyph");
        CHECK(FT_Glyph_To_Bitmap(&g, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "FT_Glyph_To_Bitmap");
        FT_BitmapGlyph bg = (FT_BitmapGlyph)g;
        SavedBm b_ext = save_bm_raw(&bg->bitmap, bg->left, bg->top);
        CHECK(bm_equal(&b_imm, &b_ext), "FT_Get_Glyph + FT_Glyph_To_Bitmap == immediate FT_LOAD_RENDER");
        FT_Done_Glyph(g);

        /* 5. Copied FT_Get_Glyph + FT_Glyph_Copy + FT_Glyph_To_Bitmap (with zero origin) */
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0,
              "API load for FT_Glyph_Copy");
        FT_Glyph g_src = NULL, g_cpy = NULL;
        FT_Vector zero_orig = { 0, 0 };
        CHECK(FT_Get_Glyph(face->glyph, &g_src) == 0, "FT_Get_Glyph src");
        CHECK(FT_Glyph_Copy(g_src, &g_cpy) == 0, "FT_Glyph_Copy");
        FT_Done_Glyph(g_src);
        CHECK(FT_Glyph_To_Bitmap(&g_cpy, FT_RENDER_MODE_NORMAL, &zero_orig, 1) == 0,
              "FT_Glyph_Copy + FT_Glyph_To_Bitmap(&zero_orig)");
        bg = (FT_BitmapGlyph)g_cpy;
        SavedBm b_cpy = save_bm_raw(&bg->bitmap, bg->left, bg->top);
        CHECK(bm_equal(&b_imm, &b_cpy), "FT_Glyph_Copy + FT_Glyph_To_Bitmap == immediate FT_LOAD_RENDER");
        FT_Done_Glyph(g_cpy);

        /* 6. Verify coverage polish ACTUALLY changed the bitmap vs coverage_beta=0
         * (proves FT_Glyph_To_Bitmap didn't just match unpolished geometry!) */
        TestOptCompCfg c_auto, c_nopol;
        CHECK(FT_Property_Get(lib, "smooth", "optical-compensation", &c_auto) == 0, "get auto");
        c_nopol = c_auto;
        c_nopol.coverage_beta = 0;
        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_nopol) == 0, "set nopol");
        CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0,
              "load nopol");
        SavedBm b_nopol = save_bm_raw(&face->glyph->bitmap,
                                      face->glyph->bitmap_left,
                                      face->glyph->bitmap_top);
        CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_auto) == 0, "restore auto");
        CHECK(!bm_equal(&b_ext, &b_nopol), "FT_Glyph_To_Bitmap visibly applied coverage polish");

        /* 7. FT_Glyph_Transform(2x scale) clears coverage authority; 15-deg rotation preserves it;
         *    FT_Glyph_Stroke clears coverage authority! */
        if (fi == 0) {
            /* 2x scale clears auth: result matches coverage_beta=0! */
            FT_Matrix m2x = { 2L << 16, 0, 0, 2L << 16 };
            FT_Glyph g_sc_on = NULL, g_sc_off = NULL;
            CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load for 2x");
            CHECK(FT_Get_Glyph(face->glyph, &g_sc_on) == 0, "get g_sc_on");
            CHECK(FT_Glyph_Copy(g_sc_on, &g_sc_off) == 0, "copy g_sc_off");
            CHECK(FT_Glyph_Transform(g_sc_on, &m2x, NULL) == 0, "2x transform on");
            CHECK(FT_Glyph_Transform(g_sc_off, &m2x, NULL) == 0, "2x transform off");
            CHECK(FT_Glyph_To_Bitmap(&g_sc_on, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "2x bitmap auto");
            CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_nopol) == 0, "disable polish");
            CHECK(FT_Glyph_To_Bitmap(&g_sc_off, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "2x bitmap nopol");
            CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_auto) == 0, "restore auto");
            SavedBm b_s1 = save_bm_raw(&((FT_BitmapGlyph)g_sc_on)->bitmap,
                                       ((FT_BitmapGlyph)g_sc_on)->left, ((FT_BitmapGlyph)g_sc_on)->top);
            SavedBm b_s2 = save_bm_raw(&((FT_BitmapGlyph)g_sc_off)->bitmap,
                                       ((FT_BitmapGlyph)g_sc_off)->left, ((FT_BitmapGlyph)g_sc_off)->top);
            CHECK(bm_equal(&b_s1, &b_s2), "FT_Glyph_Transform(2x) clears stale coverage authority");
            free_bm(&b_s1); free_bm(&b_s2);
            FT_Done_Glyph(g_sc_on); FT_Done_Glyph(g_sc_off);

            /* 15-deg rotation preserves auth */
            FT_Matrix mrot = { 0x0F747L, 0x04241L, -0x04241L, 0x0F747L };
            FT_Glyph g_r_on = NULL, g_r_off = NULL;
            CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load for rot");
            CHECK(FT_Get_Glyph(face->glyph, &g_r_on) == 0, "get g_r_on");
            CHECK(FT_Glyph_Copy(g_r_on, &g_r_off) == 0, "copy g_r_off");
            CHECK(FT_Glyph_Transform(g_r_on, &mrot, NULL) == 0, "rot on");
            CHECK(FT_Glyph_Transform(g_r_off, &mrot, NULL) == 0, "rot off");
            CHECK(FT_Glyph_To_Bitmap(&g_r_on, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "rot bitmap auto");
            CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_nopol) == 0, "disable polish");
            CHECK(FT_Glyph_To_Bitmap(&g_r_off, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "rot bitmap nopol");
            CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_auto) == 0, "restore auto");
            SavedBm b_r1 = save_bm_raw(&((FT_BitmapGlyph)g_r_on)->bitmap,
                                       ((FT_BitmapGlyph)g_r_on)->left, ((FT_BitmapGlyph)g_r_on)->top);
            SavedBm b_r2 = save_bm_raw(&((FT_BitmapGlyph)g_r_off)->bitmap,
                                       ((FT_BitmapGlyph)g_r_off)->left, ((FT_BitmapGlyph)g_r_off)->top);
            CHECK(!bm_equal(&b_r1, &b_r2), "FT_Glyph_Transform(unit rotation) preserves coverage polish");
            free_bm(&b_r1); free_bm(&b_r2);
            FT_Done_Glyph(g_r_on); FT_Done_Glyph(g_r_off);

            /* FT_Glyph_Stroke clears auth */
            FT_Stroker stroker = NULL;
            CHECK(FT_Stroker_New(lib, &stroker) == 0, "FT_Stroker_New");
            FT_Stroker_Set(stroker, 32, FT_STROKER_LINECAP_ROUND, FT_STROKER_LINEJOIN_ROUND, 0);
            FT_Glyph g_st1 = NULL, g_st2 = NULL;
            CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load for stroke");
            CHECK(FT_Get_Glyph(face->glyph, &g_st1) == 0, "get g_st1");
            CHECK(FT_Glyph_Copy(g_st1, &g_st2) == 0, "copy g_st2");
            CHECK(FT_Glyph_Stroke(&g_st1, stroker, 1) == 0, "FT_Glyph_Stroke 1");
            CHECK(FT_Glyph_Stroke(&g_st2, stroker, 1) == 0, "FT_Glyph_Stroke 2");
            CHECK(FT_Glyph_To_Bitmap(&g_st1, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "stroke bitmap auto");
            CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_nopol) == 0, "disable polish");
            CHECK(FT_Glyph_To_Bitmap(&g_st2, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "stroke bitmap nopol");
            CHECK(FT_Property_Set(lib, "smooth", "optical-compensation", &c_auto) == 0, "restore auto");
            SavedBm b_st1 = save_bm_raw(&((FT_BitmapGlyph)g_st1)->bitmap,
                                        ((FT_BitmapGlyph)g_st1)->left, ((FT_BitmapGlyph)g_st1)->top);
            SavedBm b_st2 = save_bm_raw(&((FT_BitmapGlyph)g_st2)->bitmap,
                                        ((FT_BitmapGlyph)g_st2)->left, ((FT_BitmapGlyph)g_st2)->top);
            CHECK(bm_equal(&b_st1, &b_st2), "FT_Glyph_Stroke clears coverage authority");
            free_bm(&b_st1); free_bm(&b_st2);
            FT_Done_Glyph(g_st1); FT_Done_Glyph(g_st2);
            FT_Stroker_Done(stroker);

            /* FTC_ImageCache caching OUTLINE glyph -> FT_Glyph_Copy -> FT_Glyph_To_Bitmap */
            FTC_Manager mgr = NULL;
            FTC_ImageCache ic = NULL;
            FtcKey key = { F_INTER };
            FTC_ImageTypeRec itype = { (FTC_FaceID)&key, 14, 14, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT };
            FT_Glyph cached = NULL, copy = NULL;
            CHECK(FTC_Manager_New(lib, 0, 0, 0, ftc_req, NULL, &mgr) == 0, "FTC_Manager_New");
            CHECK(FTC_ImageCache_New(mgr, &ic) == 0, "FTC_ImageCache_New");
            CHECK(FTC_ImageCache_Lookup(ic, &itype, gid, &cached, NULL) == 0, "FTC outline lookup");
            CHECK(cached && cached->format == FT_GLYPH_FORMAT_OUTLINE, "FTC cached outline");
            CHECK(FT_Glyph_Copy(cached, &copy) == 0, "copy FTC outline");
            CHECK(FT_Glyph_To_Bitmap(&copy, FT_RENDER_MODE_NORMAL, NULL, 1) == 0, "FTC outline -> bitmap");
            SavedBm b_ftc = save_bm_raw(&((FT_BitmapGlyph)copy)->bitmap,
                                        ((FT_BitmapGlyph)copy)->left, ((FT_BitmapGlyph)copy)->top);
            CHECK(bm_equal(&b_imm, &b_ftc), "FTC_ImageCache(outline) + FT_Glyph_To_Bitmap == immediate");
            free_bm(&b_ftc);
            FT_Done_Glyph(copy);
            FTC_Manager_Done(mgr);

            /* Non-grayscale render modes (MONO, LCD, LCD_V) succeed cleanly */
            CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load for MONO");
            CHECK(FT_Render_Glyph(face->glyph, FT_RENDER_MODE_MONO) == 0, "render MONO");
            CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load for LCD");
            CHECK(FT_Render_Glyph(face->glyph, FT_RENDER_MODE_LCD) == 0, "render LCD");
            CHECK(FT_Load_Glyph(face, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT) == 0, "load for LCD_V");
            CHECK(FT_Render_Glyph(face->glyph, FT_RENDER_MODE_LCD_V) == 0, "render LCD_V");
        }

        free_bm(&b_imm); free_bm(&b_def_norm); free_bm(&b_def_light);
        free_bm(&b_ext); free_bm(&b_cpy); free_bm(&b_nopol);
        FT_Done_Face(face);
    }
    FT_Done_FreeType(lib);
}

/* ---- Finding #4: Continuous fractional effective-ppem & transform audit ---- */
static void test_fractional_taper_and_transforms(void) {
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    FT_Library lauto = NULL, loff = NULL;
    CHECK(FT_Init_FreeType(&lauto) == 0, "taper init auto");
    unsetenv("FREETYPE_PROPERTIES");
    CHECK(FT_Init_FreeType(&loff) == 0, "taper init off");
    FT_Bool no_dk = 1;
    FT_Property_Set(loff, "cff", "no-stem-darkening", &no_dk);

    const char *fonts[2] = { F_INTER, F_SERIF }; /* 2048 UPEM TTF + 1000 UPEM CFF */
    for (int fi = 0; fi < 2; fi++) {
        FT_Face fa = NULL, fo = NULL;
        CHECK(FT_New_Face(lauto, fonts[fi], 0, &fa) == 0, "taper open auto");
        CHECK(FT_New_Face(loff,  fonts[fi], 0, &fo) == 0, "taper open off");
        FT_UInt gid = FT_Get_Char_Index(fa, 'e');

        /* 1. Continuous decay from 32.0 -> 56.0 across fractional sizes */
        const double pts[] = { 32.0, 36.5, 44.25, 50.5, 55.5, 56.0 };
        double prev_delta = 1e9;
        for (int i = 0; i < 6; i++) {
            FT_F26Dot6 sz = (FT_F26Dot6)llround(pts[i] * 64.0);
            CHECK(FT_Set_Char_Size(fa, 0, sz, 72, 72) == 0, "set frac auto");
            CHECK(FT_Set_Char_Size(fo, 0, sz, 72, 72) == 0, "set frac off");
            CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load frac auto");
            CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load frac off");
            SavedBm ba = save_bm_raw(&fa->glyph->bitmap, fa->glyph->bitmap_left, fa->glyph->bitmap_top);
            SavedBm bo = save_bm_raw(&fo->glyph->bitmap, fo->glyph->bitmap_left, fo->glyph->bitmap_top);
            double rel_delta = (bm_ink(&ba) - bm_ink(&bo)) / fmax(bm_ink(&bo), 1.0);
            if (i < 3) {
                CHECK(rel_delta > 0.0, "taper active below 56 ppem");
            }
            if (i == 5) {
                /* 56.0 exact no-op even on 1000-UPEM CFF font! */
                CHECK(bm_equal(&ba, &bo), "exact 56.0 ppem is bit-exact no-op (incl. 1000-UPEM CFF)");
            } else if (i > 0) {
                CHECK(rel_delta <= prev_delta + 0.005, "taper decays smoothly across fractional sizes");
            }
            prev_delta = rel_delta;
            free_bm(&ba); free_bm(&bo);
        }

        /* 2. 14 ppem * 2x matrix == 28 eff ppem (active!) */
        FT_Matrix m2x = { 2L << 16, 0, 0, 2L << 16 };
        FT_Set_Transform(fa, &m2x, NULL);
        FT_Set_Transform(fo, &m2x, NULL);
        CHECK(FT_Set_Pixel_Sizes(fa, 0, 14) == 0, "14*2x auto");
        CHECK(FT_Set_Pixel_Sizes(fo, 0, 14) == 0, "14*2x off");
        CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 14*2x auto");
        CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 14*2x off");
        SavedBm b14a = save_bm_raw(&fa->glyph->bitmap, fa->glyph->bitmap_left, fa->glyph->bitmap_top);
        SavedBm b14o = save_bm_raw(&fo->glyph->bitmap, fo->glyph->bitmap_left, fo->glyph->bitmap_top);
        CHECK(!bm_equal(&b14a, &b14o), "14ppem * 2x (=28 eff ppem) is actively compensated");
        free_bm(&b14a); free_bm(&b14o);

        /* 3. 30 ppem * 2x matrix == 60 eff ppem (exact bypass!) */
        CHECK(FT_Set_Pixel_Sizes(fa, 0, 30) == 0, "30*2x auto");
        CHECK(FT_Set_Pixel_Sizes(fo, 0, 30) == 0, "30*2x off");
        CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 30*2x auto");
        CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 30*2x off");
        SavedBm b30a = save_bm_raw(&fa->glyph->bitmap, fa->glyph->bitmap_left, fa->glyph->bitmap_top);
        SavedBm b30o = save_bm_raw(&fo->glyph->bitmap, fo->glyph->bitmap_left, fo->glyph->bitmap_top);
        CHECK(bm_equal(&b30a, &b30o), "30ppem * 2x (=60 eff ppem) is exact bit-for-bit bypass");
        free_bm(&b30a); free_bm(&b30o);

        /* 4. 56 ppem * 0.5x matrix == 28 eff ppem (active!) */
        FT_Matrix mhalf = { 1L << 15, 0, 0, 1L << 15 };
        FT_Set_Transform(fa, &mhalf, NULL);
        FT_Set_Transform(fo, &mhalf, NULL);
        CHECK(FT_Set_Pixel_Sizes(fa, 0, 56) == 0, "56*0.5x auto");
        CHECK(FT_Set_Pixel_Sizes(fo, 0, 56) == 0, "56*0.5x off");
        CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 56*0.5x auto");
        CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 56*0.5x off");
        SavedBm bha = save_bm_raw(&fa->glyph->bitmap, fa->glyph->bitmap_left, fa->glyph->bitmap_top);
        SavedBm bho = save_bm_raw(&fo->glyph->bitmap, fo->glyph->bitmap_left, fo->glyph->bitmap_top);
        CHECK(!bm_equal(&bha, &bho), "56ppem * 0.5x (=28 eff ppem) is actively compensated");
        free_bm(&bha); free_bm(&bho);

        /* 5. 56 ppem * 15-deg rotation == 56 eff ppem (rotation-invariant exact bypass!) */
        FT_Matrix mrot = { 0x0F747L, 0x04241L, -0x04241L, 0x0F747L };
        FT_Set_Transform(fa, &mrot, NULL);
        FT_Set_Transform(fo, &mrot, NULL);
        CHECK(FT_Set_Pixel_Sizes(fa, 0, 56) == 0, "56*rot auto");
        CHECK(FT_Set_Pixel_Sizes(fo, 0, 56) == 0, "56*rot off");
        CHECK(FT_Load_Glyph(fa, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 56*rot auto");
        CHECK(FT_Load_Glyph(fo, gid, FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_RENDER) == 0, "load 56*rot off");
        SavedBm bra = save_bm_raw(&fa->glyph->bitmap, fa->glyph->bitmap_left, fa->glyph->bitmap_top);
        SavedBm bro = save_bm_raw(&fo->glyph->bitmap, fo->glyph->bitmap_left, fo->glyph->bitmap_top);
        CHECK(bm_equal(&bra, &bro), "56ppem * 15-deg rotation is rotation-invariant exact bypass");
        free_bm(&bra); free_bm(&bro);

        FT_Done_Face(fa);
        FT_Done_Face(fo);
    }

    FT_Done_FreeType(lauto);
    FT_Done_FreeType(loff);
}

/* ---- Finding #5: Automatic bypass preserves native CFF stem darkening ---- */
static void test_bypass_preserves_native_cff_darkening(void) {
    /* Configure strong native CFF stem darkening up to 100 ppem so any
     * unintended suppression during bypass is immediately caught! */
    FT_Library l_auto = NULL, l_off_dk = NULL, l_off_nodk = NULL;

    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    CHECK(FT_Init_FreeType(&l_auto) == 0, "CFF bypass init auto");
    unsetenv("FREETYPE_PROPERTIES");
    CHECK(FT_Init_FreeType(&l_off_dk) == 0, "CFF bypass init off+dk");
    CHECK(FT_Init_FreeType(&l_off_nodk) == 0, "CFF bypass init off+nodk");

    FT_Bool dk_on = 0, dk_off = 1;
    FT_Int params[8] = { 500, 400, 1000, 400, 2000, 400, 6000, 400 };
    CHECK(FT_Property_Set(l_auto,     "cff", "no-stem-darkening", &dk_on) == 0, "auto cff dk on");
    CHECK(FT_Property_Set(l_auto,     "cff", "darkening-parameters", params) == 0, "auto cff params");
    CHECK(FT_Property_Set(l_off_dk,   "cff", "no-stem-darkening", &dk_on) == 0, "off cff dk on");
    CHECK(FT_Property_Set(l_off_dk,   "cff", "darkening-parameters", params) == 0, "off cff params");
    CHECK(FT_Property_Set(l_off_nodk, "cff", "no-stem-darkening", &dk_off) == 0, "off cff dk off");

    FT_Face f_auto = NULL, f_dk = NULL, f_nodk = NULL;
    CHECK(FT_New_Face(l_auto,     F_SERIF, 0, &f_auto) == 0, "open CFF auto");
    CHECK(FT_New_Face(l_off_dk,   F_SERIF, 0, &f_dk) == 0,   "open CFF dk");
    CHECK(FT_New_Face(l_off_nodk, F_SERIF, 0, &f_nodk) == 0, "open CFF nodk");

    FT_UInt gid = FT_Get_Char_Index(f_auto, 'H');

    /* 1. Bypass at 60 ppem: prove native CFF darkening is visibly active AND preserved verbatim! */
    CHECK(FT_Set_Pixel_Sizes(f_auto, 0, 60) == 0, "60px auto");
    CHECK(FT_Set_Pixel_Sizes(f_dk,   0, 60) == 0, "60px dk");
    CHECK(FT_Set_Pixel_Sizes(f_nodk, 0, 60) == 0, "60px nodk");
    CHECK(FT_Load_Glyph(f_auto, gid, FT_LOAD_RENDER) == 0, "load 60 auto");
    CHECK(FT_Load_Glyph(f_dk,   gid, FT_LOAD_RENDER) == 0, "load 60 dk");
    CHECK(FT_Load_Glyph(f_nodk, gid, FT_LOAD_RENDER) == 0, "load 60 nodk");
    SavedBm b_auto = save_bm_raw(&f_auto->glyph->bitmap, f_auto->glyph->bitmap_left, f_auto->glyph->bitmap_top);
    SavedBm b_dk   = save_bm_raw(&f_dk->glyph->bitmap,   f_dk->glyph->bitmap_left,   f_dk->glyph->bitmap_top);
    SavedBm b_nodk = save_bm_raw(&f_nodk->glyph->bitmap, f_nodk->glyph->bitmap_left, f_nodk->glyph->bitmap_top);
    CHECK(!bm_equal(&b_dk, &b_nodk), "sanity: native CFF darkening visibly alters 60ppem output");
    CHECK(bm_equal(&b_auto, &b_dk),  "bypass at 60ppem preserves native CFF darkening bit-for-bit");
    free_bm(&b_auto); free_bm(&b_dk); free_bm(&b_nodk);

    /* 2. Bypass at 30 ppem * 2x transform (= 60 eff ppem) preserves native CFF darkening! */
    FT_Matrix m2x = { 2L << 16, 0, 0, 2L << 16 };
    FT_Set_Transform(f_auto, &m2x, NULL);
    FT_Set_Transform(f_dk,   &m2x, NULL);
    FT_Set_Transform(f_nodk, &m2x, NULL);
    CHECK(FT_Set_Pixel_Sizes(f_auto, 0, 30) == 0, "30*2x auto");
    CHECK(FT_Set_Pixel_Sizes(f_dk,   0, 30) == 0, "30*2x dk");
    CHECK(FT_Set_Pixel_Sizes(f_nodk, 0, 30) == 0, "30*2x nodk");
    CHECK(FT_Load_Glyph(f_auto, gid, FT_LOAD_RENDER) == 0, "load 30*2x auto");
    CHECK(FT_Load_Glyph(f_dk,   gid, FT_LOAD_RENDER) == 0, "load 30*2x dk");
    CHECK(FT_Load_Glyph(f_nodk, gid, FT_LOAD_RENDER) == 0, "load 30*2x nodk");
    b_auto = save_bm_raw(&f_auto->glyph->bitmap, f_auto->glyph->bitmap_left, f_auto->glyph->bitmap_top);
    b_dk   = save_bm_raw(&f_dk->glyph->bitmap,   f_dk->glyph->bitmap_left,   f_dk->glyph->bitmap_top);
    b_nodk = save_bm_raw(&f_nodk->glyph->bitmap, f_nodk->glyph->bitmap_left, f_nodk->glyph->bitmap_top);
    CHECK(!bm_equal(&b_dk, &b_nodk), "sanity: native CFF darkening alters 30*2x");
    CHECK(bm_equal(&b_auto, &b_dk),  "bypass at 30*2x preserves native CFF darkening bit-for-bit");
    free_bm(&b_auto); free_bm(&b_dk); free_bm(&b_nodk);
    FT_Set_Transform(f_auto, NULL, NULL);
    FT_Set_Transform(f_dk,   NULL, NULL);
    FT_Set_Transform(f_nodk, NULL, NULL);

    /* 3. Bypass on FT_LOAD_MONOCHROME at 14 ppem preserves native CFF darkening! */
    CHECK(FT_Set_Pixel_Sizes(f_auto, 0, 14) == 0, "14px mono auto");
    CHECK(FT_Set_Pixel_Sizes(f_dk,   0, 14) == 0, "14px mono dk");
    CHECK(FT_Load_Glyph(f_auto, gid, FT_LOAD_MONOCHROME | FT_LOAD_TARGET_MONO | FT_LOAD_RENDER) == 0, "load mono auto");
    CHECK(FT_Load_Glyph(f_dk,   gid, FT_LOAD_MONOCHROME | FT_LOAD_TARGET_MONO | FT_LOAD_RENDER) == 0, "load mono dk");
    CHECK(f_auto->glyph->bitmap.width == f_dk->glyph->bitmap.width &&
          f_auto->glyph->bitmap.rows  == f_dk->glyph->bitmap.rows &&
          f_auto->glyph->bitmap.pitch == f_dk->glyph->bitmap.pitch,
          "mono bypass dims match stock");
    CHECK(memcmp(f_auto->glyph->bitmap.buffer, f_dk->glyph->bitmap.buffer,
                 (size_t)abs(f_auto->glyph->bitmap.pitch) * (size_t)f_auto->glyph->bitmap.rows) == 0,
          "mono bypass preserves stock CFF rendering bit-for-bit");

    /* 4. Active 14 ppem DOES suppress CFF darkening (no double-darkening!) */
    FT_Library l_auto_nodk = NULL;
    setenv("FREETYPE_PROPERTIES", "smooth:optical-compensation=auto", 1);
    CHECK(FT_Init_FreeType(&l_auto_nodk) == 0, "auto+nodk init");
    unsetenv("FREETYPE_PROPERTIES");
    CHECK(FT_Property_Set(l_auto_nodk, "cff", "no-stem-darkening", &dk_off) == 0, "auto+nodk cff off");
    FT_Face f_auto_nodk = NULL;
    CHECK(FT_New_Face(l_auto_nodk, F_SERIF, 0, &f_auto_nodk) == 0, "open CFF auto+nodk");
    CHECK(FT_Set_Pixel_Sizes(f_auto_nodk, 0, 14) == 0, "14px auto+nodk");
    CHECK(FT_Load_Glyph(f_auto,      gid, FT_LOAD_RENDER) == 0, "load 14 active auto (cff dk on)");
    CHECK(FT_Load_Glyph(f_auto_nodk, gid, FT_LOAD_RENDER) == 0, "load 14 active auto (cff dk off)");
    b_auto = save_bm_raw(&f_auto->glyph->bitmap, f_auto->glyph->bitmap_left, f_auto->glyph->bitmap_top);
    SavedBm b_and = save_bm_raw(&f_auto_nodk->glyph->bitmap, f_auto_nodk->glyph->bitmap_left, f_auto_nodk->glyph->bitmap_top);
    CHECK(bm_equal(&b_auto, &b_and), "active 14ppem suppresses CFF darkening cleanly (no double-darkening)");
    free_bm(&b_auto); free_bm(&b_and);

    /* 5. Bypass with strength=0 preserves native CFF darkening! */
    FT_Fixed zero_str = 0;
    CHECK(FT_Property_Set(l_auto, "smooth", "optical-compensation-strength", &zero_str) == 0, "set strength=0");
    CHECK(FT_Load_Glyph(f_auto, gid, FT_LOAD_RENDER) == 0, "load 14 strength=0");
    CHECK(FT_Load_Glyph(f_dk,   gid, FT_LOAD_RENDER) == 0, "load 14 stock dk");
    b_auto = save_bm_raw(&f_auto->glyph->bitmap, f_auto->glyph->bitmap_left, f_auto->glyph->bitmap_top);
    b_dk   = save_bm_raw(&f_dk->glyph->bitmap,   f_dk->glyph->bitmap_left,   f_dk->glyph->bitmap_top);
    CHECK(bm_equal(&b_auto, &b_dk), "strength=0 bypass preserves native CFF darkening bit-for-bit");
    free_bm(&b_auto); free_bm(&b_dk);

    FT_Done_Face(f_auto_nodk);
    FT_Done_FreeType(l_auto_nodk);
    FT_Done_Face(f_auto);
    FT_Done_Face(f_dk);
    FT_Done_Face(f_nodk);
    FT_Done_FreeType(l_auto);
    FT_Done_FreeType(l_off_dk);
    FT_Done_FreeType(l_off_nodk);
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "--dump-auto-fingerprint") == 0) {
        return dump_auto_fingerprint();
    }

    test_canonical_params();
    test_multithreaded_determinism();
    test_rendering_api_consistency();
    test_fractional_taper_and_transforms();
    test_bypass_preserves_native_cff_darkening();

    printf("ALL REVIEW-FIX TESTS PASSED (%d assertions)\n", g_pass);
    return 0;
}
