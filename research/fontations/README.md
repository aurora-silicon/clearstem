# Modern Chromium / Electron / Fontations Text Rendering on Linux

An objective, source-grounded investigation of Chromium's Rust **Fontations / Skrifa** text pipeline on Linux, an ABI & security audit of the `fontlab` `LD_PRELOAD` shim, a 69-face multi-engine empirical benchmark (`FreeType 2.15.0` vs. `Skrifa 0.50.0` vs. Clearstem), a four-part scaler/rasterizer/gamma isolation experiment, a **safeguarded zero-allocation reusable-scratch `no_std + alloc` `skrifa` prototype** targeting upstream `googlefonts/fontations` **#1407** and **#1493**, a **25-face strictly disjoint held-out validation**, and automated glyph-cache / subpixel-phase correctness tests.

## Contents

- **[`RFC-skrifa-skia-optical-stem-compensation.md`](RFC-skrifa-skia-optical-stem-compensation.md)** — Standalone upstream RFC for `googlefonts/fontations` issues **#1407** (Stem darkening) and **#1493** (CFF stem darkening), decoupled from FreeType/Cairo/GTK4 changes.
- **[`patches/skrifa-stem-darkening-prototype.patch`](patches/skrifa-stem-darkening-prototype.patch)** — Zero-dependency, `#![forbid(unsafe_code)]`, `no_std + alloc` prototype patch against `skrifa 0.50.0` featuring safeguarded stem darkening (`StemDarkening`) and reusable scratch buffers (`DarkenScratch`) as the primary implementation.
- **[`pipeline-architecture.md`](pipeline-architecture.md)** — Source-grounded trace across pinned Chromium (`0334f091`), Skia (`21dc7d41`), and Fontations (`47dc906e` / `skrifa 0.50.0`), including `SkMaskGamma` divergence, tricky-font handling, CLI flags, and upstream issue index.
- **[`fontlab-audit.md`](fontlab-audit.md)** — Line-cited audit & sandboxed Chromium 159 / Electron compatibility testing of [`vladgabrielboca/fontlab`](https://github.com/vladgabrielboca/fontlab) (`3f34970`).
- **[`run_bench.sh`](run_bench.sh)** & **[`harness/`](harness/)** — Reproducible `#![forbid(unsafe_code)]` Rust benchmark, reusable scratch (`safeguard.rs`), held-out validator (`heldout.rs`), and automated glyph-cache / subpixel-phase test suite (`cache.rs`).
- **Raw Datasets:** [`combined_comparison.csv`](results/combined_comparison.csv), [`skrifa_summary.csv`](results/skrifa_summary.csv), [`skrifa_safeguard_summary.csv`](results/skrifa_safeguard_summary.csv), [`skrifa_scratch_bench.csv`](results/skrifa_scratch_bench.csv), [`heldout_validation.csv`](results/heldout_validation.csv), [`heldout_manifest.tsv`](results/heldout_manifest.tsv), [`scaler_vs_rasterizer.csv`](results/scaler_vs_rasterizer.csv), [`edge_cases.csv`](results/edge_cases.csv).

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

### 3. 69-Face, 13-Script Multi-Engine Benchmark & Reusable Scratch Speedup

Evaluated on the exact same SHA-256-pinned manifest and shared HarfBuzz glyph IDs ([`results/combined_comparison.csv`](results/combined_comparison.csv), [`results/skrifa_scratch_bench.csv`](results/skrifa_scratch_bench.csv)):

| Engine & Mode (`n=69`) | Avg `≥10%` Cliffs (`8–32`) | Individual-Glyph `≥10%` Cliffs | Multi-Hole Counters @ `10 / 12 / 14 ppem` | Max Adv. Drift | Exact CBox Clips | Subpixel Contrast Swing (`14 ppem`) | Mean Uncached Speed (`µs/gl`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `ft_native` | `37 / 69` | `876` | `89.0% / 95.4% / 93.2%` | `10.45%` | `0` | `8.50%` | `5.69` |
| `ft_autohint` | `51 / 69` | `853` | `93.4% / 95.3% / 93.0%` | `8.45%` | `0` | `7.94%` | `2.93` |
| `ft_hintless` | `0 / 69` | `0` | `100.0% / 100.0% / 100.0%` | `0.13%` | `0` | `8.01%` | `1.57` |
| `ft_clearstem` | `0 / 69` | `8` | `97.2% / 97.8% / 98.7%` | `0.13%` | `0` | `4.62%` | `2.32` |
| `skrifa_hinted_strong` | `35 / 69` | `1,243` | `89.3% / 94.1% / 93.2%` | `10.77%` | `0` | `9.36%` | `5.77` |
| `skrifa_hinted_smooth` *(Skia def.)* | `35 / 69` | `663` | `88.5% / 94.1% / 92.6%` | `8.45%` | `0` | `7.88%` | `5.81` |
| `skrifa_hintless` | `0 / 69` | `0` | `100.0% / 100.0% / 100.0%` | `0.13%` | `0` | `8.01%` | **`1.21`** |
| `skrifa_clearstem` *(unsafeguarded)* | `0 / 69` | `0` | `97.8% / 98.8% / 99.6%` | `0.13%` | `0` | `4.94%` | `2.63` |
| `skrifa_clearstem_safeguarded_alloc` | `0 / 69` | `2` | `99.9% / 99.8% / 100.0%` | `0.13%` | `0` | `5.09%` | `2.81` |
| **`skrifa_clearstem_safeguarded_scratch`** *(primary)* | **`0 / 69`** | `2` | **`99.9% / 99.8% / 100.0%`** | **`0.13%`** | **`0`** | **`5.09%`** | **`2.03`** |

**Reusable-Scratch Head-to-Head (`results/skrifa_scratch_bench.csv`, `200` iters @ `14 ppem`):**
- Eliminating per-glyph heap allocations via `ClearstemScratch` / `DarkenScratch` cuts total uncached latency from **`2.808 µs/gl` → `2.034 µs/gl`** (**`1.38×`** speedup; **`48.4%`** of darkening overhead eliminated; **`2.85×`** faster than `skrifa_hinted_smooth` overall and **`4.18×`** faster on TrueType: `7.060 → 1.689 µs/gl`, CFF/CFF2: `4.072 → 3.012 µs/gl`).
- **Bit-exact equivalence:** **`18,900` glyph × size × phase renders** (`69` faces × sample + counter glyphs × `{8, 10, 12, 14, 24}` ppem × `{0.00, 0.25, 0.50, 0.75}` phase) confirmed **`0` diff pixels** and exact `f32` command parity between `alloc` and `scratch`, with **`0`** scratch reallocations during steady-state timing.

![Multi-Engine 69-Face Comparison Chart](results/engine_comparison_chart.png)

![Same-Font 14 ppem Pixel Grid](results/same_font_pixel_grid.png)

### 4. Held-Out Unseen Font Validation (`n = 25`, 100% Disjoint)

Validated on **25 genuinely unseen font files** (`0` path overlap and `0` SHA-256 overlap with [`../font-corpus/results/manifest.tsv`](../font-corpus/results/manifest.tsv)) spanning Liberation/URW/JetBrainsMono/Source Serif Display/Noto Display & Mono/Variable Italics (TTF + CFF2), 7 non-Latin scripts (Cyrillic, Greek, Hebrew, Arabic/Nastaliq, Devanagari, Thai, CJK Serif Bold), and pixel-aligned `Unbroken-Regular.ttf` ([`results/heldout_validation.csv`](results/heldout_validation.csv)):
- **Fractional-positioning contrast swing (`14 ppem`, `24` scalable faces):** `6.39%` (hintless) → **`4.53%`** (safeguarded Clearstem), **`-1.87 pp` (`-29.2%` relative)**.
- **Counter preservation @ `10 / 12 / 14 ppem`:** **`100.0% / 98.9% / 99.5%`** (`100%` on all unseen Display/Black/CJK-Bold faces).
- **Size-ramp cliffs (`8–32 ppem`) & exact CBox clips:** **`0 / 0 / 0`**.
- **Uncached speed (`14 ppem`):** `hintless = 1.26 µs/gl`, `safeguarded_alloc = 2.82 µs/gl`, **`safeguarded_scratch = 2.06 µs/gl`** (**`1.37×`** speedup vs alloc; **`0` diff pixels** across all 25 faces).
- **Pixel-aligned opt-out (`Unbroken-Regular.ttf` @ `10 / 20 ppem`):** **`0 / 0` diff pixels** vs hintless when opted out (vs `333 / 751` diff pixels if forced darkened without opt-out).

### 5. Automated Glyph-Cache, Subpixel-Phase & Scratch Correctness Tests

`cargo test` in [`harness/`](harness/) passes **`9 / 9` tests** (`#![forbid(unsafe_code)]`, `0` warnings) covering:
- Full 9-field `GlyphCacheKey`: `(font_id, glyph_id, size_bits, var_coords_hash, phase_x, phase_y, optical_comp_enabled, safeguard_enabled, darkening_params)` across optical-compensation toggles, safeguard toggles, darkening curve changes, variable `wght` axes, fractional sizes, full `4 × 4` 2D subpixel phase grids (`0.00, 0.25, 0.50, 0.75`), canonical `-0.0 == +0.0`, and per-font pixel-aligned opt-out (`Unbroken-Regular.ttf`).
- Zero stale state in reused `ClearstemScratch` across complex CJK, empty glyphs (space), degenerate synthetic contours, variable axes, and safeguarded/unsafeguarded toggles (bit-exact vs fresh scratch & allocating path).
- Zero reallocations after warm-up across 660 darkened glyph draws (`66` glyphs × `10` sizes).

### 6. Fontlab (`LD_PRELOAD` Shim) Assessment — Summary
- **What works:** Loads inside Chromium 159's default userns + seccomp-bpf sandbox (`1,238` FT glyphs in renderer, `0` crashes) and achieves `48/48` bit-exact glyphs vs. direct `libfreetype.so.6` under `FREETYPE=1` + `hintnone`.
- **Why it is not a sustainable solution for Clearstem:**
  1. **Bypasses Clearstem in all standard modes:** `chromium_darkening != off` hardcodes `FT_LOAD_TARGET_LIGHT` (forcing FreeType's autofitter and producing `0` diff pixels with Clearstem's `truetype:no-stem-darkening=0`).
  2. **Zero `ARM64` support** (`#if defined(__x86_64__)` stubs out hooking completely).
  3. **Hardware CFI / IBT breakage & ABI fragility:** Overwrites `endbr64` with `ff 25 00 00 00 00` (faults under hardware Intel CET/IBT), fails static 3-hop ELF discovery (`-4`) on locally installed **VS Code 1.151.1** (`/usr/share/code/code`), breaks under SUID `chrome-sandbox` / Flatpak / Snap (`AT_SECURE=1`), and runs `mprotect(RW)` on active `.text` in its lazy fallback.
  4. **Double-gamma hazard:** Applies Skia's `fPreBlend.fG` on top of FreeType output (`+12%–29%` ink inflation if `CLEARSTEM_FT_GAMMA` is set).

### 7. Readiness & Methodological Caveats
- **Ready for independent upstream `googlefonts/fontations` discussion (#1407 / #1493):** Safe-Rust `no_std + alloc` safeguarded `StemDarkening` + reusable `DarkenScratch` patch, 69-face + 25-face disjoint held-out benchmarks, zero-allocation proof, and 9/9 cache/scratch correctness tests.
- **Awaiting follow-up before final upstream parameter freeze:** Real macOS CoreText side-by-side raster comparison (`../macos-parity/`), independent reproduction on additional hosts/architectures (`aarch64`), and human visual evaluation beyond the objective coverage-domain contrast-energy proxy.
