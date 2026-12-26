/*
 * Clearstem macOS CoreText / CoreGraphics Glyph Positioning & Kerning Parity Harness
 *
 * Companion to ../positioning_corpus_bench.c and ../../macos-parity/macos_raster_bench.m.
 * Run on macOS with identical SHA-256 font binaries (e.g., InterVariable.ttf,
 * IBMPlexSans-Regular-1.3.6.ttf) to compare CoreText/CoreGraphics directly against
 * unrounded HarfBuzz design-space and Linux stacks (Pango/Cairo/GTK4, Qt6, Chromium/Skia).
 *
 * Measures:
 *   1. CoreText CTLine/CTRun pairwise kerning advances (AV, To, Wa, Ty, LT, Ve, Yo, P., F,, Te, Va, We)
 *   2. Cumulative 520-char paragraph advance & line-wrap stability across 100%..200% backing scales
 *   3. CoreGraphics rendered glyph centroid (x_com), contrast-energy swing, and distinct bitmap
 *      hash count across dx = k/16 (k=0..15) under all 4 combinations of:
 *        - CGContextSetShouldSubpixelPositionFonts (YES / NO)
 *        - CGContextSetShouldSubpixelQuantizeFonts (YES / NO)
 *      (Empirically identifies Apple's internal subpixel quantization bucket count!)
 *
 * Build on macOS:
 *   clang -O2 -Wall -Wextra -fobjc-arc \
 *     -framework CoreText -framework CoreGraphics -framework Foundation -framework CoreFoundation \
 *     macos_positioning_bench.m -o macos_positioning_bench
 *
 * Run on macOS:
 *   ./macos_positioning_bench /path/to/InterVariable.ttf results_macos_positioning.csv
 */

#import <Foundation/Foundation.h>
#import <CoreText/CoreText.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CommonCrypto/CommonDigest.h>
#include <stdio.h>
#include <math.h>
#include <stdint.h>

static const char *LATIN_PARAGRAPH =
    "Typography in modern desktop environments depends on two distinct stages: "
    "OpenType shaping and glyph rasterization. When a layout engine prematurely rounds "
    "each glyph advance to an integer pixel boundary, subtle kerning pairs such as AV, "
    "To, Wa, Ty, LT, Ve, Yo, P., and F, collapse into coarse staircase steps. Across a "
    "full line of ordinary prose, individual rounding residuals accumulate into visible "
    "word-spacing jitter, uneven rhythm around narrow characters like i, l, r, t, and f, "
    "and unexpected line-break reflows whenever display scaling changes from 100% to 125%, "
    "133%, 150%, 175%, or 200%.";

static const char *KERN_PAIRS[] = {
    "AV", "To", "Wa", "Ty", "LT", "Ve", "Yo", "P.", "F,", "Te", "Va", "We"
};
static const int NUM_PAIRS = 12;

static NSString *sha256_file(NSString *path) {
    NSData *data = [NSData dataWithContentsOfFile:path];
    if (!data) return @"unknown";
    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(data.bytes, (CC_LONG)data.length, digest);
    NSMutableString *hex = [NSMutableString stringWithCapacity:CC_SHA256_DIGEST_LENGTH * 2];
    for (int i = 0; i < CC_SHA256_DIGEST_LENGTH; i++)
        [hex appendFormat:@"%02x", digest[i]];
    return hex;
}

static CTFontRef create_font_from_file(NSString *path, CGFloat size_px, int wght) {
    NSURL *url = [NSURL fileURLWithPath:path];
    CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL((__bridge CFURLRef)url);
    if (!descs || CFArrayGetCount(descs) == 0) {
        if (descs) CFRelease(descs);
        return NULL;
    }
    CFIndex cnt = CFArrayGetCount(descs);
    CFIndex idx = 0;
    BOOL isCollection = ([[path pathExtension] caseInsensitiveCompare:@"ttc"] == NSOrderedSame ||
                         [[path pathExtension] caseInsensitiveCompare:@"otc"] == NSOrderedSame);
    if (cnt > 1 && !isCollection) {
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
    CTFontDescriptorRef desc = base;
    if (wght > 0) {
        NSDictionary *varDict = @{ @(0x77676874): @((double)wght) };
        NSDictionary *attrs = @{ (__bridge NSString *)kCTFontVariationAttribute: varDict };
        desc = CTFontDescriptorCreateCopyWithAttributes(base, (__bridge CFDictionaryRef)attrs);
        CFRelease(base);
    }
    CTFontRef font = CTFontCreateWithFontDescriptor(desc, size_px, NULL);
    CFRelease(desc);
    return font;
}

static double ct_string_advance(CTFontRef font, const char *utf8) {
    NSString *str = [NSString stringWithUTF8String:utf8];
    NSDictionary *attrs = @{ (__bridge id)kCTFontAttributeName: (__bridge id)font };
    NSAttributedString *astr = [[NSAttributedString alloc] initWithString:str attributes:attrs];
    CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)astr);
    double w = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
    CFRelease(line);
    return w;
}

static int ct_wrapped_lines(CTFontRef font, const char *utf8, double max_w) {
    NSString *str = [NSString stringWithUTF8String:utf8];
    NSDictionary *attrs = @{ (__bridge id)kCTFontAttributeName: (__bridge id)font };
    NSAttributedString *astr = [[NSAttributedString alloc] initWithString:str attributes:attrs];
    CTTypesetterRef ts = CTTypesetterCreateWithAttributedString((__bridge CFAttributedStringRef)astr);
    CFIndex idx = 0, len = (CFIndex)str.length;
    int lines = 0;
    while (idx < len) {
        CFIndex count = CTTypesetterSuggestLineBreak(ts, idx, max_w);
        if (count <= 0) break;
        idx += count;
        lines++;
    }
    CFRelease(ts);
    return lines;
}

static void render_cg_glyph(CTFontRef font, CGGlyph glyph, double scale, double dx,
                            bool subpix_pos, bool subpix_quant, bool smooth,
                            double *out_sum, double *out_xcom, double *out_ce, uint32_t *out_hash) {
    int pw = (int)ceil(40.0 * scale);
    int ph = (int)ceil(32.0 * scale);
    uint8_t *buf = (uint8_t *)calloc((size_t)pw * (size_t)ph, 1);
    CGContextRef ctx = CGBitmapContextCreate(buf, pw, ph, 8, pw, NULL, (CGBitmapInfo)kCGImageAlphaOnly);
    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetShouldAntialias(ctx, true);
    CGContextSetAllowsFontSmoothing(ctx, smooth);
    CGContextSetShouldSmoothFonts(ctx, smooth);
    CGContextSetAllowsFontSubpixelPositioning(ctx, subpix_pos);
    CGContextSetShouldSubpixelPositionFonts(ctx, subpix_pos);
    CGContextSetAllowsFontSubpixelQuantization(ctx, subpix_quant);
    CGContextSetShouldSubpixelQuantizeFonts(ctx, subpix_quant);

    CGContextScaleCTM(ctx, scale, scale);
    CGPoint pt = CGPointMake(10.0 + dx, 8.0);
    CTFontDrawGlyphs(font, &glyph, &pt, 1, ctx);
    CGContextFlush(ctx);

    double s = 0.0, s2 = 0.0, sx = 0.0;
    uint32_t h = 2166136261u;
    for (int y = 0; y < ph; y++) {
        for (int x = 0; x < pw; x++) {
            uint8_t a = buf[y * pw + x];
            h = (h ^ a) * 16777619u;
            if (a) {
                double fa = a / 255.0;
                s += fa;
                s2 += fa * fa;
                sx += (x + 0.5) * fa;
            }
        }
    }
    *out_sum = s;
    *out_xcom = s > 0 ? sx / s : -1.0;
    *out_ce = s > 0 ? s2 / s : 0.0;
    *out_hash = h;

    CGContextRelease(ctx);
    free(buf);
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc < 2) {
            fprintf(stderr, "Usage: %s <font.ttf|otf> [out.csv] [--wght W]\n", argv[0]);
            return 1;
        }
        NSString *fontPath = [NSString stringWithUTF8String:argv[1]];
        const char *outPath = "results_macos_positioning.csv";
        int wght = 0;
        for (int i = 2; i < argc; i++) {
            if (strcmp(argv[i], "--wght") == 0 && i + 1 < argc) {
                wght = atoi(argv[++i]);
            } else if (i == 2) {
                outPath = argv[i];
            }
        }

        NSString *osVer = [[NSProcessInfo processInfo] operatingSystemVersionString];
        NSString *sha = sha256_file(fontPath);
        CFPropertyListRef smoothPref = CFPreferencesCopyValue(
            CFSTR("AppleFontSmoothing"), kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser, kCFPreferencesCurrentHost);
        int smoothLevel = smoothPref ? [(__bridge NSNumber *)smoothPref intValue] : -1;
        if (smoothPref) CFRelease(smoothPref);

        CTFontRef font14 = create_font_from_file(fontPath, 14.0, wght);
        if (!font14) {
            fprintf(stderr, "ERROR: failed to load font %s\n", argv[1]);
            return 1;
        }
        NSString *psName = CFBridgingRelease(CTFontCopyPostScriptName(font14));
        printf("# macOS: %s | Font: %s | SHA-256: %s | AppleFontSmoothing: %d\n",
               osVer.UTF8String, psName.UTF8String, sha.UTF8String, smoothLevel);

        FILE *fp = fopen(outPath, "w");
        fprintf(fp, "# macos=%s;font=%s;sha256=%s;apple_font_smoothing=%d\n",
                osVer.UTF8String, psName.UTF8String, sha.UTF8String, smoothLevel);
        fprintf(fp, "stack,mode,metric_type,logical_px,scale,device_ppem,measured_val,lines,extra\n");

        /* 1. Pairwise kerning advances at 14px */
        for (int i = 0; i < NUM_PAIRS; i++) {
            double w = ct_string_advance(font14, KERN_PAIRS[i]);
            fprintf(fp, "coretext,coretext_default,pair_%s,14.0,1.0000,14.000,%.4f,1,\n",
                    KERN_PAIRS[i], w);
        }

        /* 2. Scaling invariance across 100%..200% */
        const double scales[] = { 1.0, 1.25, 4.0/3.0, 1.5, 1.75, 2.0 };
        for (int si = 0; si < 6; si++) {
            double sc = scales[si];
            CTFontRef fsc = create_font_from_file(fontPath, 14.0 * sc, wght);
            double w_logical = ct_string_advance(fsc, LATIN_PARAGRAPH) / sc;
            int lines = ct_wrapped_lines(fsc, LATIN_PARAGRAPH, 420.0 * sc);
            fprintf(fp, "coretext,coretext_default,paragraph_logical_w,14.0,%.4f,%.3f,%.3f,%d,wrap420\n",
                    sc, 14.0 * sc, w_logical, lines);
            CFRelease(fsc);
        }

        /* 3. CoreGraphics subpixel positioning & quantization bucket probe (16 steps) */
        UniChar ch = 'H';
        CGGlyph gid = 0;
        CTFontGetGlyphsForCharacters(font14, &ch, &gid, 1);

        struct { const char *name; bool pos; bool quant; bool smooth; } modes[] = {
            { "cg_subpix_off_nosmooth",      false, false, false },
            { "cg_subpix_quant_nosmooth",    true,  true,  false },
            { "cg_subpix_noquant_nosmooth",  true,  false, false },
            { "cg_subpix_quant_smooth",      true,  true,  true  },
            { "cg_subpix_noquant_smooth",    true,  false, true  }
        };

        for (int mi = 0; mi < 5; mi++) {
            double x0 = 0.0, max_ce = 0.0, sum_ce2 = 0.0;
            double cmin = 1e9, cmax = -1e9, csum = 0.0;
            uint32_t hashes[16];
            int distinct = 0;
            for (int k = 0; k < 16; k++) {
                double dx = k / 16.0;
                double sum, xcom, ce;
                uint32_t h;
                render_cg_glyph(font14, gid, 1.0, dx, modes[mi].pos, modes[mi].quant, modes[mi].smooth,
                                &sum, &xcom, &ce, &h);
                if (k == 0) x0 = xcom;
                double err = fabs(xcom - (x0 + dx));
                if (err > max_ce) max_ce = err;
                sum_ce2 += err * err;
                if (ce < cmin) cmin = ce;
                if (ce > cmax) cmax = ce;
                csum += ce;
                int seen = 0;
                for (int j = 0; j < distinct; j++) if (hashes[j] == h) seen = 1;
                if (!seen) hashes[distinct++] = h;
            }
            double mean_c = csum / 16.0;
            double swing = mean_c > 0 ? (cmax - cmin) / mean_c * 100.0 : 0.0;
            fprintf(fp, "coregraphics,%s,centroid_phase_err,14.0,1.0000,14.000,%.4f,%d,rms=%.4f;swing_pct=%.2f;distinct_hashes=%d\n",
                    modes[mi].name, max_ce, distinct, sqrt(sum_ce2 / 16.0), swing, distinct);
            printf("CoreGraphics %-28s | max_ce=%.4fpx rms=%.4fpx swing=%5.2f%% distinct_hashes=%d\n",
                   modes[mi].name, max_ce, sqrt(sum_ce2 / 16.0), swing, distinct);
        }

        fclose(fp);
        CFRelease(font14);
    }
    return 0;
}
