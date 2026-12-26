/*
 * FreeType Isolation & Pixel-Dump Helper
 *
 * 1) Mode `iso`: Given a font path, face_index, wght_override, ppem, and comma-separated
 *    glyph IDs, dumps FreeType hintless outlines (exact 26.6 float path commands M/L/Q/C/Z)
 *    AND FreeType ftgrays bitmaps (with width, height, left, top, hex pixels) for dx=0,0.25,0.5,0.75.
 *    Allows exact Scaler vs Rasterizer isolation when compared against Skrifa + Zeno.
 *
 * 2) Mode `grid`: Given a font path, face_index, wght_override, ppem, and comma-separated
 *    glyph IDs, renders all 4 FreeType modes (ft_native, ft_autohint, ft_hintless, ft_clearstem)
 *    and emits exact bitmap metrics + hex pixel rows for side-by-side PNG grid composition.
 */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_DRIVER_H
#include FT_MODULE_H
#include FT_OUTLINE_H
#include FT_MULTIPLE_MASTERS_H

static void check_prop_set(FT_Library lib, const char *mod, const char *prop,
                           const void *val, int required) {
    FT_Error err = FT_Property_Set(lib, mod, prop, val);
    if (err == 0) return;
    if (!required && (err == FT_Err_Missing_Module || err == FT_Err_Missing_Property ||
                      err == FT_Err_Unimplemented_Feature)) {
        return;
    }
    fprintf(stderr, "FATAL: FT_Property_Set(%s, %s) failed: 0x%x\n", mod, prop, (unsigned)err);
    exit(4);
}

static void set_mode_props(FT_Library lib, int mode, FT_Int32 *out_flags) {
    FT_Bool no_darken = (mode == 3) ? 0 : 1;
    check_prop_set(lib, "truetype",   "no-stem-darkening", &no_darken, 1);
    check_prop_set(lib, "cff",        "no-stem-darkening", &no_darken, 1);
    check_prop_set(lib, "autofitter", "no-stem-darkening", &no_darken, 1);
    check_prop_set(lib, "type1",      "no-stem-darkening", &no_darken, 0);
    check_prop_set(lib, "t1cid",      "no-stem-darkening", &no_darken, 0);

    switch (mode) {
        case 0: *out_flags = FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP; break;
        case 1: *out_flags = FT_LOAD_FORCE_AUTOHINT | FT_LOAD_TARGET_LIGHT | FT_LOAD_NO_BITMAP; break;
        case 2: *out_flags = FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP; break;
        case 3: *out_flags = FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP; break;
        default: *out_flags = FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP; break;
    }
}

static void apply_wght_axis(FT_Face face, int wght_override) {
    if (wght_override <= 0) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed *coords = calloc(mm->num_axis, sizeof(FT_Fixed));
    if (!coords) { FT_Done_MM_Var(face->glyph->library, mm); return; }
    for (FT_UInt i = 0; i < mm->num_axis; i++) {
        coords[i] = mm->axis[i].def;
        if (mm->axis[i].tag == FT_MAKE_TAG('w','g','h','t')) {
            FT_Fixed v = (FT_Fixed)(wght_override << 16);
            if (v < mm->axis[i].minimum) v = mm->axis[i].minimum;
            if (v > mm->axis[i].maximum) v = mm->axis[i].maximum;
            coords[i] = v;
        }
    }
    FT_Set_Var_Design_Coordinates(face, mm->num_axis, coords);
    free(coords);
    FT_Done_MM_Var(face->glyph->library, mm);
}

static int emit_move_to(const FT_Vector *to, void *user) {
    FILE *f = (FILE *)user;
    fprintf(f, "M %.6f %.6f;", (double)to->x / 64.0, (double)to->y / 64.0);
    return 0;
}
static int emit_line_to(const FT_Vector *to, void *user) {
    FILE *f = (FILE *)user;
    fprintf(f, "L %.6f %.6f;", (double)to->x / 64.0, (double)to->y / 64.0);
    return 0;
}
static int emit_conic_to(const FT_Vector *ctrl, const FT_Vector *to, void *user) {
    FILE *f = (FILE *)user;
    fprintf(f, "Q %.6f %.6f %.6f %.6f;",
            (double)ctrl->x / 64.0, (double)ctrl->y / 64.0,
            (double)to->x / 64.0, (double)to->y / 64.0);
    return 0;
}
static int emit_cubic_to(const FT_Vector *c1, const FT_Vector *c2, const FT_Vector *to, void *user) {
    FILE *f = (FILE *)user;
    fprintf(f, "C %.6f %.6f %.6f %.6f %.6f %.6f;",
            (double)c1->x / 64.0, (double)c1->y / 64.0,
            (double)c2->x / 64.0, (double)c2->y / 64.0,
            (double)to->x / 64.0, (double)to->y / 64.0);
    return 0;
}

static void dump_bitmap_hex(FILE *f, const FT_Bitmap *bm) {
    int w = (int)bm->width, h = (int)bm->rows;
    for (int y = 0; y < h; y++) {
        const uint8_t *row = bm->buffer + y * abs(bm->pitch);
        for (int x = 0; x < w; x++) {
            fprintf(f, "%02x", row[x]);
        }
    }
}

static int parse_gids(const char *s, FT_UInt *out, int max_n) {
    int n = 0;
    const char *p = s;
    while (*p && n < max_n) {
        char *end = NULL;
        unsigned long v = strtoul(p, &end, 10);
        if (end == p) break;
        out[n++] = (FT_UInt)v;
        p = (*end == ',') ? (end + 1) : end;
    }
    return n;
}

int main(int argc, char **argv) {
    if (argc < 7) {
        fprintf(stderr, "usage: %s <iso|grid> font_path face_index wght ppem gid1,gid2,...\n", argv[0]);
        return 1;
    }
    const char *cmd = argv[1];
    const char *fpath = argv[2];
    long fidx = strtol(argv[3], NULL, 10);
    int wght = (int)strtol(argv[4], NULL, 10);
    int ppem = (int)strtol(argv[5], NULL, 10);
    FT_UInt gids[64];
    int ngids = parse_gids(argv[6], gids, 64);

    FT_Library lib;
    if (FT_Init_FreeType(&lib) != 0) return 2;
    FT_Face face = NULL;
    if (FT_New_Face(lib, fpath, fidx, &face) != 0) return 3;
    apply_wght_axis(face, wght);
    FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);

    if (strcmp(cmd, "iso") == 0) {
        FT_Int32 flags = 0;
        set_mode_props(lib, 2 /* hintless */, &flags);
        FT_Outline_Funcs funcs = { emit_move_to, emit_line_to, emit_conic_to, emit_cubic_to, 0, 0 };
        const FT_Pos shifts[4] = { 0, 16, 32, 48 };
        for (int i = 0; i < ngids; i++) {
            FT_Set_Transform(face, NULL, NULL);
            if (FT_Load_Glyph(face, gids[i], flags) != 0) continue;
            printf("OUTLINE\t%u\t%.6f\t", gids[i], (double)face->glyph->linearHoriAdvance / 65536.0);
            FT_Outline_Decompose(&face->glyph->outline, &funcs, stdout);
            printf("\n");

            for (int s = 0; s < 4; s++) {
                FT_Vector delta = { shifts[s], 0 };
                FT_Set_Transform(face, NULL, &delta);
                if (FT_Load_Glyph(face, gids[i], flags | FT_LOAD_RENDER) != 0) continue;
                FT_Bitmap *bm = &face->glyph->bitmap;
                printf("BMP\t%u\t%d\t%d\t%d\t%u\t%u\t%.6f\t",
                       gids[i], s, face->glyph->bitmap_left, face->glyph->bitmap_top,
                       bm->width, bm->rows, (double)face->glyph->advance.x / 64.0);
                dump_bitmap_hex(stdout, bm);
                printf("\n");
            }
        }
    } else if (strcmp(cmd, "grid") == 0) {
        const char *mnames[4] = { "ft_native", "ft_autohint", "ft_hintless", "ft_clearstem" };
        for (int m = 0; m < 4; m++) {
            FT_Int32 flags = 0;
            set_mode_props(lib, m, &flags);
            FT_Set_Transform(face, NULL, NULL);
            for (int i = 0; i < ngids; i++) {
                if (FT_Load_Glyph(face, gids[i], flags | FT_LOAD_RENDER) != 0) continue;
                FT_Bitmap *bm = &face->glyph->bitmap;
                printf("GRID\t%s\t%u\t%d\t%d\t%u\t%u\t%.6f\t",
                       mnames[m], gids[i], face->glyph->bitmap_left, face->glyph->bitmap_top,
                       bm->width, bm->rows, (double)face->glyph->advance.x / 64.0);
                dump_bitmap_hex(stdout, bm);
                printf("\n");
            }
        }
    }

    FT_Done_Face(face);
    FT_Done_FreeType(lib);
    return 0;
}
