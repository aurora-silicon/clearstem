# macOS CoreText / CoreGraphics Reference Harness

Run this harness on macOS with identical font binaries (verified via SHA-256 against [`../font-corpus/results/manifest.tsv`](../font-corpus/results/manifest.tsv)) to compare CoreText/CoreGraphics directly against Linux FreeType, Skrifa/Fontations, and Clearstem.

## Methodological Parity with `research/font-corpus/`

- **Exact piecewise sRGB (`kCGColorSpaceSRGB`) and linear sRGB (`kCGColorSpaceLinearSRGB`)** — replaces `GenericGrayGamma2_2`.
- **Geometric coverage vs. compositing gamma separation:** Renders into a pure `kCGImageAlphaOnly` mask (`colorSpace = NULL`) alongside sRGB and linear-sRGB RGBA surfaces so geometric dilation is measured independently of gamma compositing.
- **Multi-polarity & color coverage:** Tests Black-on-White (`#000` on `#FFF`), White-on-Black (`#FFF` on `#000`), and `#007AFF` blue on White.
- **Explicit font-smoothing verification:** Computes `smooth_vs_nosmooth` pixel diffs at `14 ppem` to verify whether `CGContextSetShouldSmoothFonts(YES)` actually modifies pixels on the host macOS version.
- **CoreText multilingual shaping (`CTLine`/`CTRun`):** Supports all 13 scripts (`latin`, `cyrillic`, `greek`, `arabic`, `hebrew`, `devanagari`, `bengali`, `gujarati`, `tamil`, `thai`, `armenian`, `georgian`, `cjk`), TTC collection `--index`, and variable-font `--wght` coordinates.

## Build & Run on macOS

```bash
cd research/macos-parity
clang -O2 -fobjc-arc macos_raster_bench.m \
  -framework CoreText -framework CoreGraphics -framework Foundation \
  -lm -o macos_raster_bench

./macos_raster_bench /path/to/IBMPlexSans-Regular-1.3.6.ttf ibm_plex_macos.csv --script latin
./macos_raster_bench /path/to/InterVariable.ttf inter_w400_macos.csv --wght 400 --script latin
./macos_raster_bench /path/to/NotoSansArabic-Regular.ttf arabic_macos.csv --script arabic
./macos_raster_bench /path/to/NotoSansCJK-Regular.ttc cjk_jp_macos.csv --index 0 --script cjk
```
