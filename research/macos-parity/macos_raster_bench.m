/*
 * macOS CoreText / CoreGraphics Reference Rasterization Harness
 *
 * Compiles on macOS with:
 *   clang -O2 -fobjc-arc macos_raster_bench.m -framework CoreText -framework CoreGraphics -framework Foundation -lm -o macos_raster_bench
 *
 * Uses the exact same metrics as Clearstem's Linux corpus_bench.c:
 *   - Normalized ink density (ink / ppem^2) across 8..32 ppem (avg & per-glyph)
 *   - Exact multi-hole connected-component counter preservation @ 10, 12, 14 ppem
 *   - Fractional subpixel contrast-energy swing E = sum(a^2)/sum(a) across dx=0..0.75px @ 14 ppem
 *   - Tests BOTH CGContextSetShouldSmoothFonts(YES) (CoreText font smoothing / optical dilation)
 *     and CGContextSetShouldSmoothFonts(NO) (pure grayscale CoreGraphics) in sRGB & Linear Gray.
 */
#import <Foundation/Foundation.h>
#import <CoreText/CoreText.h>
#import <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>

typedef struct {
    int width, height;
    uint8_t *alpha; /* grayscale coverage 0..255 (255 = full black ink) */
} GrayBmp;

static GrayBmp render_ct_glyph(CTFontRef font, CGGlyph glyph, double ppem,
                               double dx, BOOL font_smoothing, BOOL linear_space) {
    int pad = (int)ceil(ppem) + 8;
    int W = pad * 2, H = pad * 2;
    uint8_t *buf = calloc((size_t)(W * H), 1);
    /* White background (255), draw black glyph (0), invert to alpha */
    memset(buf, 255, (size_t)(W * H));

    CGColorSpaceRef cs = linear_space
        ? CGColorSpaceCreateWithName(kCGColorSpaceLinearGray)
        : CGColorSpaceCreateWithName(kCGColorSpaceGenericGrayGamma2_2);

    CGContextRef ctx = CGBitmapContextCreate(buf, (size_t)W, (size_t)H, 8, (size_t)W, cs, kCGImageAlphaNone);
    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetShouldAntialias(ctx, true);
    CGContextSetAllowsFontSmoothing(ctx, font_smoothing);
    CGContextSetShouldSmoothFonts(ctx, font_smoothing);
    CGContextSetAllowsFontSubpixelPositioning(ctx, true);
    CGContextSetShouldSubpixelPositionFonts(ctx, true);
    CGContextSetGrayFillColor(ctx, 0.0, 1.0);

    CGPoint pos = CGPointMake(pad / 2.0 + dx, pad / 2.0);
    CTFontDrawGlyphs(font, &glyph, &pos, 1, ctx);

    CGContextRelease(ctx);
    CGColorSpaceRelease(cs);

    for (int i = 0; i < W * H; i++) buf[i] = (uint8_t)(255 - buf[i]);
    GrayBmp out = { W, H, buf };
    return out;
}

static double bmp_ink_and_energy(const GrayBmp *b, double *out_energy) {
    double s = 0.0, s2 = 0.0;
    for (int i = 0; i < b->width * b->height; i++) {
        double a = b->alpha[i] / 255.0;
        s += a;
        s2 += a * a;
    }
    if (out_energy) *out_energy = (s > 1e-6) ? (s2 / s) : 0.0;
    return s;
}

static void count_holes(const GrayBmp *b, int *out_holes, int *out_area) {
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
            if (!vis[idx] && b->alpha[idx] < 128) {
                vis[idx] = 1; qx[tail] = nx; qy[tail] = ny; tail++;
            }
        }
    }

    int holes = 0, area = 0;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int idx = y * w + x;
            if (!vis[idx] && b->alpha[idx] < 128) {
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
                        if (!vis[nidx] && b->alpha[nidx] < 128) {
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

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc < 3) {
            fprintf(stderr, "usage: %s <font.ttf|otf> <out.csv>\n", argv[0]);
            return 1;
        }
        NSString *path = [NSString stringWithUTF8String:argv[1]];
        CFURLRef url = (__bridge CFURLRef)[NSURL fileURLWithPath:path];
        CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL(url);
        if (!descs || CFArrayGetCount(descs) == 0) {
            fprintf(stderr, "Failed to load font descriptor from %s\n", argv[1]);
            return 2;
        }
        CTFontDescriptorRef desc = (CTFontDescriptorRef)CFArrayGetValueAtIndex(descs, 0);
        FILE *out = fopen(argv[2], "w");
        fprintf(out, "mode,ppem,avg10_norm_ink,e_norm_ink,e_holes,subpixel_energy_swing_pct\n");

        const UniChar chars[10] = { 'H','e','a','n','o','g','s','m','R','M' };
        const char *mode_names[3] = { "coretext_smooth_srgb", "coretext_nosmooth_srgb", "coretext_nosmooth_linear" };
        const BOOL smooths[3] = { YES, NO, NO };
        const BOOL linears[3] = { NO, NO, YES };

        for (int m = 0; m < 3; m++) {
            for (int pp = 8; pp <= 32; pp++) {
                CTFontRef font = CTFontCreateWithFontDescriptor(desc, (CGFloat)pp, NULL);
                CGGlyph glyphs[10] = {0};
                CTFontGetGlyphsForCharacters(font, chars, glyphs, 10);
                double inv_area = 1.0 / ((double)pp * (double)pp);
                double sum_ink = 0.0, e_norm = 0.0;
                int e_holes = 0;

                for (int i = 0; i < 10; i++) {
                    GrayBmp b = render_ct_glyph(font, glyphs[i], pp, 0.0, smooths[m], linears[m]);
                    double ink = bmp_ink_and_energy(&b, NULL);
                    sum_ink += ink;
                    if (chars[i] == 'e') {
                        e_norm = ink * inv_area;
                        int area = 0;
                        count_holes(&b, &e_holes, &area);
                    }
                    free(b.alpha);
                }

                double swing = 0.0;
                if (pp == 14) {
                    double sum_sw = 0.0;
                    for (int i = 0; i < 10; i++) {
                        double en[4];
                        for (int s = 0; s < 4; s++) {
                            GrayBmp b = render_ct_glyph(font, glyphs[i], 14.0, s * 0.25, smooths[m], linears[m]);
                            bmp_ink_and_energy(&b, &en[s]);
                            free(b.alpha);
                        }
                        double mn = en[0], mx = en[0];
                        for (int s = 1; s < 4; s++) { if (en[s] < mn) mn = en[s]; if (en[s] > mx) mx = en[s]; }
                        if (mx > 1e-6) sum_sw += (mx - mn) / mx * 100.0;
                    }
                    swing = sum_sw / 10.0;
                }

                fprintf(out, "%s,%d,%.6f,%.6f,%d,%.3f\n",
                        mode_names[m], pp, (sum_ink / 10.0) * inv_area, e_norm, e_holes, swing);
                CFRelease(font);
            }
        }
        fclose(out);
        CFRelease(descs);
        printf("Wrote macOS CoreText reference CSV to %s\n", argv[2]);
    }
    return 0;
}
