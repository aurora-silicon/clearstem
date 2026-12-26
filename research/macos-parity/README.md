# macOS CoreText / CoreGraphics Reference Harness

Run this harness on macOS with identical font binaries (matched via SHA-256 against [`../font-corpus/results/manifest.tsv`](../font-corpus/results/manifest.tsv)) to produce directly comparable normalized ink density (`ink / ppem²`), multi-hole counter counts, and fractional-positioning contrast-energy swing (`dx = 0.00..0.75 px` @ `14 ppem`).

## Build & Run on macOS

```bash
cd research/macos-parity
clang -O2 -fobjc-arc macos_raster_bench.m \
  -framework CoreText -framework CoreGraphics -framework Foundation -lm \
  -o macos_raster_bench

./macos_raster_bench /path/to/IBMPlexSans-Regular-1.3.6.ttf ibm_plex_macos.csv
./macos_raster_bench /path/to/InterVariable.ttf inter_macos.csv
```

Outputs three reference rows per `ppem` (`8–32`):
- `coretext_smooth_srgb`: `CGContextSetShouldSmoothFonts(YES)` in `GenericGrayGamma2_2` (macOS optical font smoothing)
- `coretext_nosmooth_srgb`: `CGContextSetShouldSmoothFonts(NO)` in `GenericGrayGamma2_2`
- `coretext_nosmooth_linear`: `CGContextSetShouldSmoothFonts(NO)` in `LinearGray`
