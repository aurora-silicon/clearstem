/*
 * Emit exact HarfBuzz-shaped glyph IDs for the 69-face corpus manifest so
 * FreeType and Skrifa evaluate the exact same glyph IDs, font binaries,
 * face indices, and variation coordinates.
 *
 * Uses the exact same SCRIPTS[] table and shape_unique_glyphs() logic as
 * research/font-corpus/corpus_bench.c.
 */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_TRUETYPE_TABLES_H
#include FT_MULTIPLE_MASTERS_H
#include FT_FONT_FORMATS_H

#include <hb.h>
#include <hb-ft.h>

#define MAX_GLYPHS 24

typedef struct {
    const char *script;
    hb_script_t hb_script;
    hb_direction_t hb_dir;
    const char *sample_utf8;
    const char *counters_utf8;
} ScriptSpec;

static const ScriptSpec SCRIPTS[] = {
    { "latin",      HB_SCRIPT_LATIN,      HB_DIRECTION_LTR, "HeanogsmRM",         "eoag8Bdp" },
    { "cyrillic",   HB_SCRIPT_CYRILLIC,   HB_DIRECTION_LTR, "НеаногсмРМ",         "еоавфд" },
    { "greek",      HB_SCRIPT_GREEK,      HB_DIRECTION_LTR, "ΗεανογσμΡΜ",         "οαθδφρ" },
    { "arabic",     HB_SCRIPT_ARABIC,     HB_DIRECTION_RTL, "المعرفة والكتابة",   "موهقف" },
    { "hebrew",     HB_SCRIPT_HEBREW,     HB_DIRECTION_RTL, "שלום עולם טוב",      "סםטפ" },
    { "devanagari", HB_SCRIPT_DEVANAGARI, HB_DIRECTION_LTR, "हिन्दी व्याकरण",      "कगपबमव" },
    { "bengali",    HB_SCRIPT_BENGALI,    HB_DIRECTION_LTR, "বাংলা সাহিত্য",       "কবমভ" },
    { "gujarati",   HB_SCRIPT_GUJARATI,   HB_DIRECTION_LTR, "ગુજરાતી ભાષા",       "કપબમ" },
    { "tamil",      HB_SCRIPT_TAMIL,      HB_DIRECTION_LTR, "தமிழ் மொழி",          "கதபம" },
    { "thai",       HB_SCRIPT_THAI,       HB_DIRECTION_LTR, "ภาษาไทยสวยงาม",      "กขดนมอ" },
    { "armenian",   HB_SCRIPT_ARMENIAN,   HB_DIRECTION_LTR, "Հայերեն գիրք",       "աբդօ" },
    { "georgian",   HB_SCRIPT_GEORGIAN,   HB_DIRECTION_LTR, "ქართული ენა",        "აბდო" },
    { "cjk",        HB_SCRIPT_HAN,        HB_DIRECTION_LTR, "永国電愛鬱漢語文字明", "国電日口目明" },
};

static const ScriptSpec *find_script(const char *name) {
    size_t n = sizeof(SCRIPTS) / sizeof(SCRIPTS[0]);
    for (size_t i = 0; i < n; i++) {
        if (strcmp(SCRIPTS[i].script, name) == 0) return &SCRIPTS[i];
    }
    return &SCRIPTS[0];
}

static int shape_unique_glyphs(FT_Face face, const ScriptSpec *ss, const char *utf8,
                               FT_UInt *out_gids, int max_gids) {
    FT_Set_Pixel_Sizes(face, 0, 16);
    hb_font_t *hb_font = hb_ft_font_create_referenced(face);
    hb_buffer_t *buf = hb_buffer_create();
    hb_buffer_set_direction(buf, ss->hb_dir);
    hb_buffer_set_script(buf, ss->hb_script);
    hb_buffer_add_utf8(buf, utf8, -1, 0, -1);
    hb_shape(hb_font, buf, NULL, 0);

    unsigned int count = 0;
    hb_glyph_info_t *info = hb_buffer_get_glyph_infos(buf, &count);
    int n = 0;
    for (unsigned int i = 0; i < count && n < max_gids; i++) {
        FT_UInt gi = info[i].codepoint;
        if (gi == 0) continue;
        if (FT_Load_Glyph(face, gi, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP) != 0) continue;
        if (face->glyph->outline.n_points == 0) continue;
        int dup = 0;
        for (int j = 0; j < n; j++) {
            if (out_gids[j] == gi) { dup = 1; break; }
        }
        if (!dup) out_gids[n++] = gi;
    }

    hb_buffer_destroy(buf);
    hb_font_destroy(hb_font);
    return n;
}

static int detect_weight(FT_Face face, int wght_override) {
    if (wght_override > 0) return wght_override;
    TT_OS2 *os2 = (TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    if (os2 && os2->usWeightClass >= 100 && os2->usWeightClass <= 1000) {
        return (int)os2->usWeightClass;
    }
    return (face->style_flags & FT_STYLE_FLAG_BOLD) ? 700 : 400;
}

static int has_tt_bytecode(FT_Face face) {
    FT_ULong len = 0;
    if (FT_Load_Sfnt_Table(face, FT_MAKE_TAG('f','p','g','m'), 0, NULL, &len) == 0 && len > 0)
        return 1;
    if (FT_Load_Sfnt_Table(face, FT_MAKE_TAG('p','r','e','p'), 0, NULL, &len) == 0 && len > 0)
        return 1;
    return 0;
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

int main(int argc, char **argv) {
    if (argc < 3) {
        fprintf(stderr, "usage: %s manifest.tsv shaped_glyphs.tsv\n", argv[0]);
        return 1;
    }

    FT_Library lib;
    if (FT_Init_FreeType(&lib) != 0) return 2;

    FILE *mf = fopen(argv[1], "r");
    FILE *out = fopen(argv[2], "w");
    if (!mf || !out) return 3;

    fprintf(out, "id\tpath\tface_index\twght_override\tcategory\tscript\tlabel\tdriver\thas_bytecode\tweight\tsample_gids\tcounter_gids\n");

    char line[4096];
    int line_no = 0, faces_done = 0;
    while (fgets(line, sizeof(line), mf)) {
        line_no++;
        if (line_no == 1) continue;
        char *nl = strchr(line, '\n');
        if (nl) *nl = '\0';
        if (line[0] == '\0') continue;

        char *cols[9] = {0};
        char *p = line;
        for (int c = 0; c < 9; c++) {
            cols[c] = p;
            char *tab = strchr(p, '\t');
            if (tab) { *tab = '\0'; p = tab + 1; }
            else break;
        }
        if (!cols[0] || !cols[1] || !cols[5] || !cols[6]) continue;

        const char *fid      = cols[0];
        const char *fpath    = cols[1];
        long        fidx     = strtol(cols[2], NULL, 10);
        int         wght_ovr = (int)strtol(cols[3], NULL, 10);
        const char *cat      = cols[4];
        const char *script   = cols[5];
        const char *label    = cols[6];

        FT_Face face = NULL;
        if (FT_New_Face(lib, fpath, fidx, &face) != 0) continue;
        apply_wght_axis(face, wght_ovr);

        const char *drv = FT_Get_Font_Format(face);
        if (!drv) drv = "unknown";
        int bytecode = has_tt_bytecode(face);
        int weight = detect_weight(face, wght_ovr);
        const ScriptSpec *ss = find_script(script);

        FT_UInt gids[MAX_GLYPHS];
        int ngids = shape_unique_glyphs(face, ss, ss->sample_utf8, gids, 12);
        if (ngids < 4) {
            FT_Done_Face(face);
            continue;
        }
        FT_UInt cgids[MAX_GLYPHS];
        int ncgids = shape_unique_glyphs(face, ss, ss->counters_utf8, cgids, 10);

        fprintf(out, "%s\t%s\t%ld\t%d\t%s\t%s\t%s\t%s\t%d\t%d\t",
                fid, fpath, fidx, wght_ovr, cat, script, label, drv, bytecode, weight);
        for (int i = 0; i < ngids; i++) {
            fprintf(out, "%s%u", i ? "," : "", gids[i]);
        }
        fputc('\t', out);
        for (int i = 0; i < ncgids; i++) {
            fprintf(out, "%s%u", i ? "," : "", cgids[i]);
        }
        fputc('\n', out);

        faces_done++;
        FT_Done_Face(face);
    }

    fclose(mf);
    fclose(out);
    FT_Done_FreeType(lib);
    printf("Emitted shaped glyph IDs for %d faces to %s\n", faces_done, argv[2]);
    return 0;
}
