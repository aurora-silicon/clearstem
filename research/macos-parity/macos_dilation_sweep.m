/*
 * macOS CoreGraphics / CoreText Empirical Optical Dilation Characterization Suite
 *
 * Compiles cleanly on macOS with zero warnings (works with or without -fobjc-arc):
 *   clang -O2 -Wall -Wextra \
 *     -framework CoreText -framework CoreGraphics \
 *     -framework Foundation -framework CoreFoundation \
 *     macos_dilation_sweep.m -o macos_dilation_sweep
 *
 * Sweeps:
 *   - AppleFontSmoothing levels 0..3 (fresh process per level via run_macos_sweep.sh)
 *     x CGContextSetShouldSmoothFonts(true/false) in-process
 *   - Physical rasterization sizes 6..64 ppem (31 sizes: 6..28 step 1, 30, 32, 36, 40, 44, 48, 56, 64)
 *   - Variable font weights 100..900 via kCTFontVariationAttribute ('wght')
 *   - Font styles: variable sans, regular sans, bold sans, serif, monospace, optional CJK/Arabic
 *   - Independent horizontal vs. vertical stem thickness (I, H, T, L, n, -, _, =, H_bar, E, T_bar, L_bar),
 *     diagonal/curved strokes (v, x, o), and interior counter preservation / luminance (e, a, o, g, 8, B)
 *   - Rendering contexts: alpha_only, srgb_bow, srgb_wob, srgb_blue (#007AFF), linear_bow, linear_wob
 *     with explicit alpha_only vs. linear_bow pixel diff (both nosmooth and smooth)
 *   - Fractional glyph origins (1/16 px on 12,14,16,24 ppem; 1/8 px on 10,18,20,32 ppem)
 *     x ShouldSubpixelPositionFonts x ShouldSubpixelQuantizeFonts x smooth
 *
 * Outputs (in --out-dir):
 *   - dilation_sweep.csv
 *   - stem_hv_sweep.csv
 *   - context_comparison.csv
 *   - subpixel_sweep.csv
 *   - provenance_level_<L>.json
 */

#import <Foundation/Foundation.h>
#import <CoreFoundation/CoreFoundation.h>
#import <CoreText/CoreText.h>
#import <CoreGraphics/CoreGraphics.h>
#include <CommonCrypto/CommonDigest.h>

#include <sys/stat.h>
#include <sys/sysctl.h>
#include <sys/utsname.h>
#include <errno.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* 31 physical ppem sizes: dense 6..28 (step 1) + 30, 32, 36, 40, 44, 48, 56, 64 */
static const int SWEEP_SIZES[] = {
    6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
    24, 25, 26, 27, 28, 30, 32, 36, 40, 44, 48, 56, 64
};
static const int NUM_SWEEP_SIZES = (int)(sizeof(SWEEP_SIZES) / sizeof(SWEEP_SIZES[0]));

/* Context comparison sizes (covers tiny, UI, Retina, display) */
static const int CTX_SIZES[] = { 8, 10, 12, 14, 16, 18, 20, 24, 32, 48, 64 };
static const int NUM_CTX_SIZES = (int)(sizeof(CTX_SIZES) / sizeof(CTX_SIZES[0]));

/* Subpixel phase sweep sizes */
static const int SUBPX_SIZES_16[] = { 12, 14, 16, 24 };
static const int NUM_SUBPX_SIZES_16 = (int)(sizeof(SUBPX_SIZES_16) / sizeof(SUBPX_SIZES_16[0]));
static const int SUBPX_SIZES_8[] = { 10, 18, 20, 32 };
static const int NUM_SUBPX_SIZES_8 = (int)(sizeof(SUBPX_SIZES_8) / sizeof(SUBPX_SIZES_8[0]));

static const int WGHT_SWEEP[] = { 100, 200, 300, 400, 500, 600, 700, 800, 900 };
static const int NUM_WGHT_SWEEP = (int)(sizeof(WGHT_SWEEP) / sizeof(WGHT_SWEEP[0]));

#define MAX_FONTS 32
#define MAX_WGHTS 16
#define MAX_ML_GLYPHS 16

typedef struct {
    char id[64];
    char style[32];
    char script[32];
    char path[1024];
    int face_index;
    int wghts[MAX_WGHTS];
    int n_wghts;
    char sha256[65];
    char ps_name[128];
    char family_name[128];
    unsigned int units_per_em;
    int has_wght_axis;
    double wght_min;
    double wght_max;
    double wght_default;
    double verified_wght_700;
} FontSpec;

typedef enum {
    CTX_ALPHA_ONLY = 0,
    CTX_LINEAR_BOW = 1,
    CTX_LINEAR_WOB = 2,
    CTX_SRGB_BOW   = 3,
    CTX_SRGB_WOB   = 4,
    CTX_SRGB_BLUE  = 5,
    CTX_COUNT      = 6
} RenderCtxKind;

static const char *CTX_NAMES[CTX_COUNT] = {
    "alpha_only",
    "linear_bow",
    "linear_wob",
    "srgb_bow",
    "srgb_wob",
    "srgb_blue"
};

typedef struct {
    int width;
    int height;
    int origin_x;
    int origin_y;
    uint8_t *cov;       /* Normalized ink coverage 0..255 */
    int max_rgb_chroma; /* Max |R-G| or |G-B| on gray RGB contexts (detects LCD subpixel vs gray) */
} CoverageBmp;

typedef struct {
    int x0, y0, x1, y1;
    int valid;
} BBox;

typedef enum {
    MEAS_VERT_I = 0,
    MEAS_VERT_H,
    MEAS_VERT_T,
    MEAS_VERT_L,
    MEAS_VERT_n,
    MEAS_HORIZ_HYPHEN,
    MEAS_HORIZ_UNDER,
    MEAS_HORIZ_EQUAL,
    MEAS_HORIZ_H_BAR,
    MEAS_HORIZ_E,
    MEAS_HORIZ_T_BAR,
    MEAS_HORIZ_L_BAR,
    MEAS_CURVED_o_V,
    MEAS_CURVED_o_H,
    MEAS_DIAG_v,
    MEAS_DIAG_x,
    MEAS_COUNTER_e,
    MEAS_COUNTER_a,
    MEAS_COUNTER_o,
    MEAS_COUNTER_g,
    MEAS_COUNTER_8,
    MEAS_COUNTER_B,
    MEAS_COUNT
} LatinMeasureKind;

typedef struct {
    LatinMeasureKind kind;
    UniChar ch;
    const char *tag;
    const char *orientation;
} LatinMeasureSpec;

static const LatinMeasureSpec LATIN_SPECS[MEAS_COUNT] = {
    { MEAS_VERT_I,       'I', "I",     "vertical"   },
    { MEAS_VERT_H,       'H', "H",     "vertical"   },
    { MEAS_VERT_T,       'T', "T",     "vertical"   },
    { MEAS_VERT_L,       'L', "L",     "vertical"   },
    { MEAS_VERT_n,       'n', "n",     "vertical"   },
    { MEAS_HORIZ_HYPHEN, '-', "-",     "horizontal" },
    { MEAS_HORIZ_UNDER,  '_', "_",     "horizontal" },
    { MEAS_HORIZ_EQUAL,  '=', "=",     "horizontal" },
    { MEAS_HORIZ_H_BAR,  'H', "H_bar", "horizontal" },
    { MEAS_HORIZ_E,      'E', "E",     "horizontal" },
    { MEAS_HORIZ_T_BAR,  'T', "T_bar", "horizontal" },
    { MEAS_HORIZ_L_BAR,  'L', "L_bar", "horizontal" },
    { MEAS_CURVED_o_V,   'o', "o_v",   "curved_v"   },
    { MEAS_CURVED_o_H,   'o', "o_h",   "curved_h"   },
    { MEAS_DIAG_v,       'v', "v",     "diagonal"   },
    { MEAS_DIAG_x,       'x', "x",     "diagonal"   },
    { MEAS_COUNTER_e,    'e', "e",     "counter"    },
    { MEAS_COUNTER_a,    'a', "a",     "counter"    },
    { MEAS_COUNTER_o,    'o', "o",     "counter"    },
    { MEAS_COUNTER_g,    'g', "g",     "counter"    },
    { MEAS_COUNTER_8,    '8', "8",     "counter"    },
    { MEAS_COUNTER_B,    'B', "B",     "counter"    },
};

/* ---------------- Utility helpers ---------------- */

static void cfstring_to_cstr(CFStringRef s, char *buf, size_t cap) {
    if (!buf || cap == 0) return;
    buf[0] = '\0';
    if (!s) return;
    if (!CFStringGetCString(s, buf, (CFIndex)cap, kCFStringEncodingUTF8)) {
        CFRange r = CFRangeMake(0, CFStringGetLength(s));
        CFIndex used = 0;
        CFStringGetBytes(s, r, kCFStringEncodingUTF8, '?', false,
                         (UInt8 *)buf, (CFIndex)(cap - 1), &used);
        buf[used] = '\0';
    }
}

static void format_cfpref(CFPropertyListRef obj, char *buf, size_t cap) {
    if (!buf || cap == 0) return;
    if (!obj) {
        snprintf(buf, cap, "unset");
        return;
    }
    CFTypeID tid = CFGetTypeID(obj);
    if (tid == CFNumberGetTypeID()) {
        long long v = 0;
        double d = 0.0;
        if (CFNumberIsFloatType((CFNumberRef)obj)) {
            CFNumberGetValue((CFNumberRef)obj, kCFNumberDoubleType, &d);
            snprintf(buf, cap, "%.4g", d);
        } else {
            CFNumberGetValue((CFNumberRef)obj, kCFNumberLongLongType, &v);
            snprintf(buf, cap, "%lld", v);
        }
    } else if (tid == CFBooleanGetTypeID()) {
        snprintf(buf, cap, "%s", CFBooleanGetValue((CFBooleanRef)obj) ? "true" : "false");
    } else if (tid == CFStringGetTypeID()) {
        cfstring_to_cstr((CFStringRef)obj, buf, cap);
    } else {
        snprintf(buf, cap, "other");
    }
}

static void read_sysctl_str(const char *name, char *buf, size_t cap) {
    if (!buf || cap == 0) return;
    buf[0] = '\0';
    size_t sz = cap - 1;
    if (sysctlbyname(name, buf, &sz, NULL, 0) != 0) {
        snprintf(buf, cap, "unknown");
    } else {
        buf[sz] = '\0';
    }
}

static int compute_file_sha256(const char *path, char out_hex[65]) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        snprintf(out_hex, 65, "error");
        return 0;
    }
    CC_SHA256_CTX ctx;
    CC_SHA256_Init(&ctx);
    unsigned char buf[16384];
    size_t n = 0;
    while ((n = fread(buf, 1, sizeof(buf), f)) > 0) {
        CC_SHA256_Update(&ctx, buf, (CC_LONG)n);
    }
    fclose(f);
    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256_Final(digest, &ctx);
    for (int i = 0; i < CC_SHA256_DIGEST_LENGTH; i++) {
        snprintf(out_hex + i * 2, 3, "%02x", digest[i]);
    }
    out_hex[64] = '\0';
    return 1;
}

static void json_write_escaped(FILE *f, const char *s) {
    fputc('"', f);
    for (const char *p = s; p && *p; p++) {
        if (*p == '"' || *p == '\\') {
            fputc('\\', f);
            fputc(*p, f);
        } else if (*p == '\n') {
            fputs("\\n", f);
        } else if (*p == '\r') {
            fputs("\\r", f);
        } else if (*p == '\t') {
            fputs("\\t", f);
        } else {
            fputc(*p, f);
        }
    }
    fputc('"', f);
}

static int ensure_dir(const char *path) {
    struct stat st;
    if (stat(path, &st) == 0 && S_ISDIR(st.st_mode)) return 1;
    if (mkdir(path, 0755) == 0) return 1;
    return errno == EEXIST;
}

static uint64_t hash_bitmap_fnv1a(const CoverageBmp *b) {
    uint64_t h = 14695981039346656037ULL;
    size_t n = (size_t)b->width * (size_t)b->height;
    for (size_t i = 0; i < n; i++) {
        h ^= (uint64_t)b->cov[i];
        h *= 1099511628211ULL;
    }
    return h;
}

/* ---------------- Font loading & variation helpers ---------------- */

static bool path_is_collection(const char *path) {
    size_t len = strlen(path);
    if (len < 4) return false;
    const char *ext = path + len - 4;
    return (strcasecmp(ext, ".ttc") == 0 || strcasecmp(ext, ".otc") == 0);
}

static CTFontDescriptorRef load_base_descriptor(const char *path, int face_index) {
    CFURLRef url = CFURLCreateFromFileSystemRepresentation(
        kCFAllocatorDefault, (const UInt8 *)path, (CFIndex)strlen(path), false);
    if (!url) return NULL;
    CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL(url);
    CFRelease(url);
    if (!descs || CFArrayGetCount(descs) == 0) {
        if (descs) CFRelease(descs);
        return NULL;
    }
    CFIndex cnt = CFArrayGetCount(descs);
    CFIndex idx = (face_index >= 0 && face_index < cnt) ? (CFIndex)face_index : 0;
    /* For single-face variable fonts (.ttf/.otf), CTFontManager returns every named
     * instance (often starting at Thin / UltraCompressedUltralight). Prefer "Regular"
     * so non-wght axes (e.g. wdth/opsz on SFNS.ttf) start at their standard values. */
    if (face_index == 0 && cnt > 1 && !path_is_collection(path)) {
        for (CFIndex i = 0; i < cnt; i++) {
            CTFontDescriptorRef cand = (CTFontDescriptorRef)CFArrayGetValueAtIndex(descs, i);
            CFStringRef style = (CFStringRef)CTFontDescriptorCopyAttribute(cand, kCTFontStyleNameAttribute);
            if (style) {
                bool is_reg = (CFStringCompare(style, CFSTR("Regular"), 0) == kCFCompareEqualTo);
                CFRelease(style);
                if (is_reg) {
                    idx = i;
                    break;
                }
            }
        }
    }
    CTFontDescriptorRef base = (CTFontDescriptorRef)CFRetain(CFArrayGetValueAtIndex(descs, idx));
    CFRelease(descs);
    return base;
}

static CTFontDescriptorRef make_varied_descriptor(CTFontDescriptorRef base, int wght) {
    if (wght <= 0) {
        return (CTFontDescriptorRef)CFRetain(base);
    }
    int32_t tag = 0x77676874; /* 'wght' */
    double wval = (double)wght;
    CFNumberRef key = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &tag);
    CFNumberRef val = CFNumberCreate(kCFAllocatorDefault, kCFNumberDoubleType, &wval);
    CFDictionaryRef varDict = CFDictionaryCreate(
        kCFAllocatorDefault,
        (const void **)&key, (const void **)&val, 1,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    const void *attrKey = kCTFontVariationAttribute;
    const void *attrVal = varDict;
    CFDictionaryRef attrs = CFDictionaryCreate(
        kCFAllocatorDefault,
        &attrKey, &attrVal, 1,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CTFontDescriptorRef varied = CTFontDescriptorCreateCopyWithAttributes(base, attrs);
    CFRelease(attrs);
    CFRelease(varDict);
    CFRelease(val);
    CFRelease(key);
    return varied;
}

static void inspect_font_metadata(FontSpec *fs, CTFontDescriptorRef base) {
    CTFontRef f = CTFontCreateWithFontDescriptor(base, 16.0, NULL);
    if (!f) return;
    CFStringRef ps = CTFontCopyPostScriptName(f);
    CFStringRef fam = CTFontCopyFamilyName(f);
    cfstring_to_cstr(ps, fs->ps_name, sizeof(fs->ps_name));
    cfstring_to_cstr(fam, fs->family_name, sizeof(fs->family_name));
    if (ps) CFRelease(ps);
    if (fam) CFRelease(fam);
    fs->units_per_em = CTFontGetUnitsPerEm(f);

    fs->has_wght_axis = 0;
    fs->wght_min = 0.0;
    fs->wght_max = 0.0;
    fs->wght_default = 400.0;

    CFArrayRef axes = CTFontCopyVariationAxes(f);
    if (axes) {
        CFIndex n = CFArrayGetCount(axes);
        for (CFIndex i = 0; i < n; i++) {
            CFDictionaryRef axis = (CFDictionaryRef)CFArrayGetValueAtIndex(axes, i);
            CFNumberRef idNum = (CFNumberRef)CFDictionaryGetValue(axis, kCTFontVariationAxisIdentifierKey);
            int32_t tag = 0;
            if (idNum && CFNumberGetValue(idNum, kCFNumberSInt32Type, &tag) && tag == 0x77676874) {
                fs->has_wght_axis = 1;
                CFNumberRef mn = (CFNumberRef)CFDictionaryGetValue(axis, kCTFontVariationAxisMinimumValueKey);
                CFNumberRef mx = (CFNumberRef)CFDictionaryGetValue(axis, kCTFontVariationAxisMaximumValueKey);
                CFNumberRef df = (CFNumberRef)CFDictionaryGetValue(axis, kCTFontVariationAxisDefaultValueKey);
                if (mn) CFNumberGetValue(mn, kCFNumberDoubleType, &fs->wght_min);
                if (mx) CFNumberGetValue(mx, kCFNumberDoubleType, &fs->wght_max);
                if (df) CFNumberGetValue(df, kCFNumberDoubleType, &fs->wght_default);
                break;
            }
        }
        CFRelease(axes);
    }
    fs->verified_wght_700 = 0.0;
    if (fs->has_wght_axis && fs->wght_max >= 700.0 && fs->wght_min <= 700.0) {
        CTFontDescriptorRef d700 = make_varied_descriptor(base, 700);
        if (d700) {
            CTFontRef f700 = CTFontCreateWithFontDescriptor(d700, 16.0, NULL);
            if (f700) {
                CFDictionaryRef var = CTFontCopyVariation(f700);
                if (var) {
                    int32_t tag = 0x77676874;
                    CFNumberRef key = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &tag);
                    CFNumberRef v = (CFNumberRef)CFDictionaryGetValue(var, key);
                    if (v) CFNumberGetValue(v, kCFNumberDoubleType, &fs->verified_wght_700);
                    if (key) CFRelease(key);
                    CFRelease(var);
                }
                CFRelease(f700);
            }
            CFRelease(d700);
        }
    }
    CFRelease(f);
}

/* ---------------- CoreGraphics rendering ---------------- */

static CoverageBmp render_ct_glyph_ex(CTFontRef font, CGGlyph glyph, int ppem,
                                      double dx, RenderCtxKind ctx_kind,
                                      bool smooth, bool subpx_pos, bool subpx_quant) {
    /* Integer pad & integer origin so dx=0.0 lands on an exact integer pixel! */
    int pad = (int)ceil((double)ppem * 1.5) + 16;
    if (pad < 28) pad = 28;
    int W = pad * 2;
    int H = pad * 2;
    int origin_x = pad / 2;
    int origin_y = pad / 2;

    uint8_t *cov = (uint8_t *)calloc((size_t)W * (size_t)H, 1);
    int max_chroma = 0;
    CGPoint pos = CGPointMake((CGFloat)origin_x + (CGFloat)dx, (CGFloat)origin_y);

    if (ctx_kind == CTX_ALPHA_ONLY) {
        CGContextRef ctx = CGBitmapContextCreate(
            cov, (size_t)W, (size_t)H, 8, (size_t)W,
            NULL, (uint32_t)kCGImageAlphaOnly);
        if (ctx) {
            CGContextSetAllowsAntialiasing(ctx, true);
            CGContextSetShouldAntialias(ctx, true);
            CGContextSetAllowsFontSmoothing(ctx, smooth);
            CGContextSetShouldSmoothFonts(ctx, smooth);
            CGContextSetAllowsFontSubpixelPositioning(ctx, true);
            CGContextSetShouldSubpixelPositionFonts(ctx, subpx_pos);
            CGContextSetAllowsFontSubpixelQuantization(ctx, true);
            CGContextSetShouldSubpixelQuantizeFonts(ctx, subpx_quant);
            CTFontDrawGlyphs(font, &glyph, &pos, 1, ctx);
            CGContextRelease(ctx);
        }
        CoverageBmp out = { W, H, origin_x, origin_y, cov, 0 };
        return out;
    }

    uint8_t *rgba = (uint8_t *)calloc((size_t)W * (size_t)H * 4, 1);
    bool is_linear = (ctx_kind == CTX_LINEAR_BOW || ctx_kind == CTX_LINEAR_WOB);
    bool is_wob    = (ctx_kind == CTX_LINEAR_WOB || ctx_kind == CTX_SRGB_WOB);
    bool is_blue   = (ctx_kind == CTX_SRGB_BLUE);

    CGColorSpaceRef cs = CGColorSpaceCreateWithName(
        is_linear ? kCGColorSpaceLinearSRGB : kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(
        rgba, (size_t)W, (size_t)H, 8, (size_t)(W * 4), cs,
        (uint32_t)(kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big));

    if (ctx) {
        if (is_wob) {
            CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, 1.0);
        } else {
            CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
        }
        CGContextFillRect(ctx, CGRectMake(0, 0, (CGFloat)W, (CGFloat)H));

        CGContextSetAllowsAntialiasing(ctx, true);
        CGContextSetShouldAntialias(ctx, true);
        CGContextSetAllowsFontSmoothing(ctx, smooth);
        CGContextSetShouldSmoothFonts(ctx, smooth);
        CGContextSetAllowsFontSubpixelPositioning(ctx, true);
        CGContextSetShouldSubpixelPositionFonts(ctx, subpx_pos);
        CGContextSetAllowsFontSubpixelQuantization(ctx, true);
        CGContextSetShouldSubpixelQuantizeFonts(ctx, subpx_quant);

        if (is_wob) {
            CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
        } else if (is_blue) {
            CGContextSetRGBFillColor(ctx, 0.0, 122.0 / 255.0, 1.0, 1.0);
        } else {
            CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, 1.0);
        }

        CTFontDrawGlyphs(font, &glyph, &pos, 1, ctx);
        CGContextRelease(ctx);
    }
    if (cs) CGColorSpaceRelease(cs);

    for (int i = 0; i < W * H; i++) {
        int r = rgba[i * 4 + 0];
        int g = rgba[i * 4 + 1];
        int b = rgba[i * 4 + 2];
        if (!is_blue) {
            int d1 = abs(r - g);
            int d2 = abs(g - b);
            int d3 = abs(r - b);
            int ch = d1 > d2 ? (d1 > d3 ? d1 : d3) : (d2 > d3 ? d2 : d3);
            if (ch > max_chroma) max_chroma = ch;
        }
        if (is_wob) {
            cov[i] = (uint8_t)((r + g + b + 1) / 3);
        } else if (is_blue) {
            cov[i] = (uint8_t)(255 - r);
        } else {
            cov[i] = (uint8_t)(255 - ((r + g + b + 1) / 3));
        }
    }
    free(rgba);
    CoverageBmp out = { W, H, origin_x, origin_y, cov, max_chroma };
    return out;
}

static CoverageBmp render_ct_glyph(CTFontRef font, CGGlyph glyph, int ppem,
                                   RenderCtxKind ctx_kind, bool smooth) {
    return render_ct_glyph_ex(font, glyph, ppem, 0.0, ctx_kind, smooth, true, true);
}

/* ---------------- Geometric Stem & Counter Measurement ---------------- */

static BBox compute_bbox(const CoverageBmp *b) {
    BBox bb = { b->width, b->height, -1, -1, 0 };
    for (int y = 0; y < b->height; y++) {
        const uint8_t *row = b->cov + (size_t)y * (size_t)b->width;
        for (int x = 0; x < b->width; x++) {
            if (row[x] > 0) {
                if (x < bb.x0) bb.x0 = x;
                if (x > bb.x1) bb.x1 = x;
                if (y < bb.y0) bb.y0 = y;
                if (y > bb.y1) bb.y1 = y;
            }
        }
    }
    if (bb.x1 >= bb.x0 && bb.y1 >= bb.y0) bb.valid = 1;
    return bb;
}

static double bmp_ink_energy_com(const CoverageBmp *b, double *out_energy, double *out_xcom) {
    double s = 0.0, s2 = 0.0, sx = 0.0;
    for (int y = 0; y < b->height; y++) {
        const uint8_t *row = b->cov + (size_t)y * (size_t)b->width;
        for (int x = 0; x < b->width; x++) {
            double a = row[x] / 255.0;
            if (a > 0.0) {
                s += a;
                s2 += a * a;
                sx += (double)(x - b->origin_x) * a;
            }
        }
    }
    if (out_energy) *out_energy = (s > 1e-6) ? (s2 / s) : 0.0;
    if (out_xcom)   *out_xcom   = (s > 1e-6) ? (sx / s) : 0.0;
    return s;
}

static void measure_counters(const CoverageBmp *b, int *out_holes, int *out_area, double *out_lum) {
    int w = b->width, h = b->height;
    size_t total = (size_t)w * (size_t)h;
    uint8_t *vis = (uint8_t *)calloc(total, 1);
    int *qx = (int *)malloc(total * sizeof(int));
    int *qy = (int *)malloc(total * sizeof(int));
    if (!vis || !qx || !qy) {
        free(vis); free(qx); free(qy);
        *out_holes = 0; *out_area = 0; *out_lum = 0.0;
        return;
    }

    const int dx[4] = { 1, -1, 0, 0 };
    const int dy[4] = { 0, 0, 1, -1 };

    int head = 0, tail = 0;
    for (int x = 0; x < w; x++) {
        int top = x;
        int bot = (h - 1) * w + x;
        if (!vis[top] && b->cov[top] < 128) { vis[top] = 1; qx[tail] = x; qy[tail] = 0; tail++; }
        if (!vis[bot] && b->cov[bot] < 128) { vis[bot] = 1; qx[tail] = x; qy[tail] = h - 1; tail++; }
    }
    for (int y = 1; y < h - 1; y++) {
        int left = y * w;
        int right = y * w + (w - 1);
        if (!vis[left] && b->cov[left] < 128) { vis[left] = 1; qx[tail] = 0; qy[tail] = y; tail++; }
        if (!vis[right] && b->cov[right] < 128) { vis[right] = 1; qx[tail] = w - 1; qy[tail] = y; tail++; }
    }
    while (head < tail) {
        int x = qx[head], y = qy[head];
        head++;
        for (int k = 0; k < 4; k++) {
            int nx = x + dx[k], ny = y + dy[k];
            if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
            int idx = ny * w + nx;
            if (!vis[idx] && b->cov[idx] < 128) {
                vis[idx] = 1;
                qx[tail] = nx; qy[tail] = ny; tail++;
            }
        }
    }

    int holes = 0, area = 0;
    double lum = 0.0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int idx = y * w + x;
            if (!vis[idx] && b->cov[idx] < 128) {
                holes++;
                head = 0; tail = 0;
                vis[idx] = 2;
                qx[tail] = x; qy[tail] = y; tail++;
                while (head < tail) {
                    int cx = qx[head], cy = qy[head];
                    head++;
                    int cidx = cy * w + cx;
                    area++;
                    lum += 1.0 - (double)b->cov[cidx] / 255.0;
                    for (int k = 0; k < 4; k++) {
                        int nx = cx + dx[k], ny = cy + dy[k];
                        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                        int nidx = ny * w + nx;
                        if (!vis[nidx] && b->cov[nidx] < 128) {
                            vis[nidx] = 2;
                            qx[tail] = nx; qy[tail] = ny; tail++;
                        }
                    }
                }
            }
        }
    }

    free(vis); free(qx); free(qy);
    *out_holes = holes;
    *out_area = area;
    *out_lum = lum;
}

static int clamp_int(int v, int lo, int hi) {
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

/* Measure horizontal row-sum across a vertical band [f_lo..f_hi] of baseline bbox,
 * divided by n_stems. Sums over FULL width x=0..W-1 so dilated ink is never clipped. */
static double slice_vertical_band(const CoverageBmp *b, const BBox *bb,
                                  double f_lo, double f_hi, int n_stems, int *valid) {
    if (!bb->valid || n_stems <= 0) {
        if (valid) *valid = 0;
        return 0.0;
    }
    int bh = bb->y1 - bb->y0 + 1;
    int ry0 = clamp_int(bb->y0 + (int)lround(f_lo * (double)(bh - 1)), bb->y0, bb->y1);
    int ry1 = clamp_int(bb->y0 + (int)lround(f_hi * (double)(bh - 1)), bb->y0, bb->y1);
    if (ry1 < ry0) { int t = ry0; ry0 = ry1; ry1 = t; }

    double sum = 0.0;
    int count = 0;
    for (int y = ry0; y <= ry1; y++) {
        const uint8_t *row = b->cov + (size_t)y * (size_t)b->width;
        double rsum = 0.0;
        for (int x = 0; x < b->width; x++) rsum += (double)row[x] / 255.0;
        sum += rsum;
        count++;
    }
    if (valid) *valid = (count > 0 && sum > 1e-6) ? 1 : 0;
    return (count > 0) ? (sum / (double)count / (double)n_stems) : 0.0;
}

/* Measure vertical column-sum across a horizontal band [f_xlo..f_xhi] of baseline bbox,
 * optionally restricting y to [y_start..y_end] and selecting columns that avoid vertical stems
 * based on the baseline bitmap `base_b`. */
static double slice_horizontal_band(const CoverageBmp *b, const CoverageBmp *base_b,
                                    const BBox *bb, double f_xlo, double f_xhi,
                                    int y_start, int y_end, int n_bars,
                                    bool avoid_stems, int *valid) {
    if (!bb->valid || n_bars <= 0) {
        if (valid) *valid = 0;
        return 0.0;
    }
    int bw = bb->x1 - bb->x0 + 1;
    int bh = bb->y1 - bb->y0 + 1;
    int cx0 = clamp_int(bb->x0 + (int)lround(f_xlo * (double)(bw - 1)), bb->x0, bb->x1);
    int cx1 = clamp_int(bb->x0 + (int)lround(f_xhi * (double)(bw - 1)), bb->x0, bb->x1);
    if (cx1 < cx0) { int t = cx0; cx0 = cx1; cx1 = t; }

    if (y_start < 0) y_start = 0;
    if (y_end >= b->height) y_end = b->height - 1;
    if (y_end < y_start) {
        if (valid) *valid = 0;
        return 0.0;
    }

    /* Precompute full-height baseline column sums to filter out columns hitting vertical stems */
    double min_full = 1e9;
    if (avoid_stems) {
        for (int x = cx0; x <= cx1; x++) {
            double csum = 0.0;
            for (int y = 0; y < base_b->height; y++) {
                csum += (double)base_b->cov[(size_t)y * (size_t)base_b->width + (size_t)x] / 255.0;
            }
            if (csum > 0.05 && csum < min_full) min_full = csum;
        }
        if (min_full > 0.68 * (double)bh) {
            /* Every column in band hits a full-height vertical stem (too narrow at tiny ppem) */
            if (valid) *valid = 0;
            return 0.0;
        }
    }

    double sum = 0.0;
    int count = 0;
    for (int x = cx0; x <= cx1; x++) {
        if (avoid_stems) {
            /* Require at least 1 full pixel horizontal clearance from any vertical stem
             * so stem dilation never bleeds into the horizontal bar cross-section. */
            if (x - 1 < bb->x0 || x + 1 > bb->x1) continue;
            double full_l = 0.0, full_c = 0.0, full_r = 0.0;
            for (int y = 0; y < base_b->height; y++) {
                const uint8_t *row = base_b->cov + (size_t)y * (size_t)base_b->width;
                full_l += (double)row[x - 1] / 255.0;
                full_c += (double)row[x]     / 255.0;
                full_r += (double)row[x + 1] / 255.0;
            }
            double thresh = min_full * 1.25 + 0.15;
            if (full_c <= 0.05 || full_c > thresh || full_l > thresh || full_r > thresh) continue;
        }
        double csum = 0.0;
        for (int y = y_start; y <= y_end; y++) {
            csum += (double)b->cov[(size_t)y * (size_t)b->width + (size_t)x] / 255.0;
        }
        sum += csum;
        count++;
    }
    if (valid) *valid = (count > 0 && sum > 1e-6) ? 1 : 0;
    return (count > 0) ? (sum / (double)count / (double)n_bars) : 0.0;
}

static double measure_latin_feature(LatinMeasureKind kind,
                                    const CoverageBmp *b, const CoverageBmp *base_b,
                                    const BBox *bb, int *valid) {
    int bh = bb->valid ? (bb->y1 - bb->y0 + 1) : 0;
    int bw = bb->valid ? (bb->x1 - bb->x0 + 1) : 0;
    int v1 = 0, v2 = 0;
    double a = 0.0, c = 0.0;

    switch (kind) {
        case MEAS_VERT_I:
            return slice_vertical_band(b, bb, 0.35, 0.65, 1, valid);
        case MEAS_VERT_H: {
            a = slice_vertical_band(b, bb, 0.20, 0.35, 2, &v1);
            c = slice_vertical_band(b, bb, 0.65, 0.80, 2, &v2);
            if (v1 && v2) { *valid = 1; return 0.5 * (a + c); }
            if (v1) { *valid = 1; return a; }
            if (v2) { *valid = 1; return c; }
            *valid = 0; return 0.0;
        }
        case MEAS_VERT_T:
            return slice_vertical_band(b, bb, 0.55, 0.78, 1, valid);
        case MEAS_VERT_L:
            return slice_vertical_band(b, bb, 0.22, 0.55, 1, valid);
        case MEAS_VERT_n:
            return slice_vertical_band(b, bb, 0.55, 0.78, 2, valid);

        case MEAS_HORIZ_HYPHEN:
            return slice_horizontal_band(b, base_b, bb, 0.30, 0.70, 0, b->height - 1, 1, false, valid);
        case MEAS_HORIZ_UNDER:
            return slice_horizontal_band(b, base_b, bb, 0.30, 0.70, 0, b->height - 1, 1, false, valid);
        case MEAS_HORIZ_EQUAL:
            return slice_horizontal_band(b, base_b, bb, 0.30, 0.70, 0, b->height - 1, 2, false, valid);
        case MEAS_HORIZ_H_BAR:
            if (bw < 4) { *valid = 0; return 0.0; }
            return slice_horizontal_band(b, base_b, bb, 0.32, 0.68, 0, b->height - 1, 1, true, valid);
        case MEAS_HORIZ_E:
            if (bw < 4) { *valid = 0; return 0.0; }
            return slice_horizontal_band(b, base_b, bb, 0.44, 0.68, 0, b->height - 1, 3, true, valid);
        case MEAS_HORIZ_T_BAR: {
            if (bw < 10 || bh < 6) { *valid = 0; return 0.0; }
            int y_top_end = bb->y0 + (int)lround(0.36 * (double)(bh - 1));
            a = slice_horizontal_band(b, base_b, bb, 0.24, 0.34, 0, y_top_end, 1, true, &v1);
            c = slice_horizontal_band(b, base_b, bb, 0.66, 0.76, 0, y_top_end, 1, true, &v2);
            if (v1 && v2) { *valid = 1; return 0.5 * (a + c); }
            if (v1) { *valid = 1; return a; }
            if (v2) { *valid = 1; return c; }
            *valid = 0; return 0.0;
        }
        case MEAS_HORIZ_L_BAR: {
            if (bw < 4 || bh < 4) { *valid = 0; return 0.0; }
            int y_bot_start = bb->y0 + (int)lround(0.58 * (double)(bh - 1));
            return slice_horizontal_band(b, base_b, bb, 0.45, 0.78, y_bot_start, b->height - 1, 1, true, valid);
        }

        case MEAS_CURVED_o_V:
            return slice_vertical_band(b, bb, 0.42, 0.58, 2, valid);
        case MEAS_CURVED_o_H:
            return slice_horizontal_band(b, base_b, bb, 0.42, 0.58, 0, b->height - 1, 2, false, valid);
        case MEAS_DIAG_v:
            return slice_vertical_band(b, bb, 0.25, 0.55, 2, valid);
        case MEAS_DIAG_x: {
            a = slice_vertical_band(b, bb, 0.15, 0.30, 2, &v1);
            c = slice_vertical_band(b, bb, 0.70, 0.85, 2, &v2);
            if (v1 && v2) { *valid = 1; return 0.5 * (a + c); }
            if (v1) { *valid = 1; return a; }
            if (v2) { *valid = 1; return c; }
            *valid = 0; return 0.0;
        }

        case MEAS_COUNTER_e:
        case MEAS_COUNTER_a:
        case MEAS_COUNTER_o:
        case MEAS_COUNTER_g:
        case MEAS_COUNTER_8:
        case MEAS_COUNTER_B:
            *valid = bb->valid;
            return 0.0;

        default:
            *valid = 0;
            return 0.0;
    }
}

/* Multilingual glyph shaping via CoreText (pure CoreFoundation, zero ARC issues) */
static int shape_unique_cf_glyphs(CTFontRef font, const char *utf8, CGGlyph *out, int max_n) {
    CFStringRef str = CFStringCreateWithCString(kCFAllocatorDefault, utf8, kCFStringEncodingUTF8);
    if (!str) return 0;
    const void *k = kCTFontAttributeName;
    const void *v = font;
    CFDictionaryRef attrs = CFDictionaryCreate(
        kCFAllocatorDefault, &k, &v, 1,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFAttributedStringRef astr = CFAttributedStringCreate(kCFAllocatorDefault, str, attrs);
    CTLineRef line = CTLineCreateWithAttributedString(astr);
    CFArrayRef runs = CTLineGetGlyphRuns(line);

    int n = 0;
    CFIndex run_cnt = CFArrayGetCount(runs);
    for (CFIndex r = 0; r < run_cnt && n < max_n; r++) {
        CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, r);
        CFIndex gcnt = CTRunGetGlyphCount(run);
        if (gcnt <= 0) continue;
        CGGlyph *tmp = (CGGlyph *)calloc((size_t)gcnt, sizeof(CGGlyph));
        CTRunGetGlyphs(run, CFRangeMake(0, gcnt), tmp);
        for (CFIndex i = 0; i < gcnt && n < max_n; i++) {
            CGGlyph g = tmp[i];
            if (g == 0) continue;
            CGRect bb = CTFontGetBoundingRectsForGlyphs(font, kCTFontOrientationHorizontal, &g, NULL, 1);
            if (bb.size.width <= 0.0 || bb.size.height <= 0.0) continue;
            int dup = 0;
            for (int j = 0; j < n; j++) {
                if (out[j] == g) { dup = 1; break; }
            }
            if (!dup) out[n++] = g;
        }
        free(tmp);
    }

    CFRelease(line);
    CFRelease(astr);
    CFRelease(attrs);
    CFRelease(str);
    return n;
}

/* ---------------- CLI parsing ---------------- */

static int parse_font_arg(const char *arg, FontSpec *out) {
    /* Format: id:style:script:path[:face_index[:wght_spec]]
     * Note: macOS file paths don't contain ':' in standard paths. */
    memset(out, 0, sizeof(*out));
    char copy[1536];
    snprintf(copy, sizeof(copy), "%s", arg);

    char *parts[6] = { NULL, NULL, NULL, NULL, NULL, NULL };
    int np = 0;
    char *p = copy;
    while (np < 6 && p) {
        parts[np++] = p;
        char *colon = strchr(p, ':');
        if (colon) {
            *colon = '\0';
            p = colon + 1;
        } else {
            p = NULL;
        }
    }
    if (np < 4) return 0;

    snprintf(out->id, sizeof(out->id), "%s", parts[0]);
    snprintf(out->style, sizeof(out->style), "%s", parts[1]);
    snprintf(out->script, sizeof(out->script), "%s", parts[2]);
    snprintf(out->path, sizeof(out->path), "%s", parts[3]);
    out->face_index = (np >= 5 && parts[4][0] != '\0') ? atoi(parts[4]) : 0;

    if (np >= 6 && parts[5][0] != '\0') {
        if (strcmp(parts[5], "sweep") == 0) {
            for (int i = 0; i < NUM_WGHT_SWEEP; i++) out->wghts[i] = WGHT_SWEEP[i];
            out->n_wghts = NUM_WGHT_SWEEP;
        } else {
            char *wstr = parts[5];
            while (wstr && *wstr && out->n_wghts < MAX_WGHTS) {
                char *comma = strchr(wstr, ',');
                if (comma) *comma = '\0';
                out->wghts[out->n_wghts++] = atoi(wstr);
                wstr = comma ? (comma + 1) : NULL;
            }
        }
    } else {
        out->wghts[0] = 0;
        out->n_wghts = 1;
    }
    return 1;
}

static bool is_in_list(int v, const int *arr, int n) {
    for (int i = 0; i < n; i++) if (arr[i] == v) return true;
    return false;
}

/* ---------------- Main sweep ---------------- */

int main(int argc, const char **argv) {
    @autoreleasepool {
        const char *out_dir = NULL;
        const char *level_tag = "current";
        bool append_mode = false;
        FontSpec fonts[MAX_FONTS];
        int n_fonts = 0;

        for (int i = 1; i < argc; i++) {
            if (strcmp(argv[i], "--out-dir") == 0 && i + 1 < argc) {
                out_dir = argv[++i];
            } else if (strcmp(argv[i], "--level") == 0 && i + 1 < argc) {
                level_tag = argv[++i];
            } else if (strcmp(argv[i], "--append") == 0) {
                append_mode = true;
            } else if (strcmp(argv[i], "--font") == 0 && i + 1 < argc) {
                if (n_fonts >= MAX_FONTS) {
                    fprintf(stderr, "Too many --font arguments (max %d)\n", MAX_FONTS);
                    return 1;
                }
                if (!parse_font_arg(argv[++i], &fonts[n_fonts])) {
                    fprintf(stderr, "Invalid --font spec: %s\n", argv[i]);
                    return 1;
                }
                n_fonts++;
            } else {
                fprintf(stderr, "Unknown argument: %s\n", argv[i]);
                return 1;
            }
        }

        if (!out_dir || n_fonts == 0) {
            fprintf(stderr,
                "usage: %s --out-dir <dir> --level <0|1|2|3|current> [--append]\n"
                "          --font <id>:<style>:<script>:<path>[:<face_index>[:<wght_spec>]] ...\n",
                argv[0]);
            return 1;
        }

        if (!ensure_dir(out_dir)) {
            fprintf(stderr, "Failed to create output directory: %s\n", out_dir);
            return 2;
        }

        /* Collect complete host provenance */
        struct utsname un;
        memset(&un, 0, sizeof(un));
        uname(&un);

        char os_product[64], os_build[64];
        read_sysctl_str("kern.osproductversion", os_product, sizeof(os_product));
        read_sysctl_str("kern.osversion", os_build, sizeof(os_build));
        NSString *osVerStr = [[NSProcessInfo processInfo] operatingSystemVersionString];
        const char *os_ver_cstr = osVerStr ? [osVerStr UTF8String] : "unknown";

        CFPropertyListRef pref_host = CFPreferencesCopyValue(
            CFSTR("AppleFontSmoothing"),
            kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser,
            kCFPreferencesCurrentHost);
        CFPropertyListRef pref_app = CFPreferencesCopyAppValue(
            CFSTR("AppleFontSmoothing"),
            kCFPreferencesCurrentApplication);
        CFPropertyListRef pref_dis = CFPreferencesCopyAppValue(
            CFSTR("CGFontRenderingFontSmoothingDisabled"),
            kCFPreferencesCurrentApplication);

        char pref_host_str[64], pref_app_str[64], pref_dis_str[64];
        format_cfpref(pref_host, pref_host_str, sizeof(pref_host_str));
        format_cfpref(pref_app, pref_app_str, sizeof(pref_app_str));
        format_cfpref(pref_dis, pref_dis_str, sizeof(pref_dis_str));
        if (pref_host) CFRelease(pref_host);
        if (pref_app) CFRelease(pref_app);
        if (pref_dis) CFRelease(pref_dis);

        printf("macOS CoreGraphics/CoreText Dilation Sweep\n");
        printf("  OS: %s (product=%s, build=%s, arch=%s)\n", os_ver_cstr, os_product, os_build, un.machine);
        printf("  Level tag: %s | Prefs: CurrentHost AppleFontSmoothing=%s, App=%s, Disabled=%s\n",
               level_tag, pref_host_str, pref_app_str, pref_dis_str);

        /* Load base descriptors + compute SHA-256 and font metadata */
        CTFontDescriptorRef base_descs[MAX_FONTS];
        memset(base_descs, 0, sizeof(base_descs));
        for (int fi = 0; fi < n_fonts; fi++) {
            compute_file_sha256(fonts[fi].path, fonts[fi].sha256);
            base_descs[fi] = load_base_descriptor(fonts[fi].path, fonts[fi].face_index);
            if (!base_descs[fi]) {
                fprintf(stderr, "WARNING: Could not load font %s (%s)\n", fonts[fi].id, fonts[fi].path);
                continue;
            }
            inspect_font_metadata(&fonts[fi], base_descs[fi]);
            /* If user requested wght sweep on a font that has a wght axis, filter to [min, max] */
            if (fonts[fi].has_wght_axis && fonts[fi].n_wghts > 1) {
                int kept = 0;
                for (int wi = 0; wi < fonts[fi].n_wghts; wi++) {
                    double w = (double)fonts[fi].wghts[wi];
                    if (w >= fonts[fi].wght_min - 0.5 && w <= fonts[fi].wght_max + 0.5) {
                        fonts[fi].wghts[kept++] = fonts[fi].wghts[wi];
                    }
                }
                fonts[fi].n_wghts = kept;
            } else if (!fonts[fi].has_wght_axis && fonts[fi].n_wghts > 1) {
                fonts[fi].wghts[0] = 0;
                fonts[fi].n_wghts = 1;
            }
            printf("  Font [%s] (%s/%s): PS=%s upem=%u var_wght=%d [%.0f..%.0f] sha256=%.12s...\n",
                   fonts[fi].id, fonts[fi].style, fonts[fi].script,
                   fonts[fi].ps_name, fonts[fi].units_per_em,
                   fonts[fi].has_wght_axis, fonts[fi].wght_min, fonts[fi].wght_max,
                   fonts[fi].sha256);
        }

        /* Write per-level provenance JSON */
        char path_buf[1280];
        snprintf(path_buf, sizeof(path_buf), "%s/provenance_level_%s.json", out_dir, level_tag);
        FILE *fprov = fopen(path_buf, "w");
        if (fprov) {
            fprintf(fprov, "{\n");
            fprintf(fprov, "  \"os_product_version\": "); json_write_escaped(fprov, os_product); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"os_build\": "); json_write_escaped(fprov, os_build); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"os_version_string\": "); json_write_escaped(fprov, os_ver_cstr); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"arch\": "); json_write_escaped(fprov, un.machine); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"smoothing_level_tag\": "); json_write_escaped(fprov, level_tag); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"pref_apple_font_smoothing_current_host\": "); json_write_escaped(fprov, pref_host_str); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"pref_apple_font_smoothing_app\": "); json_write_escaped(fprov, pref_app_str); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"pref_cg_font_smoothing_disabled\": "); json_write_escaped(fprov, pref_dis_str); fprintf(fprov, ",\n");
            fprintf(fprov, "  \"fonts\": [\n");
            for (int fi = 0; fi < n_fonts; fi++) {
                fprintf(fprov, "    {\n");
                fprintf(fprov, "      \"id\": "); json_write_escaped(fprov, fonts[fi].id); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"style\": "); json_write_escaped(fprov, fonts[fi].style); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"script\": "); json_write_escaped(fprov, fonts[fi].script); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"path\": "); json_write_escaped(fprov, fonts[fi].path); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"face_index\": %d,\n", fonts[fi].face_index);
                fprintf(fprov, "      \"sha256\": "); json_write_escaped(fprov, fonts[fi].sha256); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"postscript_name\": "); json_write_escaped(fprov, fonts[fi].ps_name); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"family_name\": "); json_write_escaped(fprov, fonts[fi].family_name); fprintf(fprov, ",\n");
                fprintf(fprov, "      \"units_per_em\": %u,\n", fonts[fi].units_per_em);
                fprintf(fprov, "      \"has_wght_axis\": %s,\n", fonts[fi].has_wght_axis ? "true" : "false");
                fprintf(fprov, "      \"wght_min\": %.1f, \"wght_max\": %.1f, \"wght_default\": %.1f, \"verified_wght_700\": %.1f,\n",
                        fonts[fi].wght_min, fonts[fi].wght_max, fonts[fi].wght_default, fonts[fi].verified_wght_700);
                fprintf(fprov, "      \"swept_wghts\": [");
                for (int wi = 0; wi < fonts[fi].n_wghts; wi++) {
                    fprintf(fprov, "%s%d", wi ? "," : "", fonts[fi].wghts[wi]);
                }
                fprintf(fprov, "]\n    }%s\n", (fi + 1 < n_fonts) ? "," : "");
            }
            fprintf(fprov, "  ]\n}\n");
            fclose(fprov);
        }

        /* Open the 4 structured output CSVs */
        const char *mode_str = append_mode ? "a" : "w";

        snprintf(path_buf, sizeof(path_buf), "%s/dilation_sweep.csv", out_dir);
        FILE *f_dil = fopen(path_buf, mode_str);
        snprintf(path_buf, sizeof(path_buf), "%s/stem_hv_sweep.csv", out_dir);
        FILE *f_hv = fopen(path_buf, mode_str);
        snprintf(path_buf, sizeof(path_buf), "%s/context_comparison.csv", out_dir);
        FILE *f_ctx = fopen(path_buf, mode_str);
        snprintf(path_buf, sizeof(path_buf), "%s/subpixel_sweep.csv", out_dir);
        FILE *f_sub = fopen(path_buf, mode_str);

        if (!f_dil || !f_hv || !f_ctx || !f_sub) {
            fprintf(stderr, "Failed to open CSV output files in %s\n", out_dir);
            return 3;
        }

        if (!append_mode) {
            fprintf(f_dil,
                "os_build,arch,smoothing_level,pref_current_host,font_id,style,script,"
                "postscript_name,font_sha256,units_per_em,wght,ppem,context,"
                "w_v_nosmooth,w_v_smooth,delta_wv_px,delta_wv_edge_px,"
                "h_h_nosmooth,h_h_smooth,delta_hh_px,delta_hh_edge_px,hv_ratio,"
                "diag_nosmooth,diag_smooth,delta_diag_px,"
                "ink_nosmooth,ink_smooth,delta_ink_px,delta_ink_pct,"
                "holes_nosmooth,holes_smooth,counter_area_nosmooth,counter_area_smooth,"
                "counter_lum_nosmooth,counter_lum_smooth,counter_lum_ratio\n");

            fprintf(f_hv,
                "smoothing_level,font_id,style,script,wght,ppem,context,"
                "glyph_tag,orientation,measure_valid,"
                "w_nosmooth,w_smooth,delta_w_px,delta_edge_px,"
                "ink_nosmooth,ink_smooth,delta_ink_px,delta_ink_pct,"
                "holes_nosmooth,holes_smooth,counter_area_nosmooth,counter_area_smooth,"
                "counter_lum_nosmooth,counter_lum_smooth\n");

            fprintf(f_ctx,
                "smoothing_level,font_id,style,wght,ppem,"
                "alpha_vs_linbow_nosmooth_diff_px,alpha_vs_linbow_nosmooth_max,alpha_vs_linbow_nosmooth_l1,"
                "alpha_vs_linbow_smooth_diff_px,alpha_vs_linbow_smooth_max,alpha_vs_linbow_smooth_l1,"
                "alpha_smooth_changed_px,linbow_smooth_changed_px,linwob_smooth_changed_px,"
                "srgbbow_smooth_changed_px,srgbwob_smooth_changed_px,srgbblue_smooth_changed_px,"
                "srgbbow_max_chroma,"
                "wv_alpha_nosmooth,wv_alpha_smooth,wv_linbow_nosmooth,wv_linbow_smooth,"
                "wv_linwob_nosmooth,wv_linwob_smooth,wv_srgbbow_nosmooth,wv_srgbbow_smooth,"
                "wv_srgbwob_nosmooth,wv_srgbwob_smooth,wv_srgbblue_nosmooth,wv_srgbblue_smooth,"
                "hh_alpha_nosmooth,hh_alpha_smooth,hh_linbow_nosmooth,hh_linbow_smooth,"
                "hh_linwob_nosmooth,hh_linwob_smooth,hh_srgbbow_nosmooth,hh_srgbbow_smooth,"
                "hh_srgbwob_nosmooth,hh_srgbwob_smooth,hh_srgbblue_nosmooth,hh_srgbblue_smooth,"
                "ink_alpha_smooth_pct,ink_linbow_smooth_pct,ink_linwob_smooth_pct,"
                "ink_srgbbow_smooth_pct,ink_srgbwob_smooth_pct,ink_srgbblue_smooth_pct\n");

            fprintf(f_sub,
                "smoothing_level,font_id,style,wght,ppem,glyph_tag,"
                "smooth,subpixel_pos,subpixel_quant,n_phases,dx_idx,dx,"
                "x_com,x_com_err,energy,ink,bitmap_hash,"
                "phase_energy_swing_pct,phase_ink_swing_pct,phase_distinct_hashes,phase_max_com_err\n");
        }

        /* Primary contexts swept across all sizes & weights */
        const RenderCtxKind MAIN_CTXS[3] = { CTX_LINEAR_BOW, CTX_SRGB_BOW, CTX_ALPHA_ONLY };

        /* ---------------- Main Sweep Loop ---------------- */
        for (int fi = 0; fi < n_fonts; fi++) {
            if (!base_descs[fi]) continue;
            const FontSpec *fs = &fonts[fi];
            bool is_latin = (strcmp(fs->script, "latin") == 0);

            for (int wi = 0; wi < fs->n_wghts; wi++) {
                int wght = fs->wghts[wi];
                int effective_wght = wght;
                if (effective_wght == 0) {
                    if (strcmp(fs->style, "sans_bold") == 0 || strcmp(fs->style, "bold") == 0) {
                        effective_wght = 700;
                    } else {
                        effective_wght = 400;
                    }
                }
                CTFontDescriptorRef desc = make_varied_descriptor(base_descs[fi], wght);
                if (!desc) continue;

                /* 1. Dilation + H/V Stem Sweep across all 31 sizes */
                for (int si = 0; si < NUM_SWEEP_SIZES; si++) {
                    int ppem = SWEEP_SIZES[si];
                    CTFontRef font = CTFontCreateWithFontDescriptor(desc, (CGFloat)ppem, NULL);
                    if (!font) continue;

                    if (is_latin) {
                        /* Map unique canonical Latin characters to CGGlyphs once per (font, ppem) */
                        CGGlyph meas_glyphs[MEAS_COUNT];
                        memset(meas_glyphs, 0, sizeof(meas_glyphs));
                        for (int mi = 0; mi < MEAS_COUNT; mi++) {
                            UniChar ch = LATIN_SPECS[mi].ch;
                            CGGlyph g = 0;
                            if (CTFontGetGlyphsForCharacters(font, &ch, &g, 1)) {
                                meas_glyphs[mi] = g;
                            }
                        }

                        for (int ci = 0; ci < 3; ci++) {
                            RenderCtxKind ckind = MAIN_CTXS[ci];
                            /* Cache rendered bitmaps by character index to avoid duplicate renders
                             * for H/H_bar, T/T_bar, L/L_bar, o/o_v/o_h */
                            CoverageBmp bmp_no[MEAS_COUNT];
                            CoverageBmp bmp_sm[MEAS_COUNT];
                            BBox bb_no[MEAS_COUNT];
                            bool rendered[MEAS_COUNT];
                            memset(rendered, 0, sizeof(rendered));

                            double wv_no_sum = 0.0, wv_sm_sum = 0.0; int wv_n = 0;
                            double hh_no_sum = 0.0, hh_sm_sum = 0.0; int hh_n = 0;
                            double dg_no_sum = 0.0, dg_sm_sum = 0.0; int dg_n = 0;
                            double ink_no_sum = 0.0, ink_sm_sum = 0.0; int ink_n = 0;
                            int holes_no_tot = 0, holes_sm_tot = 0;
                            int area_no_tot = 0, area_sm_tot = 0;
                            double lum_no_tot = 0.0, lum_sm_tot = 0.0;

                            for (int mi = 0; mi < MEAS_COUNT; mi++) {
                                CGGlyph g = meas_glyphs[mi];
                                if (g == 0) continue;

                                /* Reuse bitmap if an earlier spec already rendered the same CGGlyph */
                                int reuse = -1;
                                for (int prev = 0; prev < mi; prev++) {
                                    if (rendered[prev] && meas_glyphs[prev] == g) {
                                        reuse = prev;
                                        break;
                                    }
                                }
                                const CoverageBmp *bno = NULL;
                                const CoverageBmp *bsm = NULL;
                                const BBox *bb = NULL;

                                if (reuse >= 0) {
                                    bno = &bmp_no[reuse];
                                    bsm = &bmp_sm[reuse];
                                    bb  = &bb_no[reuse];
                                } else {
                                    bmp_no[mi] = render_ct_glyph(font, g, ppem, ckind, false);
                                    bmp_sm[mi] = render_ct_glyph(font, g, ppem, ckind, true);
                                    bb_no[mi]  = compute_bbox(&bmp_no[mi]);
                                    rendered[mi] = true;
                                    bno = &bmp_no[mi];
                                    bsm = &bmp_sm[mi];
                                    bb  = &bb_no[mi];
                                }

                                int valid_no = 0, valid_sm = 0;
                                double w_no = measure_latin_feature(LATIN_SPECS[mi].kind, bno, bno, bb, &valid_no);
                                double w_sm = measure_latin_feature(LATIN_SPECS[mi].kind, bsm, bno, bb, &valid_sm);
                                int valid = (valid_no && valid_sm) ? 1 : 0;

                                double i_no = bmp_ink_energy_com(bno, NULL, NULL);
                                double i_sm = bmp_ink_energy_com(bsm, NULL, NULL);
                                double di = i_sm - i_no;
                                double di_pct = (i_no > 1e-6) ? (100.0 * di / i_no) : 0.0;

                                int h_no = 0, h_sm = 0, a_no = 0, a_sm = 0;
                                double l_no = 0.0, l_sm = 0.0;
                                bool is_counter = (strcmp(LATIN_SPECS[mi].orientation, "counter") == 0);
                                if (is_counter) {
                                    measure_counters(bno, &h_no, &a_no, &l_no);
                                    measure_counters(bsm, &h_sm, &a_sm, &l_sm);
                                    holes_no_tot += h_no; holes_sm_tot += h_sm;
                                    area_no_tot += a_no;  area_sm_tot += a_sm;
                                    lum_no_tot += l_no;   lum_sm_tot += l_sm;
                                }

                                if (reuse < 0 && i_no > 1e-6) {
                                    ink_no_sum += i_no;
                                    ink_sm_sum += i_sm;
                                    ink_n++;
                                }

                                if (valid) {
                                    if (strcmp(LATIN_SPECS[mi].orientation, "vertical") == 0) {
                                        wv_no_sum += w_no; wv_sm_sum += w_sm; wv_n++;
                                    } else if (strcmp(LATIN_SPECS[mi].orientation, "horizontal") == 0) {
                                        hh_no_sum += w_no; hh_sm_sum += w_sm; hh_n++;
                                    } else if (strcmp(LATIN_SPECS[mi].orientation, "diagonal") == 0) {
                                        dg_no_sum += w_no; dg_sm_sum += w_sm; dg_n++;
                                    }
                                }

                                /* Write granular per-glyph row for linear_bow and srgb_bow */
                                if (ckind == CTX_LINEAR_BOW || ckind == CTX_SRGB_BOW) {
                                    double dw = valid ? (w_sm - w_no) : 0.0;
                                    fprintf(f_hv,
                                        "%s,%s,%s,%s,%d,%d,%s,%s,%s,%d,"
                                        "%.6f,%.6f,%.6f,%.6f,"
                                        "%.6f,%.6f,%.6f,%.4f,"
                                        "%d,%d,%d,%d,%.4f,%.4f\n",
                                        level_tag, fs->id, fs->style, fs->script, effective_wght, ppem,
                                        CTX_NAMES[ckind], LATIN_SPECS[mi].tag, LATIN_SPECS[mi].orientation, valid,
                                        w_no, w_sm, dw, 0.5 * dw,
                                        i_no, i_sm, di, di_pct,
                                        h_no, h_sm, a_no, a_sm, l_no, l_sm);
                                }
                            }

                            for (int mi = 0; mi < MEAS_COUNT; mi++) {
                                if (rendered[mi]) {
                                    free(bmp_no[mi].cov);
                                    free(bmp_sm[mi].cov);
                                }
                            }

                            double wv_no = wv_n > 0 ? (wv_no_sum / (double)wv_n) : 0.0;
                            double wv_sm = wv_n > 0 ? (wv_sm_sum / (double)wv_n) : 0.0;
                            double dwv   = wv_sm - wv_no;
                            double hh_no = hh_n > 0 ? (hh_no_sum / (double)hh_n) : 0.0;
                            double hh_sm = hh_n > 0 ? (hh_sm_sum / (double)hh_n) : 0.0;
                            double dhh   = hh_sm - hh_no;
                            double hv_rat = (fabs(dwv) > 1e-5) ? (dhh / dwv) : 0.0;
                            double dg_no = dg_n > 0 ? (dg_no_sum / (double)dg_n) : 0.0;
                            double dg_sm = dg_n > 0 ? (dg_sm_sum / (double)dg_n) : 0.0;
                            double ddg   = dg_sm - dg_no;
                            double ik_no = ink_n > 0 ? (ink_no_sum / (double)ink_n) : 0.0;
                            double ik_sm = ink_n > 0 ? (ink_sm_sum / (double)ink_n) : 0.0;
                            double dik   = ik_sm - ik_no;
                            double dik_pct = (ik_no > 1e-6) ? (100.0 * dik / ik_no) : 0.0;
                            double lum_rat = (lum_no_tot > 1e-6) ? (lum_sm_tot / lum_no_tot) : 0.0;

                            fprintf(f_dil,
                                "%s,%s,%s,%s,%s,%s,%s,%s,%s,%u,%d,%d,%s,"
                                "%.6f,%.6f,%.6f,%.6f,"
                                "%.6f,%.6f,%.6f,%.6f,%.5f,"
                                "%.6f,%.6f,%.6f,"
                                "%.6f,%.6f,%.6f,%.4f,"
                                "%d,%d,%d,%d,%.4f,%.4f,%.5f\n",
                                os_build, un.machine, level_tag, pref_host_str,
                                fs->id, fs->style, fs->script, fs->ps_name, fs->sha256,
                                fs->units_per_em, effective_wght, ppem, CTX_NAMES[ckind],
                                wv_no, wv_sm, dwv, 0.5 * dwv,
                                hh_no, hh_sm, dhh, 0.5 * dhh, hv_rat,
                                dg_no, dg_sm, ddg,
                                ik_no, ik_sm, dik, dik_pct,
                                holes_no_tot, holes_sm_tot, area_no_tot, area_sm_tot,
                                lum_no_tot, lum_sm_tot, lum_rat);
                        }
                    } else {
                        /* Non-Latin (CJK / Arabic): shaped ink & counter sweep */
                        const char *phrase = (strcmp(fs->script, "cjk") == 0)
                            ? "永国電愛鬱漢語文字明"
                            : "المعرفة والكتابة";
                        CGGlyph ml_g[MAX_ML_GLYPHS];
                        int n_ml = shape_unique_cf_glyphs(font, phrase, ml_g, MAX_ML_GLYPHS);
                        for (int ci = 0; ci < 3; ci++) {
                            RenderCtxKind ckind = MAIN_CTXS[ci];
                            double ink_no_sum = 0.0, ink_sm_sum = 0.0;
                            int holes_no_tot = 0, holes_sm_tot = 0;
                            int area_no_tot = 0, area_sm_tot = 0;
                            double lum_no_tot = 0.0, lum_sm_tot = 0.0;
                            for (int gi = 0; gi < n_ml; gi++) {
                                CoverageBmp bno = render_ct_glyph(font, ml_g[gi], ppem, ckind, false);
                                CoverageBmp bsm = render_ct_glyph(font, ml_g[gi], ppem, ckind, true);
                                ink_no_sum += bmp_ink_energy_com(&bno, NULL, NULL);
                                ink_sm_sum += bmp_ink_energy_com(&bsm, NULL, NULL);
                                int h0 = 0, h1 = 0, a0 = 0, a1 = 0;
                                double l0 = 0.0, l1 = 0.0;
                                measure_counters(&bno, &h0, &a0, &l0);
                                measure_counters(&bsm, &h1, &a1, &l1);
                                holes_no_tot += h0; holes_sm_tot += h1;
                                area_no_tot += a0;  area_sm_tot += a1;
                                lum_no_tot += l0;   lum_sm_tot += l1;
                                free(bno.cov); free(bsm.cov);
                            }
                            double ik_no = n_ml > 0 ? (ink_no_sum / (double)n_ml) : 0.0;
                            double ik_sm = n_ml > 0 ? (ink_sm_sum / (double)n_ml) : 0.0;
                            double dik = ik_sm - ik_no;
                            double dik_pct = (ik_no > 1e-6) ? (100.0 * dik / ik_no) : 0.0;
                            double lum_rat = (lum_no_tot > 1e-6) ? (lum_sm_tot / lum_no_tot) : 0.0;

                            fprintf(f_dil,
                                "%s,%s,%s,%s,%s,%s,%s,%s,%s,%u,%d,%d,%s,"
                                "0,0,0,0,0,0,0,0,0,0,0,0,"
                                "%.6f,%.6f,%.6f,%.4f,"
                                "%d,%d,%d,%d,%.4f,%.4f,%.5f\n",
                                os_build, un.machine, level_tag, pref_host_str,
                                fs->id, fs->style, fs->script, fs->ps_name, fs->sha256,
                                fs->units_per_em, effective_wght, ppem, CTX_NAMES[ckind],
                                ik_no, ik_sm, dik, dik_pct,
                                holes_no_tot, holes_sm_tot, area_no_tot, area_sm_tot,
                                lum_no_tot, lum_sm_tot, lum_rat);
                        }
                    }

                    /* 2. Full 6-Context & Polarity Comparison (alpha_only vs linear_bow vs linear_wob vs srgb_*) */
                    bool run_ctx = is_latin && (
                        (effective_wght == 400 && is_in_list(ppem, CTX_SIZES, NUM_CTX_SIZES)) ||
                        ((effective_wght == 200 || effective_wght == 700) && (ppem == 12 || ppem == 14 || ppem == 16 || ppem == 24))
                    );
                    if (run_ctx) {
                        const LatinMeasureKind V_KINDS[4] = { MEAS_VERT_I, MEAS_VERT_H, MEAS_VERT_T, MEAS_VERT_L };
                        const LatinMeasureKind H_KINDS[4] = { MEAS_HORIZ_HYPHEN, MEAS_HORIZ_EQUAL, MEAS_HORIZ_H_BAR, MEAS_HORIZ_E };
                        const UniChar CTX_CHARS[6] = { 'I', 'H', 'T', 'L', '-', '=' };
                        CGGlyph cg[6] = {0};
                        CTFontGetGlyphsForCharacters(font, CTX_CHARS, cg, 6);

                        /* Also need 'E' for H_KINDS */
                        UniChar chE = 'E';
                        CGGlyph gE = 0;
                        CTFontGetGlyphsForCharacters(font, &chE, &gE, 1);

                        int a_vs_l_no_px = 0, a_vs_l_no_max = 0;
                        double a_vs_l_no_l1 = 0.0;
                        int a_vs_l_sm_px = 0, a_vs_l_sm_max = 0;
                        double a_vs_l_sm_l1 = 0.0;
                        int sm_chg[CTX_COUNT] = {0};
                        int srgbbow_chroma = 0;
                        double wv_no[CTX_COUNT] = {0}, wv_sm[CTX_COUNT] = {0};
                        int wv_cnt[CTX_COUNT] = {0};
                        double hh_no[CTX_COUNT] = {0}, hh_sm[CTX_COUNT] = {0};
                        int hh_cnt[CTX_COUNT] = {0};
                        double ik_no[CTX_COUNT] = {0}, ik_sm[CTX_COUNT] = {0};

                        /* Compare alpha_only vs linear_bow pixel-by-pixel across {I, H, T, L, -, =, E} */
                        CGGlyph all_cg[7] = { cg[0], cg[1], cg[2], cg[3], cg[4], cg[5], gE };
                        for (int gi = 0; gi < 7; gi++) {
                            if (all_cg[gi] == 0) continue;
                            CoverageBmp bno[CTX_COUNT];
                            CoverageBmp bsm[CTX_COUNT];
                            BBox bb_ref = {0, 0, 0, 0, 0};

                            for (int c = 0; c < CTX_COUNT; c++) {
                                bno[c] = render_ct_glyph(font, all_cg[gi], ppem, (RenderCtxKind)c, false);
                                bsm[c] = render_ct_glyph(font, all_cg[gi], ppem, (RenderCtxKind)c, true);
                                if (c == CTX_SRGB_BOW && bsm[c].max_rgb_chroma > srgbbow_chroma) {
                                    srgbbow_chroma = bsm[c].max_rgb_chroma;
                                }
                                int npix = bno[c].width * bno[c].height;
                                for (int p = 0; p < npix; p++) {
                                    if (bno[c].cov[p] != bsm[c].cov[p]) sm_chg[c]++;
                                }
                                ik_no[c] += bmp_ink_energy_com(&bno[c], NULL, NULL);
                                ik_sm[c] += bmp_ink_energy_com(&bsm[c], NULL, NULL);
                            }
                            bb_ref = compute_bbox(&bno[CTX_LINEAR_BOW]);

                            /* Direct pixel comparison: alpha_only vs linear_bow */
                            int npix = bno[CTX_ALPHA_ONLY].width * bno[CTX_ALPHA_ONLY].height;
                            for (int p = 0; p < npix; p++) {
                                int d0 = abs((int)bno[CTX_ALPHA_ONLY].cov[p] - (int)bno[CTX_LINEAR_BOW].cov[p]);
                                if (d0 > 1) a_vs_l_no_px++;
                                if (d0 > a_vs_l_no_max) a_vs_l_no_max = d0;
                                a_vs_l_no_l1 += (double)d0 / 255.0;

                                int d1 = abs((int)bsm[CTX_ALPHA_ONLY].cov[p] - (int)bsm[CTX_LINEAR_BOW].cov[p]);
                                if (d1 > 1) a_vs_l_sm_px++;
                                if (d1 > a_vs_l_sm_max) a_vs_l_sm_max = d1;
                                a_vs_l_sm_l1 += (double)d1 / 255.0;
                            }

                            /* Vertical stem measures on I, H, T, L */
                            if (gi < 4) {
                                for (int c = 0; c < CTX_COUNT; c++) {
                                    int v0 = 0, v1 = 0;
                                    double x0 = measure_latin_feature(V_KINDS[gi], &bno[c], &bno[CTX_LINEAR_BOW], &bb_ref, &v0);
                                    double x1 = measure_latin_feature(V_KINDS[gi], &bsm[c], &bno[CTX_LINEAR_BOW], &bb_ref, &v1);
                                    if (v0 && v1) { wv_no[c] += x0; wv_sm[c] += x1; wv_cnt[c]++; }
                                }
                            }
                            /* Horizontal stem measures on -, =, H_bar, E */
                            int h_idx = -1;
                            if (gi == 4) h_idx = 0;      /* - */
                            else if (gi == 5) h_idx = 1; /* = */
                            else if (gi == 1) h_idx = 2; /* H_bar */
                            else if (gi == 6) h_idx = 3; /* E */
                            if (h_idx >= 0) {
                                for (int c = 0; c < CTX_COUNT; c++) {
                                    int v0 = 0, v1 = 0;
                                    double x0 = measure_latin_feature(H_KINDS[h_idx], &bno[c], &bno[CTX_LINEAR_BOW], &bb_ref, &v0);
                                    double x1 = measure_latin_feature(H_KINDS[h_idx], &bsm[c], &bno[CTX_LINEAR_BOW], &bb_ref, &v1);
                                    if (v0 && v1) { hh_no[c] += x0; hh_sm[c] += x1; hh_cnt[c]++; }
                                }
                            }

                            for (int c = 0; c < CTX_COUNT; c++) {
                                free(bno[c].cov);
                                free(bsm[c].cov);
                            }
                        }

                        fprintf(f_ctx,
                            "%s,%s,%s,%d,%d,"
                            "%d,%d,%.4f,%d,%d,%.4f,"
                            "%d,%d,%d,%d,%d,%d,%d",
                            level_tag, fs->id, fs->style, effective_wght, ppem,
                            a_vs_l_no_px, a_vs_l_no_max, a_vs_l_no_l1,
                            a_vs_l_sm_px, a_vs_l_sm_max, a_vs_l_sm_l1,
                            sm_chg[CTX_ALPHA_ONLY], sm_chg[CTX_LINEAR_BOW], sm_chg[CTX_LINEAR_WOB],
                            sm_chg[CTX_SRGB_BOW], sm_chg[CTX_SRGB_WOB], sm_chg[CTX_SRGB_BLUE],
                            srgbbow_chroma);

                        for (int c = 0; c < CTX_COUNT; c++) {
                            double a0 = wv_cnt[c] > 0 ? wv_no[c] / (double)wv_cnt[c] : 0.0;
                            double a1 = wv_cnt[c] > 0 ? wv_sm[c] / (double)wv_cnt[c] : 0.0;
                            fprintf(f_ctx, ",%.6f,%.6f", a0, a1);
                        }
                        for (int c = 0; c < CTX_COUNT; c++) {
                            double a0 = hh_cnt[c] > 0 ? hh_no[c] / (double)hh_cnt[c] : 0.0;
                            double a1 = hh_cnt[c] > 0 ? hh_sm[c] / (double)hh_cnt[c] : 0.0;
                            fprintf(f_ctx, ",%.6f,%.6f", a0, a1);
                        }
                        for (int c = 0; c < CTX_COUNT; c++) {
                            double pct = (ik_no[c] > 1e-6) ? (100.0 * (ik_sm[c] - ik_no[c]) / ik_no[c]) : 0.0;
                            fprintf(f_ctx, ",%.4f", pct);
                        }
                        fprintf(f_ctx, "\n");
                    }

                    /* 3. Fractional Glyph Origin Sweep (Subpixel Positioning x Quantization) */
                    int n_phases = 0;
                    if (is_latin && effective_wght == 400 &&
                        (strcmp(fs->style, "var_sans") == 0 || strcmp(fs->style, "sans_reg") == 0 ||
                         strcmp(fs->style, "serif") == 0 || strcmp(fs->style, "mono") == 0)) {
                        if (is_in_list(ppem, SUBPX_SIZES_16, NUM_SUBPX_SIZES_16)) n_phases = 16;
                        else if (is_in_list(ppem, SUBPX_SIZES_8, NUM_SUBPX_SIZES_8)) n_phases = 8;
                    }
                    if (n_phases > 0) {
                        const UniChar SUB_CHARS[5] = { 'I', 'H', 'n', 'e', 'o' };
                        const char *SUB_TAGS[5] = { "I", "H", "n", "e", "o" };
                        CGGlyph sg[5] = {0};
                        CTFontGetGlyphsForCharacters(font, SUB_CHARS, sg, 5);

                        for (int gi = 0; gi < 5; gi++) {
                            if (sg[gi] == 0) continue;
                            for (int sm = 0; sm <= 1; sm++) {
                                for (int sp = 0; sp <= 1; sp++) {
                                    for (int sq = 0; sq <= 1; sq++) {
                                        double xcom[16], energy[16], ink[16];
                                        uint64_t hashes[16];
                                        for (int pi = 0; pi < n_phases; pi++) {
                                            double dx = (double)pi / (double)n_phases;
                                            CoverageBmp b = render_ct_glyph_ex(
                                                font, sg[gi], ppem, dx, CTX_LINEAR_BOW,
                                                sm != 0, sp != 0, sq != 0);
                                            ink[pi] = bmp_ink_energy_com(&b, &energy[pi], &xcom[pi]);
                                            hashes[pi] = hash_bitmap_fnv1a(&b);
                                            free(b.cov);
                                        }

                                        double e_min = energy[0], e_max = energy[0];
                                        double i_min = ink[0], i_max = ink[0];
                                        double max_com_err = 0.0;
                                        int distinct = 0;
                                        for (int pi = 0; pi < n_phases; pi++) {
                                            if (energy[pi] < e_min) e_min = energy[pi];
                                            if (energy[pi] > e_max) e_max = energy[pi];
                                            if (ink[pi] < i_min) i_min = ink[pi];
                                            if (ink[pi] > i_max) i_max = ink[pi];
                                            double dx = (double)pi / (double)n_phases;
                                            double cerr = fabs((xcom[pi] - xcom[0]) - dx);
                                            if (cerr > max_com_err) max_com_err = cerr;
                                            int seen = 0;
                                            for (int pj = 0; pj < pi; pj++) {
                                                if (hashes[pj] == hashes[pi]) { seen = 1; break; }
                                            }
                                            if (!seen) distinct++;
                                        }
                                        double e_swing = (e_max > 1e-6) ? (100.0 * (e_max - e_min) / e_max) : 0.0;
                                        double i_swing = (i_max > 1e-6) ? (100.0 * (i_max - i_min) / i_max) : 0.0;

                                        for (int pi = 0; pi < n_phases; pi++) {
                                            double dx = (double)pi / (double)n_phases;
                                            double cerr = (xcom[pi] - xcom[0]) - dx;
                                            fprintf(f_sub,
                                                "%s,%s,%s,%d,%d,%s,%d,%d,%d,%d,%d,%.6f,"
                                                "%.6f,%.6f,%.6f,%.6f,%016llx,"
                                                "%.4f,%.4f,%d,%.6f\n",
                                                level_tag, fs->id, fs->style, effective_wght, ppem, SUB_TAGS[gi],
                                                sm, sp, sq, n_phases, pi, dx,
                                                xcom[pi], cerr, energy[pi], ink[pi], (unsigned long long)hashes[pi],
                                                e_swing, i_swing, distinct, max_com_err);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    CFRelease(font);
                } /* end ppem loop */

                CFRelease(desc);
            } /* end wght loop */
        } /* end font loop */

        fclose(f_dil);
        fclose(f_hv);
        fclose(f_ctx);
        fclose(f_sub);

        for (int fi = 0; fi < n_fonts; fi++) {
            if (base_descs[fi]) CFRelease(base_descs[fi]);
        }

        printf("Completed macOS sweep (level=%s) -> %s\n", level_tag, out_dir);
    }
    return 0;
}
