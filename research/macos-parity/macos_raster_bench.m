/*
 * macOS CoreText / CoreGraphics Reference Rasterization Harness (Hardened Parity)
 *
 * Compiles on macOS with:
 *   clang -O2 -fobjc-arc macos_raster_bench.m \
 *     -framework CoreText -framework CoreGraphics -framework Foundation \
 *     -lm -o macos_raster_bench
 *
 * Parity with Clearstem's hardened Linux corpus_bench.c:
 *   - Uses piecewise IEC 61966-2-1 kCGColorSpaceSRGB and kCGColorSpaceLinearSRGB
 *     (NOT GenericGrayGamma2_2), PLUS a pure kCGImageAlphaOnly mask context so
 *     geometric coverage is cleanly separated from compositing gamma!
 *   - Tests Black-on-White (#000/#FFF), White-on-Black (#FFF/#000), and
 *     Colored (#007AFF on #FFF) alongside pure alpha coverage.
 *   - Explicitly measures smooth_vs_nosmooth pixel diff to verify whether
 *     CGContextSetShouldSmoothFonts(YES) actually alters pixels on the host macOS.
 *   - Shapes real multilingual phrases via CoreText (CTLine/CTRun) across all 13
 *     scripts matching research/font-corpus/corpus_bench.c.
 *   - Honors font collection index (--index) and variable-font 'wght' axis (--wght).
 *   - Reports avg & per-glyph normalized ink (ink / ppem^2), exact multi-hole
 *     connected-component counter counts, and fractional subpixel energy swing.
 */
#import <Foundation/Foundation.h>
#import <CoreText/CoreText.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CommonCrypto/CommonDigest.h>
#include <sys/utsname.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>

typedef struct {
    const char *script;
    const char *sample_utf8;
    const char *counters_utf8;
} ScriptSpec;

static const ScriptSpec SCRIPTS[] = {
    { "latin",      "HeanogsmRM",         "eoag8Bdp" },
    { "cyrillic",   "НеаногсмРМ",         "еоавфд" },
    { "greek",      "ΗεανογσμΡΜ",         "οαθδφρ" },
    { "arabic",     "المعرفة والكتابة",   "موهقف" },
    { "hebrew",     "שלום עולם טוב",      "סםטפ" },
    { "devanagari", "हिन्दी व्याकरण",      "कगपबमव" },
    { "bengali",    "বাংলা সাহিত্য",       "কবমভ" },
    { "gujarati",   "ગુજરાતી ભાષા",       "કપબમ" },
    { "tamil",      "தமிழ் மொழி",          "கதபம" },
    { "thai",       "ภาษาไทยสวยงาม",      "กขดนมอ" },
    { "armenian",   "Հայերեն գիրք",       "աբդօ" },
    { "georgian",   "ქართული ენა",        "აბდო" },
    { "cjk",        "永国電愛鬱漢語文字明", "国電日口目明" },
};

static const ScriptSpec *find_script(const char *name) {
    size_t n = sizeof(SCRIPTS) / sizeof(SCRIPTS[0]);
    for (size_t i = 0; i < n; i++) {
        if (strcmp(SCRIPTS[i].script, name) == 0) return &SCRIPTS[i];
    }
    return &SCRIPTS[0];
}

typedef enum {
    RENDER_ALPHA_SMOOTH = 0,       /* Pure geometric coverage mask (kCGImageAlphaOnly), smooth=YES */
    RENDER_ALPHA_NOSMOOTH = 1,     /* Pure geometric coverage mask (kCGImageAlphaOnly), smooth=NO  */
    RENDER_BOW_SRGB_SMOOTH = 2,    /* Black on White in kCGColorSpaceSRGB, smooth=YES */
    RENDER_BOW_SRGB_NOSMOOTH = 3,  /* Black on White in kCGColorSpaceSRGB, smooth=NO  */
    RENDER_WOB_SRGB_SMOOTH = 4,    /* White on Black in kCGColorSpaceSRGB, smooth=YES */
    RENDER_BLUE_SRGB_SMOOTH = 5,   /* #007AFF on White in kCGColorSpaceSRGB, smooth=YES */
    RENDER_BOW_LINEAR_SMOOTH = 6,  /* Black on White in kCGColorSpaceLinearSRGB, smooth=YES */
    RENDER_BOW_LINEAR_NOSMOOTH = 7,/* Black on White in kCGColorSpaceLinearSRGB, smooth=NO  */
    RENDER_MODE_COUNT = 8
} RenderMode;

static const char *MODE_NAMES[RENDER_MODE_COUNT] = {
    "alpha_only_smooth",
    "alpha_only_nosmooth",
    "bow_srgb_smooth",
    "bow_srgb_nosmooth",
    "wob_srgb_smooth",
    "blue_srgb_smooth",
    "bow_linear_smooth",
    "bow_linear_nosmooth"
};

typedef struct {
    int width, height;
    uint8_t *cov; /* Effective normalized ink intensity 0..255 */
} CoverageBmp;

static CoverageBmp render_ct_glyph(CTFontRef font, CGGlyph glyph, double ppem,
                                   double dx, RenderMode mode) {
    int pad = (int)ceil(ppem) + 10;
    int W = pad * 2, H = pad * 2;
    uint8_t *cov = calloc((size_t)(W * H), 1);

    BOOL smooth = (mode != RENDER_ALPHA_NOSMOOTH &&
                   mode != RENDER_BOW_SRGB_NOSMOOTH &&
                   mode != RENDER_BOW_LINEAR_NOSMOOTH);
    CGPoint pos = CGPointMake(pad / 2.0 + dx, pad / 2.0);

    if (mode == RENDER_ALPHA_SMOOTH || mode == RENDER_ALPHA_NOSMOOTH) {
        /* Pure geometric alpha mask: NO color space conversion or compositing gamma */
        CGContextRef ctx = CGBitmapContextCreate(cov, (size_t)W, (size_t)H, 8, (size_t)W,
                                                 NULL, (CGBitmapInfo)kCGImageAlphaOnly);
        CGContextSetAllowsAntialiasing(ctx, true);
        CGContextSetShouldAntialias(ctx, true);
        CGContextSetAllowsFontSmoothing(ctx, smooth);
        CGContextSetShouldSmoothFonts(ctx, smooth);
        CGContextSetAllowsFontSubpixelPositioning(ctx, true);
        CGContextSetShouldSubpixelPositionFonts(ctx, true);
        CTFontDrawGlyphs(font, &glyph, &pos, 1, ctx);
        CGContextRelease(ctx);
        CoverageBmp out = { W, H, cov };
        return out;
    }

    uint8_t *rgba = calloc((size_t)(W * H * 4), 1);
    BOOL is_linear = (mode == RENDER_BOW_LINEAR_SMOOTH || mode == RENDER_BOW_LINEAR_NOSMOOTH);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(
        is_linear ? kCGColorSpaceLinearSRGB : kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(
        rgba, (size_t)W, (size_t)H, 8, (size_t)(W * 4), cs,
        (CGBitmapInfo)(kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big));

    /* Fill background */
    if (mode == RENDER_WOB_SRGB_SMOOTH) {
        CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, 1.0);
    } else {
        CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
    }
    CGContextFillRect(ctx, CGRectMake(0, 0, W, H));

    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetShouldAntialias(ctx, true);
    CGContextSetAllowsFontSmoothing(ctx, smooth);
    CGContextSetShouldSmoothFonts(ctx, smooth);
    CGContextSetAllowsFontSubpixelPositioning(ctx, true);
    CGContextSetShouldSubpixelPositionFonts(ctx, true);

    if (mode == RENDER_WOB_SRGB_SMOOTH) {
        CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
    } else if (mode == RENDER_BLUE_SRGB_SMOOTH) {
        CGContextSetRGBFillColor(ctx, 0.0, 122.0 / 255.0, 1.0, 1.0); /* #007AFF */
    } else {
        CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, 1.0);
    }

    CTFontDrawGlyphs(font, &glyph, &pos, 1, ctx);
    CGContextRelease(ctx);
    CGColorSpaceRelease(cs);

    for (int i = 0; i < W * H; i++) {
        uint8_t r = rgba[i * 4 + 0];
        uint8_t g = rgba[i * 4 + 1];
        uint8_t b = rgba[i * 4 + 2];
        if (mode == RENDER_WOB_SRGB_SMOOTH) {
            cov[i] = (uint8_t)((r + g + b + 1) / 3);
        } else if (mode == RENDER_BLUE_SRGB_SMOOTH) {
            /* Effective alpha estimated from red channel: bg=255 -> fg=0 */
            cov[i] = (uint8_t)(255 - r);
        } else {
            cov[i] = (uint8_t)(255 - ((r + g + b + 1) / 3));
        }
    }
    free(rgba);
    CoverageBmp out = { W, H, cov };
    return out;
}

static int shape_unique_ct_glyphs(CTFontRef font, const char *utf8, CGGlyph *out, int max_n) {
    NSString *str = [NSString stringWithUTF8String:utf8];
    NSDictionary *attrs = @{ (__bridge NSString *)kCTFontAttributeName: (__bridge id)font };
    NSAttributedString *astr = [[NSAttributedString alloc] initWithString:str attributes:attrs];
    CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)astr);
    CFArrayRef runs = CTLineGetGlyphRuns(line);
    int n = 0;
    for (CFIndex r = 0; r < CFArrayGetCount(runs) && n < max_n; r++) {
        CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, r);
        CFIndex cnt = CTRunGetGlyphCount(run);
        CGGlyph *tmp = calloc((size_t)cnt, sizeof(CGGlyph));
        CTRunGetGlyphs(run, CFRangeMake(0, cnt), tmp);
        for (CFIndex i = 0; i < cnt && n < max_n; i++) {
            CGGlyph g = tmp[i];
            if (g == 0) continue;
            CGRect bb = CTFontGetBoundingRectsForGlyphs(font, kCTFontOrientationHorizontal, &g, NULL, 1);
            if (bb.size.width <= 0.0 || bb.size.height <= 0.0) continue;
            int dup = 0;
            for (int j = 0; j < n; j++) if (out[j] == g) { dup = 1; break; }
            if (!dup) out[n++] = g;
        }
        free(tmp);
    }
    CFRelease(line);
    return n;
}

static double bmp_ink_and_energy(const CoverageBmp *b, double *out_energy) {
    double s = 0.0, s2 = 0.0;
    for (int i = 0; i < b->width * b->height; i++) {
        double a = b->cov[i] / 255.0;
        s += a;
        s2 += a * a;
    }
    if (out_energy) *out_energy = (s > 1e-6) ? (s2 / s) : 0.0;
    return s;
}

static void count_holes(const CoverageBmp *b, int *out_holes, int *out_area) {
    int w = b->width, h = b->height;
    uint8_t *vis = calloc((size_t)(w * h), 1);
    int *qx = malloc((size_t)(w * h) * sizeof(int));
    int *qy = malloc((size_t)(w * h) * sizeof(int));
    const int dx[4] = { 1, -1, 0, 0 };
    const int dy[4] = { 0, 0, 1, -1 };

    int head = 0, tail = 0;
    vis[0] = 1; qx[tail] = 0; qy[tail] = 0; tail++;
    while (head < tail) {
        int x = qx[head], y = qy[head]; head++;
        for (int k = 0; k < 4; k++) {
            int nx = x + dx[k], ny = y + dy[k];
            if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
            int idx = ny * w + nx;
            if (!vis[idx] && b->cov[idx] < 128) {
                vis[idx] = 1; qx[tail] = nx; qy[tail] = ny; tail++;
            }
        }
    }

    int holes = 0, area = 0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int idx = y * w + x;
            if (!vis[idx] && b->cov[idx] < 128) {
                holes++;
                head = 0; tail = 0;
                vis[idx] = 2; qx[tail] = x; qy[tail] = y; tail++;
                while (head < tail) {
                    int cx = qx[head], cy = qy[head]; head++;
                    area++;
                    for (int k = 0; k < 4; k++) {
                        int nx = cx + dx[k], ny = cy + dy[k];
                        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                        int nidx = ny * w + nx;
                        if (!vis[nidx] && b->cov[nidx] < 128) {
                            vis[nidx] = 2; qx[tail] = nx; qy[tail] = ny; tail++;
                        }
                    }
                }
            }
        }
    }
    free(vis); free(qx); free(qy);
    *out_holes = holes; *out_area = area;
}

static CTFontDescriptorRef make_descriptor(const char *path, int face_index, int wght) {
    NSString *nsPath = [NSString stringWithUTF8String:path];
    CFURLRef url = (__bridge CFURLRef)[NSURL fileURLWithPath:nsPath];
    CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL(url);
    if (!descs || CFArrayGetCount(descs) == 0) return NULL;
    CFIndex cnt = CFArrayGetCount(descs);
    CFIndex idx = (face_index >= 0 && face_index < cnt) ? face_index : 0;
    BOOL isCollection = ([[nsPath pathExtension] caseInsensitiveCompare:@"ttc"] == NSOrderedSame ||
                         [[nsPath pathExtension] caseInsensitiveCompare:@"otc"] == NSOrderedSame);
    if (face_index == 0 && cnt > 1 && !isCollection) {
        for (CFIndex i = 0; i < cnt; i++) {
            CTFontDescriptorRef cand = (CTFontDescriptorRef)CFArrayGetValueAtIndex(descs, i);
            CFStringRef style = (CFStringRef)CTFontDescriptorCopyAttribute(cand, kCTFontStyleNameAttribute);
            if (style) {
                BOOL isReg = (CFStringCompare(style, CFSTR("Regular"), 0) == kCFCompareEqualTo);
                CFRelease(style);
                if (isReg) { idx = i; break; }
            }
        }
    }
    CTFontDescriptorRef base = (CTFontDescriptorRef)CFRetain(CFArrayGetValueAtIndex(descs, idx));
    CFRelease(descs);

    if (wght > 0) {
        /* OpenType 'wght' tag = 0x77676874 */
        NSDictionary *varDict = @{ @(0x77676874): @((double)wght) };
        NSDictionary *attrs = @{ (__bridge NSString *)kCTFontVariationAttribute: varDict };
        CTFontDescriptorRef varied = CTFontDescriptorCreateCopyWithAttributes(base, (__bridge CFDictionaryRef)attrs);
        CFRelease(base);
        return varied;
    }
    return base;
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc < 3) {
            fprintf(stderr, "usage: %s <font.ttf|otf|ttc> <out.csv> [--index N] [--wght W] [--script NAME]\n", argv[0]);
            return 1;
        }
        const char *font_path = argv[1];
        const char *out_path  = argv[2];
        int face_index = 0, wght = 0;
        const char *script_name = "latin";
        for (int i = 3; i < argc; i++) {
            if (strcmp(argv[i], "--index") == 0 && i + 1 < argc) face_index = atoi(argv[++i]);
            else if (strcmp(argv[i], "--wght") == 0 && i + 1 < argc) wght = atoi(argv[++i]);
            else if (strcmp(argv[i], "--script") == 0 && i + 1 < argc) script_name = argv[++i];
        }

        CTFontDescriptorRef desc = make_descriptor(font_path, face_index, wght);
        if (!desc) {
            fprintf(stderr, "Failed to load font descriptor from %s\n", font_path);
            return 2;
        }
        const ScriptSpec *ss = find_script(script_name);

        /* Provenance: macOS build, CPU arch, AppleFontSmoothing defaults, and font SHA-256 */
        struct utsname un;
        uname(&un);
        NSString *osVer = [[NSProcessInfo processInfo] operatingSystemVersionString];
        NSUserDefaults *defs = [NSUserDefaults standardUserDefaults];
        id smoothPref = [defs objectForKey:@"AppleFontSmoothing"];
        id smoothDisabled = [defs objectForKey:@"CGFontRenderingFontSmoothingDisabled"];

        NSData *fontBytes = [NSData dataWithContentsOfFile:[NSString stringWithUTF8String:font_path]];
        unsigned char digest[CC_SHA256_DIGEST_LENGTH] = {0};
        if (fontBytes) CC_SHA256(fontBytes.bytes, (CC_LONG)fontBytes.length, digest);
        char sha_hex[65] = {0};
        for (int i = 0; i < CC_SHA256_DIGEST_LENGTH; i++) sprintf(sha_hex + i * 2, "%02x", digest[i]);

        /* Verify empirically:
         *  (a) whether CGContextSetShouldSmoothFonts changes pixels @ 14 ppem
         *  (b) whether kCGImageAlphaOnly matches kCGColorSpaceLinearSRGB RGB (nosmooth) */
        CTFontRef f14 = CTFontCreateWithFontDescriptor(desc, 14.0, NULL);
        CGGlyph sample_g[24] = {0}, counter_g[24] = {0};
        int n_sample = shape_unique_ct_glyphs(f14, ss->sample_utf8, sample_g, 12);
        int n_counter = shape_unique_ct_glyphs(f14, ss->counters_utf8, counter_g, 10);

        int smooth_changed_alpha = 0, smooth_changed_srgb = 0, alpha_vs_linrgb_diff = 0;
        int alpha_vs_linrgb_max = 0;
        double smooth_l1_srgb = 0.0, alpha_vs_linrgb_l1 = 0.0;
        for (int i = 0; i < n_sample; i++) {
            CoverageBmp a1 = render_ct_glyph(f14, sample_g[i], 14.0, 0.0, RENDER_ALPHA_SMOOTH);
            CoverageBmp a0 = render_ct_glyph(f14, sample_g[i], 14.0, 0.0, RENDER_ALPHA_NOSMOOTH);
            CoverageBmp s1 = render_ct_glyph(f14, sample_g[i], 14.0, 0.0, RENDER_BOW_SRGB_SMOOTH);
            CoverageBmp s0 = render_ct_glyph(f14, sample_g[i], 14.0, 0.0, RENDER_BOW_SRGB_NOSMOOTH);
            CoverageBmp l0 = render_ct_glyph(f14, sample_g[i], 14.0, 0.0, RENDER_BOW_LINEAR_NOSMOOTH);
            for (int p = 0; p < a1.width * a1.height; p++) {
                if (a1.cov[p] != a0.cov[p]) smooth_changed_alpha++;
                if (s1.cov[p] != s0.cov[p]) {
                    smooth_changed_srgb++;
                    smooth_l1_srgb += fabs((double)s1.cov[p] - (double)s0.cov[p]) / 255.0;
                }
                int ad = abs((int)a0.cov[p] - (int)l0.cov[p]);
                if (ad > 1) alpha_vs_linrgb_diff++;
                if (ad > alpha_vs_linrgb_max) alpha_vs_linrgb_max = ad;
                alpha_vs_linrgb_l1 += ad / 255.0;
            }
            free(a1.cov); free(a0.cov); free(s1.cov); free(s0.cov); free(l0.cov);
        }
        printf("macOS CoreText verification (%s, arch=%s):\n", [osVer UTF8String], un.machine);
        printf("  font=%s sha256=%s\n", font_path, sha_hex);
        printf("  prefs: AppleFontSmoothing=%s, CGFontRenderingFontSmoothingDisabled=%s\n",
               smoothPref ? [[smoothPref description] UTF8String] : "(unset)",
               smoothDisabled ? [[smoothDisabled description] UTF8String] : "(unset)");
        printf("  @ 14 ppem (%d shaped glyphs, script=%s, wght=%d):\n", n_sample, script_name, wght);
        printf("    smooth vs nosmooth:     alpha_only=%d px, bow_srgb=%d px (L1=%.3f)\n",
               smooth_changed_alpha, smooth_changed_srgb, smooth_l1_srgb);
        printf("    alpha_only vs lin_rgb (nosmooth): diff>1=%d px, max_diff=%d, L1=%.3f\n",
               alpha_vs_linrgb_diff, alpha_vs_linrgb_max, alpha_vs_linrgb_l1);
        CFRelease(f14);

        FILE *out = fopen(out_path, "w");
        fprintf(out, "# os=\"%s\" arch=%s font_sha256=%s AppleFontSmoothing=%s CGFontRenderingFontSmoothingDisabled=%s "
                     "smooth_changed_alpha_px=%d smooth_changed_srgb_px=%d alpha_vs_linrgb_max_diff=%d\n",
                [osVer UTF8String], un.machine, sha_hex,
                smoothPref ? [[smoothPref description] UTF8String] : "unset",
                smoothDisabled ? [[smoothDisabled description] UTF8String] : "unset",
                smooth_changed_alpha, smooth_changed_srgb, alpha_vs_linrgb_max);
        fprintf(out, "mode,script,wght,ppem,n_glyphs,avg_norm_ink,first_glyph_norm_ink,"
                     "holes_12,area_12,subpixel_energy_swing_pct,smooth_changed_srgb_px\n");

        for (int m = 0; m < RENDER_MODE_COUNT; m++) {
            for (int pp = 8; pp <= 32; pp++) {
                CTFontRef font = CTFontCreateWithFontDescriptor(desc, (CGFloat)pp, NULL);
                double inv_area = 1.0 / ((double)pp * (double)pp);
                double sum_ink = 0.0, first_norm = 0.0;

                for (int i = 0; i < n_sample; i++) {
                    CoverageBmp b = render_ct_glyph(font, sample_g[i], pp, 0.0, (RenderMode)m);
                    double ink = bmp_ink_and_energy(&b, NULL);
                    sum_ink += ink;
                    if (i == 0) first_norm = ink * inv_area;
                    free(b.cov);
                }

                int holes12 = 0, area12 = 0;
                if (pp == 12) {
                    for (int i = 0; i < n_counter; i++) {
                        CoverageBmp b = render_ct_glyph(font, counter_g[i], 12.0, 0.0, (RenderMode)m);
                        int h = 0, a = 0;
                        count_holes(&b, &h, &a);
                        holes12 += h; area12 += a;
                        free(b.cov);
                    }
                }

                double swing = 0.0;
                if (pp == 14) {
                    double sum_sw = 0.0;
                    for (int i = 0; i < n_sample; i++) {
                        double en[4];
                        for (int s = 0; s < 4; s++) {
                            CoverageBmp b = render_ct_glyph(font, sample_g[i], 14.0, s * 0.25, (RenderMode)m);
                            bmp_ink_and_energy(&b, &en[s]);
                            free(b.cov);
                        }
                        double mn = en[0], mx = en[0];
                        for (int s = 1; s < 4; s++) { if (en[s] < mn) mn = en[s]; if (en[s] > mx) mx = en[s]; }
                        if (mx > 1e-6) sum_sw += (mx - mn) / mx * 100.0;
                    }
                    swing = (n_sample > 0) ? (sum_sw / n_sample) : 0.0;
                }

                fprintf(out, "%s,%s,%d,%d,%d,%.6f,%.6f,%d,%d,%.3f,%d\n",
                        MODE_NAMES[m], script_name, wght, pp, n_sample,
                        (n_sample > 0) ? ((sum_ink / n_sample) * inv_area) : 0.0,
                        first_norm, holes12, area12, swing, smooth_changed_srgb);
                CFRelease(font);
            }
        }
        fclose(out);
        CFRelease(desc);
        printf("Wrote hardened macOS CoreText reference CSV to %s\n", out_path);
    }
    return 0;
}
