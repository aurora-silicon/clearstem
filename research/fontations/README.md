# Modern Chromium / Electron / Fontations Text Rendering on Linux

An objective, source-grounded investigation of Chromium's Rust **Fontations / Skrifa** text pipeline on Linux, an ABI & security audit of the `fontlab` `LD_PRELOAD` shim, a 69-face multi-engine empirical benchmark (`FreeType 2.15.0` vs. `Skrifa 0.50.0` vs. Clearstem), a four-part scaler/rasterizer/gamma isolation experiment, and a native `no_std` `skrifa` prototype + upstream RFC.

## Contents

- **[`pipeline-architecture.md`](pipeline-architecture.md)** — Phase 2: Exact source-grounded trace across pinned Chromium (`0334f091`), Skia (`21dc7d41`), and Fontations (`47dc906e` / `skrifa 0.50.0`), including `SkMaskGamma` divergence, tricky-font handling, CLI flags, and upstream issue index.
- **[`fontlab-audit.md`](fontlab-audit.md)** — Phase 1: Line-cited audit & sandboxed Chromium 159 / Electron compatibility testing of [`vladgabrielboca/fontlab`](https://github.com/vladgabrielboca/fontlab) (`3f34970`).
- **[`RFC-skrifa-skia-optical-stem-compensation.md`](RFC-skrifa-skia-optical-stem-compensation.md)** — Phase 5: Upstream RFC proposal for optional adaptive optical stem compensation in Skrifa + Skia `SkMaskGamma`.
- **[`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch)** — Phase 4: Minimal, zero-dependency, `#![forbid(unsafe_code)]`, `no_std`-compatible prototype patch against `skrifa 0.50.0` (with optional negative-space counter safeguard).
- **[`run_bench.sh`](run_bench.sh)** & **[`harness/`](harness/)** — Phase 3: Reproducible multi-engine benchmark harness sharing exact HarfBuzz glyph IDs (`results/shaped_glyphs.tsv`) with [`../font-corpus/`](../font-corpus/).
- **Raw Datasets:** [`combined_comparison.csv`](results/combined_comparison.csv), [`skrifa_summary.csv`](results/skrifa_summary.csv), [`skrifa_safeguard_summary.csv`](results/skrifa_safeguard_summary.csv), [`scaler_vs_rasterizer.csv`](results/scaler_vs_rasterizer.csv), [`edge_cases.csv`](results/edge_cases.csv).

---

## Executive Summary of Verified Findings

### 1. Fontations Is Now Unconditional in Linux Chromium (and Has Zero Stem Darkening)
- In Chromium HEAD (`0334f091`, matching locally installed `Chromium 159.0.8154.112`), both Linux system fonts and web fonts unconditionally use Fontations (`SkFontScanner_Make_Fontations()`, `SkTypeface_Make_Fontations()`, and `FC_FONTATIONS=1` set at startup). The historical `FontationsLinuxSystemFonts` / `FontationsFontBackend` flags have been deleted, so `FREETYPE_PROPERTIES` no longer affects Chromium on Linux.
- **`skrifa 0.50.0` has zero active stem darkening:** `skrifa/src/outline/cff/hint.rs` only contains dead `darken_y: Fixed` scaffolding hardcoded to `Fixed::ZERO` (lines 103, 749); `glyf` and `autohint` have none (open upstream issues [`googlefonts/fontations#1407`](https://github.com/googlefonts/fontations/issues/1407), [`#1493`](https://github.com/googlefonts/fontations/issues/1493)).
- **Important `SkMaskGamma` divergence on Linux:** Historical `SkTypeface_FreeType::onFilterRec()` called `rec->ignorePreBlend()` for non-LCD A8 glyphs when `SK_GAMMA_APPLY_TO_A8` was undefined (Linux). Current `SkTypeface_Fontations::onFilterRec()` omits that guard, so Linux A8 direct-mask glyphs receive `SkMaskGamma(1.2, 0.2)` LUTs while GPU SDF A8 text skips them.
- **Tricky fonts (`FT_IS_TRICKY`) are already handled:** `read-fonts` detects hint-reliant faces via `OutlineGlyphCollection::require_interpreter()`, and `SkTypeface_fontations.cpp:331-335` forces `HintingMode::Strong` + non-linear metrics for them.

### 2. Four-Part Isolation: Outlines Match to `0.00000 px`; Differences Come from Hinting & Gamma

Tested across 7 representative fonts at `14 ppem` ([`results/scaler_vs_rasterizer.csv`](results/scaler_vs_rasterizer.csv)):

| Isolation Question | Measured Result (`14 ppem`, 7 fonts across TTF/Var/CFF/Arabic/CJK) |
| :--- | :--- |
| **1. Pre-raster outline diff (`Skrifa` vs. `FreeType` hintless)** | **`0.00000 px`** max CBox & symmetric vertex Hausdorff error across all 7 fonts. |
| **2. Rasterizer diff (`ftgrays` vs. `zeno` on identical outlines)** | **`0.000%–0.026%`** ink delta (`MAD = 0.00–0.09 / 255`); **`0.000%`** scaler delta on `zeno`. |
| **3. Compositing gamma (`SkMaskGamma(1.8, 0.0)` BoW washout)** | **`-23.9%` to `-28.8%`** (mean `-25.8%`) perceived Black-on-White ink loss without darkening. |
| **4. Architecture C (`skrifa_clearstem` + `SkMaskGamma(1.8, 0.25)`)** | Restores Black-on-White optical weight to within **`±1.1%`** across Latin/Serif/Arabic (`-3.8%` on dense CJK by design). |

### 3. 69-Face, 13-Script Multi-Engine Benchmark

Evaluated on the exact same SHA-256-pinned manifest and shared HarfBuzz glyph IDs ([`results/combined_comparison.csv`](results/combined_comparison.csv)):

| Engine & Mode (`n=69`) | Avg `≥10%` Cliffs (`8–32`) | Individual-Glyph `≥10%` Cliffs | Multi-Hole Counters @ `10 / 12 / 14 ppem` | Max Adv. Drift | Exact CBox Clips | Subpixel Contrast Swing (`14 ppem`) | Mean Uncached Speed (`µs/gl`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `ft_native` | `37 / 69` | `876` | `89.0% / 95.4% / 93.2%` | `10.45%` | `0` | `8.50%` | `5.69` |
| `ft_autohint` | `51 / 69` | `853` | `93.4% / 95.3% / 93.0%` | `8.45%` | `0` | `7.94%` | `2.93` |
| `ft_hintless` | `0 / 69` | `0` | `100.0% / 100.0% / 100.0%` | `0.13%` | `0` | `8.01%` | `1.57` |
| `ft_clearstem` | `0 / 69` | `8` | `97.2% / 97.8% / 98.7%` | `0.13%` | `0` | `4.62%` | `2.32` |
| `skrifa_hinted_strong` | `35 / 69` | `1,243` | `89.3% / 94.1% / 93.2%` | `10.77%` | `0` | `9.36%` | `5.77` |
| `skrifa_hinted_smooth` *(Skia def.)* | `35 / 69` | `663` | `88.5% / 94.1% / 92.6%` | `8.45%` | `0` | `7.88%` | `5.71` |
| `skrifa_hintless` | `0 / 69` | `0` | `100.0% / 100.0% / 100.0%` | `0.13%` | `0` | `8.01%` | **`1.22`** |
| **`skrifa_clearstem`** | **`0 / 69`** | **`0`** | **`97.8% / 98.8% / 99.6%`** | **`0.13%`** | **`0`** | **`4.94%`** | **`2.63`** |
| **`skrifa_clearstem_safe`** *(Phase 4)* | **`0 / 69`** | `2` | **`99.9% / 99.8% / 100.0%`** | **`0.13%`** | **`0`** | **`5.09%`** | `2.83` |

![Multi-Engine 69-Face Comparison Chart](results/engine_comparison_chart.png)

![Same-Font 14 ppem Pixel Grid](results/same_font_pixel_grid.png)

### 4. Fontlab (`LD_PRELOAD` Shim) Assessment — Summary
- **What works:** Loads inside Chromium 159's default userns + seccomp-bpf sandbox (`1,238` FT glyphs in renderer, `0` crashes) and achieves `48/48` bit-exact glyphs vs. direct `libfreetype.so.6` under `FREETYPE=1` + `hintnone`.
- **Why it is not a sustainable solution for Clearstem:**
  1. **Bypasses Clearstem in all standard modes:** `chromium_darkening != off` hardcodes `FT_LOAD_TARGET_LIGHT` (forcing FreeType's autofitter and producing `0` diff pixels with Clearstem's `truetype:no-stem-darkening=0`).
  2. **Zero `ARM64` support** (`#if defined(__x86_64__)` stubs out hooking completely).
  3. **Hardware CFI / IBT breakage & ABI fragility:** Overwrites `endbr64` with `ff 25 00 00 00 00` (faults under hardware Intel CET/IBT), fails static 3-hop ELF discovery (`-4`) on locally installed **VS Code 1.151.1** (`/usr/share/code/code`), breaks under SUID `chrome-sandbox` / Flatpak / Snap (`AT_SECURE=1`), and runs `mprotect(RW)` on active `.text` in its lazy fallback.
  4. **Double-gamma hazard:** Applies Skia's `fPreBlend.fG` on top of FreeType output (`+12%–29%` ink inflation if `CLEARSTEM_FT_GAMMA` is set).

### 5. Scope & Methodological Caveats
- All empirical corpus results are scoped to the 69 tested faces on Linux `x86_64` (`FreeType 2.15.0`, `HarfBuzz 15.2.0`, `skrifa 0.50.0`, `zeno 0.2.11`).
- Before further tuning any darkening parameters or safeguard thresholds, a **strictly held-out validation corpus** (distinct families/foundries not present in the 69-face manifest) and independent macOS CoreText measurements (`../macos-parity/`) should be collected.
- Subpixel contrast-energy swing is an objective coverage-domain signal-processing proxy, not a direct measurement of human reading speed or perceived sharpness.
