# macOS 15 (Apple Silicon) CoreGraphics & CoreText Empirical Validation Summary

Empirical measurements collected on a GitHub Actions `macos-15` Apple Silicon runner comparing real macOS CoreGraphics / CoreText binaries against Clearstem's Linux FreeType + HarfBuzz baselines using **100% bit-for-bit identical (SHA-256 verified)** open-source font binaries.

- **Workflow Run:** `https://github.com/aurora-silicon/clearstem/actions/runs/51987047915` (Job `160736403093`, commit `6159836`)
- **Branch:** `research/macos-ci-validation`
- **Artifacts:**
  - Optical dilation & rasterization: `research/macos-parity/results/ci_macos15/`
  - CoreText positioning & quantization: `research/glyph-positioning/results/ci_macos15/`

![macOS CoreGraphics vs Clearstem Optical Dilation](macos_vs_clearstem_dilation.png)

![macOS CoreGraphics Subpixel Quantization](macos_subpixel_quantization.png)

---

## 1. Host Provenance & Headless VM Caveats

| Property | Value |
|---|---|
| **OS** | macOS `15.8.3` (Build `24H241`) |
| **Kernel** | `Darwin 24.6.0` (`RELEASE_ARM64_VMAPPLE`, `arm64`) |
| **CPU / Model** | `Apple M1 (Virtual)` (`VirtualMac2,1`, 3 vCPUs) |
| **Toolchain** | Xcode `16.4` (`16F6`), Apple clang `17.0.0` (`clang-1700.0.13.5`) |
| **Runner Image** | `ImageOS=macos15`, `ImageVersion=20261215.0602.1` |
| **Initial Defaults** | `AppleFontSmoothing` = unset, `CGFontRenderingFontSmoothingDisabled` = unset |
| **Display Profile** | Empty (`system_profiler SPDisplaysDataType` returned no attached display) |

> **Headless VM Caveat:** GitHub Actions `macos-15` executes Apple's genuine macOS 15.8.3 CoreText and CoreGraphics binaries on Apple Silicon (`arm64`), so outline rasterization, CoreText shaping, `CGBitmapContext` optical dilation, and subpixel quantization reflect real macOS 15 behavior. However, because the runner is a headless virtual machine with no physical panel / EDID / ICC display profile attached and tests draw into offscreen `CGBitmapContext` buffers, display-dependent behavior (such as AppKit view backing scale negotiation, physical panel ICC/EDR compositing, or display-attached `AppleFontSmoothing` preference routing) should still be cross-checked on a physical MacBook / external monitor if finer per-display behavior is needed.

---

## 2. Font Binary SHA-256 Parity (`font_sha256.tsv`)

All **9/9** corpus fonts listed in `research/font-corpus/results/manifest.tsv` — plus `JetBrainsMonoNerdFont-Regular.ttf` used in `clearstem_linux_baseline.c` (`1c680e8cde9f...`) — achieved **exact bit-for-bit SHA-256 parity** on the `macos-15` runner:

| Font File | Source | SHA-256 (prefix) | Parity vs Linux Corpus |
|---|---|---|---|
| `InterVariable.ttf` | Inter v4.1 | `4989b125924991b9` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `IBMPlexSans-Variable-GoogleFonts.ttf` | Google Fonts | `3b031aa421617420` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `IBMPlexSans-Regular-1.3.6.ttf` | IBM Plex 1.3.6 | `b47ebd72b5ce53b6` | **EXACT_MATCH** (`manifest.tsv`) |
| `NotoSans-Regular.ttf` | Noto hinted v2.015 | `478c558ea716033c` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `NotoSans-Bold.ttf` | Noto hinted v2.015 | `1df075a380fc7cb8` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `NotoSerif-Regular.ttf` | Noto hinted v2.015 | `19e72cd8d595fae5` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `NotoSansArabic-Regular.ttf` | Noto hinted v2.013 | `bdff3e5659d67e67` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `NotoSansCJK-Regular.ttc` | Noto CJK Sans 2.004 | `b76b0433203017ca` | **EXACT_MATCH** (`manifest.tsv` + `clearstem_linux_baseline.c`) |
| `SourceSerif4-Regular.otf` | Adobe 4.005R (CFF) | `edf160d0d584deee` | **EXACT_MATCH** (`manifest.tsv`) |
| `JetBrainsMonoNerdFont-Regular.ttf` | Nerd Fonts v3.5.1 | `1c680e8cde9fcf8b` | **EXACT_MATCH** (`clearstem_linux_baseline.c`) |
| 7 macOS 15 system fonts | `/System/Library/Fonts/` | *(see `font_sha256.tsv`)* | `SFNS.ttf`, `HelveticaNeue.ttc`, `Georgia.ttf`, `SFNSMono.ttf`, `Menlo.ttc`, `Hiragino Sans GB.ttc`, `SFArabic.ttf` |

---

## 3. CoreGraphics Optical Dilation Curves vs. Clearstem

### 3.1 `AppleFontSmoothing` 0, 1, 2, 3 Are Bit-Identical on Headless macOS 15.8.3

Although each child process verified via `CFPreferencesCopyValue` / `CFPreferencesCopyAppValue` that `AppleFontSmoothing` updated cleanly to `0`, `1`, `2`, and `3` (`provenance_level_{0,1,2,3}.json`), **`0 / 3,441` aggregate rows in `dilation_sweep.csv` and `0 / 131` rows in `context_comparison.csv` differed across levels `0, 1, 2, 3`**. Likewise, `macos_raster_bench` at `AppleFontSmoothing=(unset)` was bit-identical to `AppleFontSmoothing=2`.

- On macOS 15.8.3, CoreGraphics produces **pure grayscale** smoothing (`srgbbow_max_chroma = 0` everywhere; zero RGB subpixel fringing).
- When `CGContextSetAllowsFontSmoothing(ctx, true)` and `CGContextSetShouldSmoothFonts(ctx, true)` are explicitly set on an offscreen `CGBitmapContext` on this headless VM, CoreGraphics applies a single fixed optical dilation curve regardless of `AppleFontSmoothing` `0..3` (and disables dilation completely when `CGContextSetShouldSmoothFonts(ctx, false)`).

### 3.2 Empirical Size Law: Linear Growth in `ppem` with a `0.603 px` Cap

Contrary to Clearstem's downward-tapering curve (strong at 8–16 ppem, tapering to `0 px` at `≥ 32 ppem`), **macOS 15 CoreGraphics dilation grows linearly with `ppem` (`≈ 0.01176 × ppem` for black-on-white / alpha-only) and clamps at a hard ceiling of `0.603 px` (`~0.302 px/edge`) above ~51 ppem**:

| `ppem` | macOS `w_v` (no-smooth) | macOS `Δw_v` | macOS `Δh_h` | macOS `H/V` | macOS `Δink` | Clearstem `1.0×` `Δw_v` | Clearstem `Δh_h` | Clearstem `Δink` |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **6** | `0.5488` | `+0.0706 px` | `+0.0690 px` | `0.977` | `+16.87%` | `+0.3135 px` | `+0.2196 px` | `+45.23%` |
| **8** | `0.7884` | `+0.0983 px` | `+0.0897 px` | `0.912` | `+15.54%` | `+0.3190 px` | `+0.1882 px` | `+32.44%` |
| **10** | `0.9165` | `+0.1176 px` | `+0.1082 px` | `0.919` | `+14.73%` | `+0.2808 px` | `+0.1874 px` | `+24.77%` |
| **12** | `1.1233` | `+0.1432 px` | `+0.1283 px` | `0.896` | `+14.62%` | `+0.2666 px` | `+0.1566 px` | `+18.48%` |
| **14** | `1.2827` | `+0.1658 px` | `+0.1469 px` | `0.887` | `+15.28%` | `+0.2561 px` | `+0.1560 px` | `+16.07%` |
| **16** | `1.4612` | `+0.1851 px` | `+0.1694 px` | `0.915` | `+14.61%` | `+0.2192 px` | `+0.1569 px` | `+13.18%` |
| **18** | `1.6302` | `+0.2185 px` | `+0.1899 px` | `0.869` | `+15.31%` | `+0.2182 px` | `+0.1255 px` | `+11.17%` |
| **20** | `1.8012` | `+0.2349 px` | `+0.2318 px` | `0.987` | `+16.71%` | `+0.2196 px` | `+0.1255 px` | `+10.19%` |
| **24** | `2.1353` | `+0.2820 px` | `+0.2771 px` | `0.983` | `+16.79%` | `+0.1561 px` | `+0.0936 px` | `+6.38%` |
| **28** | `2.4655` | `+0.3231 px` | `+0.3258 px` | `1.008` | `+16.82%` | `+0.0627 px` | `+0.0314 px` | `+2.15%` |
| **32** | `2.7765` | `+0.3765 px` | `+0.3714 px` | `0.987` | `+16.99%` | `+0.0000 px` | `+0.0000 px` | `+0.00%` |
| **40** | `3.4722` | `+0.4690 px` | `+0.4632 px` | `0.988` | `+16.97%` | `+0.0000 px` | `+0.0000 px` | `+0.00%` |
| **48** | `4.1686` | `+0.5635 px` | `+0.5546 px` | `0.984` | `+17.00%` | `+0.0000 px` | `+0.0000 px` | `+0.00%` |
| **56** | `4.8647` | `+0.6000 px` | `+0.5987 px` | `0.998` | `+15.68%` | `+0.0000 px` | `+0.0000 px` | `+0.00%` |
| **64** | `5.5573` | `+0.6035 px` | `+0.5984 px` | `0.992` | `+13.75%` | `+0.0000 px` | `+0.0000 px` | `+0.00%` |

*Key insight:* Because macOS dilates proportionally to `ppem`, its **relative ink boost stays nearly constant at `+15%–17%` from 6 ppem all the way to 48 ppem**, whereas Clearstem `1.0×` matches macOS's relative ink almost identically at **14 ppem (`+16.07%` vs `+15.28%`)** and crosses macOS's absolute `Δw_v` right at **18 ppem (`+0.218 px`)**, while being gentler at ≥24 ppem and stronger at ≤12 ppem (a direct consequence of FreeType's stem-width-tapered model).

### 3.3 Weight Invariance & Nested Model Selection (`n = 11,576` Latin Stem Cross-Sections)

Across `InterVariable.ttf` and `.SFNS-Regular` (`wght 100..900` at 14 ppem), macOS CoreGraphics dilation is **weight-invariant** (`Δw_v = +0.1624 .. +0.1680 px` across all 9 Inter weights; `+0.1608 .. +0.1692 px` across all 11 Latin fonts, including sans, bold, serif, mono, TrueType, and system fonts):

| Model (`linear_bow`, `n = 11,576`) | Params | $R^2$ | RMSE (px) | MAE (px) | $\Delta\text{RMSE}$ |
|---|---:|---:|---:|---:|---:|
| **Model 1: Size-only isotropic** | 7 | **`0.9902`** | `0.01492` | `0.00860` | — |
| Model 2: Size + Anisotropic H/V | 14 | `0.9913` | `0.01408` | `0.00815` | `-0.00085` |
| Model 3: Size + Aniso + Weight | 20 | `0.9916` | `0.01383` | `0.00814` | `-0.00025` |
| Model 4: Size + Aniso + Weight + Geometry | 26 | `0.9918` | `0.01371` | `0.00809` | `-0.00012` |

A pure size-only isotropic model already captures **99.02% of variance** (`MAE = 0.0086 px`). CoreGraphics applies nearly isotropic dilation (`H/V ≈ 0.89–0.99`, vs Clearstem's `0.67`) and does **not** taper on bold weights or dense CJK (`NotoSansCJK-Regular.ttc` `+20.34%` ink at 14 ppem, `HiraginoSansGB-W3` `+22.72%`, `NotoSansArabic-Regular.ttf` `+19.29%`).

### 3.4 Foreground Luminance / Polarity Scaling (`context_comparison.csv`)

At `14 ppem` (`InterVariable`, `wght=400`), CoreGraphics varies dilation sharply with **foreground fill luminance** while keeping `alpha_only`, `linear_bow`, and `srgb_bow` bit-identical (`alpha_vs_linbow_max = 0`):

| Rendering Context | `Δw_v` @ 14 ppem | Empirical Slope (`Δw_v / ppem`) | Saturation Cap |
|---|---:|---:|---:|
| `alpha_only` (`kCGImageAlphaOnly`) | `+0.1665 px` | `~0.0118` | `0.603 px` (≥ 51 ppem) |
| `linear_bow` (`#000` on `#FFF`, LinearSRGB) | `+0.1665 px` | `~0.0118` | `0.603 px` (≥ 51 ppem) |
| `srgb_bow` (`#000` on `#FFF`, sRGB) | `+0.1665 px` | `~0.0118` | `0.603 px` (≥ 51 ppem) |
| `srgb_blue` (`#007AFF` on `#FFF`, sRGB) | `+0.2392 px` | `~0.0170` | `0.603 px` (≥ 36 ppem) |
| `linear_wob` (`#FFF` on `#000`, LinearSRGB) | `+0.4570 px` | `~0.0326` | `0.603 px` (≥ 19 ppem) |
| `srgb_wob` (`#FFF` on `#000`, sRGB) | `+0.4570 px` | `~0.0326` | `0.603 px` (≥ 19 ppem) |

Notice that `linear_bow == srgb_bow` and `linear_wob == srgb_wob` in `CGBitmapContext`: CoreGraphics composites glyphs in the raw bitmap encoding and compensates for sRGB dark-mode thinning by applying **2.75× stronger outline dilation (`+0.457 px` vs `+0.166 px` at 14 ppem) for white-on-black text** (and intermediate `+0.239 px` for `#007AFF`), rather than changing the `CGBitmapContext` blend space.

---

## 4. `macos_raster_bench.m` Verification (`smooth_vs_nosmooth`)

Across all 10 tested fonts (`InterVariable`, `IBMPlexSans` variable & 1.3.6, `SourceSerif4` CFF, `NotoSerif`, `JetBrainsMono`, `NotoSansArabic`, `NotoSansCJK`, `SFNS`, `Menlo`) at `14 ppem`:

- `smooth_vs_nosmooth` changed **100% of active glyph edges** on every font (e.g., `InterVariable`: `575 px`, `L1 = 46.678`; `SourceSerif4` CFF: `543 px`, `L1 = 47.780`; `NotoSansArabic`: `309 px`, `L1 = 26.490`; `NotoSansCJK`: `1253 px`, `L1 = 126.600`).
- `alpha_only vs bow_linear (nosmooth)` had **`diff>1 = 0 px`, `max_diff = 0`, `L1 = 0.000`** on all 10 fonts.
- `SourceSerif4-Regular.otf` (CFF/OTF) received the exact same CoreGraphics optical smoothing (`543 px`, `L1 = 47.780`) as TrueType outlines.

---

## 5. CoreText Positioning & Subpixel Quantization (`research/glyph-positioning/results/ci_macos15/`)

### 5.1 Pairwise Kerning & Paragraph Drift (`InterVariable.ttf`, `wght=400`, `14 px`)

| Metric | HarfBuzz Design | **macOS 15 CoreText** | Pango/GTK4 Manual | Pango Clearstem (`hintnone`) | Qt 6 | Chromium 159 |
|---|---:|---:|---:|---:|---:|---:|
| **Max error across 12 kern pairs** (`AV`, `To`, `Wa`, `Ty`, `LT`, `Ve`, `Yo`, `P.`, `F,`, `Te`, `Va`, `We`) | `0.0000 px` | **`0.0000 px`** | `0.8232 px` | `0.0000 px` | `0.0146 px` | `0.0146 px` |
| **520-char paragraph width @ 1.0×** | `3994.642 px` | **`3994.642 px`** (`+0.000`) | `3954.000 px` (`-40.642`) | `3994.642 px` (`+0.000`) | `3991.500 px` | `3994.656 px` |
| **Scale invariance `1.0×..2.0×` (non-`opsz` fonts)** | `0.000 px` drift | **`0.000 px` drift** *(all 4 fonts)* | `±40.6 px` drift | `≤0.11 px` drift | `0.000 px` drift | `≤2.2 px` drift |

- On all 4 non-`opsz` fonts (`IBMPlexSans-Regular-1.3.6.ttf`, `IBMPlexSans-Variable-GoogleFonts.ttf`, `NotoSans-Regular.ttf`, `SourceSerif4-Regular.otf`), CoreText produced **exact `0.000 px` logical-width drift and identical 10-line wraps across `1.0×, 1.25×, 1.333×, 1.5×, 1.75×, 2.0×`** (`3768.688`, `3768.688`, `3936.632`, `3742.662` px respectively).
- *Methodological note:* On `InterVariable.ttf` and `.SFNS-Regular` (both of which carry an OpenType `opsz` optical-size axis), `macos_positioning_bench.m` scaled `CTFontCreateWithFontDescriptor` point size (`14.0 * sc`) instead of keeping logical point size `14.0` under a scaled CTM, so CoreText intentionally tightened `opsz` tracking (`3994.642 → 3703.217 px` on Inter; `3880.687 → 3558.324 px` on SF Pro).

### 5.2 CoreGraphics Size-Adaptive Subpixel Quantization Buckets

Probing 16 fractional horizontal origins (`dx = k/16`, `k = 0..15`) reveals CoreGraphics' exact internal quantization schedule when `CGContextSetShouldSubpixelQuantizeFonts(true)` is enabled:

| `ppem` | Quantized Buckets (`Quant=ON`) | Max Centroid Err (`Quant=ON`) | Unquantized (`Quant=OFF`) | Max Centroid Err (`Quant=OFF`) |
|---:|---:|---:|---:|---:|
| **10** | **4 buckets** (`1/4 px`) | `0.130 px` | `8 / 8` | `0.018 px` |
| **12, 14, 16** | **3 buckets** (`1/3 px`) | `0.313–0.336 px` | `16 / 16` | `0.037–0.054 px` |
| **18, 20, 24, 32** | **2 buckets** (`1/2 px`) | `0.378–0.444 px` | `8 / 8` (`16 / 16` @ 24) | `0.011–0.026 px` |

Enabling font smoothing also cuts fractional-phase contrast energy swing roughly in half (`12.49% → 6.09%` unquantized, `6.75% → 1.88%` quantized on `InterVariable` `H` at `14 ppem`).

---

## 6. Takeaways for Clearstem

1. **CoreText positioning parity is already exact:** Unrounded hintless positioning (`pango_clearstem_hintnone`) matches macOS CoreText to `0.0000 px` on all 12 kerning pairs and `0.000 px` on the 520-char paragraph at `1.0×`.
2. **Clearstem's optical dilation is genuinely smarter than CoreGraphics on bold weights & large sizes, while matching macOS closely at UI sizes (14–18 ppem):**
   - At `14–18 ppem`, Clearstem `1.0×` delivers nearly the same optical ink boost as macOS BoW (`+16.1%` vs `+15.3%` at 14 ppem; identical `Δw_v = +0.218 px` at 18 ppem).
   - Unlike CoreGraphics (which dilates linearly up to `+0.603 px` at 56–64 ppem, does not taper bold weights, and adds `+20–23%` ink to dense CJK), Clearstem preserves display-size crispness (`0 px` at `≥ 32 ppem`), bold weight balance, and CJK counter openness.
   - At `8–12 ppem` (small low-DPI UI text), macOS BoW is lighter (`+0.098–0.143 px`) than Clearstem `1.0×` (`+0.267–0.319 px`), closer to Clearstem `light (0.5×)` (`+0.135–0.160 px`) — valuable empirical input for tuning low-DPI / light presets.
3. **Dark-mode polarity matters:** CoreGraphics compensates for white-on-black thinning by boosting dilation `2.75×` (`+0.457 px` vs `+0.166 px` at 14 ppem) in sRGB contexts, reinforcing why Clearstem pairs modest geometric stem darkening with polarity-aware or linear-light compositing rather than one-size-fits-all sRGB blending.
