# Experimental adaptive smoothing on Linux

The `macos` preset uses **foreground-dependent outline expansion with a small-contour guard**. It is opt-in. Existing presets retain their previous curves. Use `clearstem preset macos [strength]` with a multiplier from 0 to 2, default 1. Zero leaves the outline alone. Use `clearstem preset coretext` to return to the desktop default. Start a fresh application process with the updated environment after changing settings.

## What the preset fits

[PR #10’s macOS 15.8.3 data](https://github.com/aurora-silicon/clearstem/tree/665d9617a8fe39a45bb3f88b6c6b6891e17d3aa9/research/macos-parity/results/ci_macos15) measure changes in effective rasterized widths in headless bitmap contexts. These measurements leave Apple's internal implementation and physical display appearance undetermined. We reused the CSVs and measurement definitions without rerunning macOS CI.

For each axis, let `p` be the physical pixels per em at rasterization, including the transform and any supersampling. Let `b = round(4 × Y)` for unassociated sRGB foreground converted to linear Rec. 709 luminance. Before counter protection, the target total expansion is

```
strength × min(0.603, p × (0.01176 + 0.02084 × b / 4)) px
```

At 24.5 ppem, black targets 0.28812 px and white targets 0.603 px. The intermediate slopes and five buckets are engineering choices. Blue #007AFF selects bucket 1. The model never reads destination pixels. The paired reference backgrounds alone cannot identify independent background dependence on macOS.

* FreeType uses fractional size scales and the lengths of the transform columns. It applies the cap in raster space, converts back once, rounds each edge to 26.6 and centers the expanded outline. FT metrics use its control box before the usual transform. Advances stay unchanged. Coarse transforms still magnify rounding error.
* `FT_Clearstem_Load_Glyph` takes a per-load bucket. Values above 4 bypass the experiment for design metrics. Ordinary loads use bucket 0. Legacy TrueType, CFF, auto-hinter darkening and the global coverage adjustment are suppressed in this mode. The target path is scalable grayscale outlines. Monochrome loads, color faces, bitmap strikes, unscaled loads and explicit face opt-outs are excluded. Auto-hinted loads skip the outer stage. The known pixel-family list and PR #10 fixtures cannot identify every pixel font.
* Cairo's FT image compositor keys solid OVER masks by foreground and subpixel phase. The optional FreeType symbol permits an unpatched library to load. GTK4 carries the bucket in atlas flags and conveys it to Cairo with an opaque gray on a cleared tile. The shader reads alpha without a second correction. Bounds reserve an extra device pixel around the ink. Gradients and unsupported operators use the base curve. Install all three series for full routing.
* Rust callers can read `Smoothing::strength_from_env()` once, pass physical size, foreground and explicit `preserve` to `EmboldenPen::finish_macos`, and use the resulting bounds for raster storage. Cache by bucket and strength in addition to the normal font, instance, size, transform and phase. Preserve layout advances. `Mode::Macos` leaves coverage alone. The new enum variant requires an extra arm for exhaustive matches.

## Same-font comparison

![Inter Regular on both backgrounds at 14 and 24 physical ppem](results/inter.png)

These are Linux masks at matched sizes, enlarged by nearest neighbor. The reference provides measurements and charts without corresponding raw glyph images, so direct macOS image subtraction is unavailable. The legacy column isolates the prior outline curve without its coverage LUT.

[Errors](results/errors.csv) are mean absolute errors in **change** from unsmoothed width, in pixels. Each cell gives vertical stem width / horizontal bar thickness. Six SHA-256 matched Latin font files contribute 620 black rows from `dilation_sweep.csv` and 75 each for blue and white from `context_comparison.csv`. Rows match by font, weight and ppem. Use one preference level (0) because PR #10 found duplicates across levels. This evaluates fit on the reference data.

| Model | Black on white | Blue on white | White on black |
|---|---|---|---|
| Legacy outline | .2214 / .2120 | .2020 / .2074 | .3263 / .3412 |
| Coverage only | .0373 / .0442 | .0394 / .0476 | .0653 / .0768 |
| Shared outline + coverage | .0088 / .0129 | .0134 / .0187 | .0363 / .0420 |
| Isotropic geometry | .0088 / .0121 | .0124 / .0275 | .0173 / .0531 |
| **Guarded geometry** | **.0088 / .0129** | **.0124 / .0193** | **.0173 / .0391** |

The hybrid uses the guarded black outline once. Only the remaining nominal width `d` changes alpha via `min(1, a + 3 d a (1 − a))`. This estimates two edges with uniformly distributed phases. Coverage-only uses the full target for `d`. Neither can expand a fully opaque edge into an adjacent empty pixel. Guarded geometry wins most clearly on white verticals. The hybrid slightly improves blue horizontals.

For glyphs with multiple contours the guard scales both axes by the smallest positive contour box span divided by 2.5 px, capped at 1 or 0.5 for eight or more contours. This proxy can also attenuate accents. On black text, guarded geometry lost **4 of 3,969** thresholded holes versus 7 for pure geometry and 28 for legacy. Loss sums positive per-glyph decreases in connected hole count at 128 coverage. At weights ≥700, using the actual weight in the old curve reduced losses from 29 to 24 versus assuming 400, but increased vertical error from .217 to .253 px. Guarded geometry lost 4 of 1,242 at .0094 px. This supports protecting small contours without a blanket heavy-weight taper. Dense scripts and additional pixel families need separate validation.

## ARM64 measurements

MacBook Neo, Fedora 45 Aurora, KDE Wayland, 175% scaling. Timing varies with load and power state.

* [Cairo](results/bench.csv) draws 94 distinct Inter glyphs at 24.5 px, then warms up for 100 runs and times 2,000 redraws. Medians of nine fresh processes. First-pass time includes cache fills and any sharing between colors. Live heap is the change in glibc `mallinfo2().uordblks`, excluding GPU memory. With one shade, experimental vs coretext took 13.59 vs 16.74 µs per first request, .296 vs .290 µs warm and 440 vs 442 KiB. Five shades cost 11.88 vs 4.57 µs per first request, .296 vs .286 µs warm and 1,142 vs 657 KiB. The same test changes backgrounds, opacity and draw order independently, checking recovered coverage to within 3/255 and repeat draws exactly.
* [A8 mask microbenchmark](results/masks.csv) isolates fill and read costs over ten runs. With five shades the hybrid stores 94 masks (20,072 bytes) vs 470 (104,905 bytes). Fill time falls from 1.399 to .262 µs/request. Warm reads take .062 vs .064 µs. This checksum loop omits composition. Hybrid remains a research prototype for memory-constrained renderers.
* [Display test](results/frames.csv) uses six visible windows on the built-in eDP-1 IPS panel, alternating text each frame. GSK Vulkan reported 16.672 ms mean presentation intervals in both light and dark for coretext and macos, with zero intervals above 25 ms across 77 presentations per condition. This short vsync-limited test measures compositor pacing. It cannot quantify spare GPU time, subjective quality or panel optics.

## Renderer boundaries

![Qt raster samples at 175 percent](results/qt.png)

* [Qt 6.12.1 QPainter](results/qt.csv) used the same 10 pt size at 96 DPI. Inter Regular advances stayed at 283.7031. Coretext gave 2,607 ink equivalents vs 4,496 with the old accidental Black weight. Coverage-only matched stock (2,163). The experiment produced 2,489 for both polarities. Qt received base geometry without the Cairo foreground path. A size trace also showed 13 ppem with a 1.75× transform. Results do not generalize to all Qt Quick paths.
* [The pinned Skia audit](../fontations/pipeline-architecture.md) identifies a Fontations/Skrifa path with its own mask gamma. Our real Skrifa test exercises the Rust pen. A browser using that path would have to adopt the pen or equivalent, supply its foreground, update strike keys and reconcile mask gamma. This branch does not patch Skia, Chromium or Qt.

## Firefox and WebRender

**Correction to the original result.** The [headless screenshot](results/firefox.csv) gave identical stock and coretext pixels. That result does not describe a displayed tab. We ran the installed Firefox 162.0.2 Wayland client in a private Sway compositor with a virtual output, fresh profiles, 14 CSS px Inter and a requested 1.75 scale. The [compositor captures](results/firefox-window.csv) show the installed FreeType darkening reaching page text. Each number sums normalized ink over the same line. Compare within this table only.

| Installed browser, system FreeType path | Dark on light | Light on dark |
|---|---:|---:|
| Stock | 4265 | 4265 |
| Coretext | 4504 | 4504 |
| Firefox preblend only | 3825 | 4854 |
| Coretext + Firefox preblend | 4072 | 5107 |
| Experimental FreeType, unmodified Firefox | 4868 | 4868 |

The displayed page trace included ordinary loads (`0x20a`) at 24.7031 ppem alongside `FT_LOAD_COLOR` requests (`0x10020a`). The latter are excluded from legacy TrueType darkening. The earlier screenshot only showed the color-flagged path for this text. Firefox can take different paths for page display, snapshots, canvas and browser chrome. No conclusion about every page or GPU follows from this sample.

[Firefox's Linux font backend](https://github.com/mozilla-firefox/firefox/blob/FIREFOX_162_0_2_RELEASE/gfx/2d/ScaledFontFontconfig.cpp#L464-L467) passes its own preblend settings to WebRender. With [default Linux preferences](https://github.com/mozilla-firefox/firefox/blob/FIREFOX_162_0_2_RELEASE/modules/libpref/init/StaticPrefList.yaml#L8125-L8146), [WebRender](https://github.com/mozilla-firefox/firefox/blob/FIREFOX_162_0_2_RELEASE/gfx/wr/wr_glyph_rasterizer/src/platform/unix/font.rs#L816-L842) replaces foreground color in the cache key with white, allowing a mask to be shared. The ordinary FreeType call conveys no foreground. For the coretext preblend trial we set `gfx.font_rendering.freetype.gamma=180` and `gfx.font_rendering.freetype.enhanced_contrast=25` in a temporary profile. Those settings give Firefox its own 1.8/0.25 coverage adjustment. They cannot implement a ppem-dependent geometry curve. Avoid stacking them on adaptive outlines.

The [optional WebRender patch](../../patches/firefox/0001-clearstem-webrender.patch) targets the Firefox 162.0.2 release source. Apply with `patch -p1` from the browser source root for Linux builds using system FreeType. It is outside the desktop installer. Coretext uses the existing preblend stage with 180/25 when no preblend is configured. Adaptive rendering canonicalizes only the glyph-cache copy of the color to five gray representatives, passes the bucket to FreeType and bypasses preblend. The draw color stays intact. Missing FreeType extension support falls back to Firefox's native path.

[Component results](results/webrender.csv) use the release's actual `wr_glyph_rasterizer` crate built separately on ARM64. At 24.5 ppem the Inter H alpha sums were 28,876 / 30,399 / 32,729 for black / blue / white with the adaptive patch. Advance stayed at 18.203125 px. Enabling 180/25 in addition gave identical adaptive results. The three curves converged at 64 ppem. Full Firefox integration, including a browser rebuild, remains unverified. The component test and the installed-browser window test cover different layers.

## Reproduce

Use matching Linux development headers, Meson, Ninja, C/C++, pkg-config, HarfBuzz, Rust/Cargo, Python 3 with Pillow, GTK4 build dependencies including Vulkan, Qt6 and Firefox. Tests need a graphical session with GL and Vulkan. Use a new output directory and upstream release archives named `freetype-2.15.0.tar.xz`, `cairo-1.18.6.tar.xz` and `gtk-4.24.2.tar.xz`. The local build needs no installation.

Use the [pinned font download steps](https://github.com/aurora-silicon/clearstem/blob/665d9617a8fe39a45bb3f88b6c6b6891e17d3aa9/.github/workflows/macos-characterization.yml#L69-L121) for InterVariable, IBM Plex Sans variable, Noto Sans Regular and Bold, Noto Serif Regular, JetBrains Mono Nerd Font Regular and Source Serif 4 Regular. Keep those filenames. The comparison rejects mismatched hashes. Qt and GTK probes also require installed Inter, Noto Sans and GeistMono Nerd Font.

```bash
# From the repository root, in a disposable shell
export REF="$PWD/../clearstem-pr10" FONTS=/path/to/fonts
git fetch origin research/macos-ci-validation
git worktree add --detach "$REF" 665d9617a8fe39a45bb3f88b6c6b6891e17d3aa9
export TARBALLS=/path/to/archives OUT="$PWD/../clearstem-local"
cd research/adaptive
bash build.sh
export LD_LIBRARY_PATH="$OUT/lib"
bash check.sh
bash compare.sh
bash bench.sh
bash qt.sh
# BASE_LIBS points at the previous Clearstem libraries for stock/coretext
export BASE_LIBS=/path/to/previous/lib
bash firefox.sh
# Installed browser as a Wayland client, requires sway and grim
bash firefox-window.sh
# Copies four crates into a temporary workspace and applies the patch there
FIREFOX_SRC=/path/to/unmodified/firefox-162.0.2 bash webrender.sh
# Shows six short-lived light/dark windows on the active Wayland display
bash frames.sh
```

For optional size tracing run `python3 trace-size.py "$OUT/freetype-2.15.0"` on a disposable build, rebuild with `ninja -C "$OUT/freetype2-build"` and set `CS_SIZE=1` on a synthetic probe. Keep instrumentation out of timing runs. The trace reports family, scales, transform diagonal, bucket, auto-hint state and load flags.
