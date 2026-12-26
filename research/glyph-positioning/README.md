# Fractional Glyph Positioning, Kerning Accuracy & Premature Metric Rounding

Empirical investigation of OpenType kerning fidelity, cumulative paragraph advance drift, display-scaling layout consistency (`100%–200%`), glyph-origin subpixel quantization, and RGB subpixel AA separation across Linux text-rendering stacks (**HarfBuzz → Pango → Cairo/GTK4**, **Qt 6.12.1**, **Chromium 159 / Skia / Fontations**) plus a companion **macOS CoreText / CoreGraphics** harness.

> **Status:** Investigation frozen (no further Linux experiments planned pending macOS CoreText hardware validation via [`src/macos_positioning_bench.m`](src/macos_positioning_bench.m)). For exact file/line citations across FreeType, Cairo, GTK4, Qt6, Chromium/Skia, and the API-vs-patch gap matrix, see [`pipeline-rounding-audit.md`](pipeline-rounding-audit.md).
>
> **Upstream Cairo `master` update:** The Cairo `1.18.6` unhinted `CAIRO_ROUND_GLYPH_POS_ON` clipping bug documented below was subsequently fixed on upstream Cairo `master` via `cairo#990` (`2dc173f046b5`), while follow-up verification against `master` (`2b02ee86bd15`, `1.18.7`) uncovered **two separate, still-unfixed `cairo-ft` bbox-clipping defects** (`CAIRO_HINT_METRICS_OFF` + outline hinting, and FIR LCD filter padding). Those upstream patches and native `cairo-test-suite` regression test are packaged independently in [`../cairo-subpixel-clip-upstream/`](../cairo-subpixel-clip-upstream/README.md).

---

## Executive Summary

1. **Premature metric rounding and native TrueType bytecode hinting — not missing RGB subpixel AA — are the dominant causes of broken kerning and scaling reflows on Linux.**
   - Across **5,062 OpenType kerning pairs** (`69`-face corpus), `ft_native_rounded` incurs **`0.320 px` median (`0.890 px` p95) error** (`35.1%` of the kerning adjustment itself!). Even *without* rounding (`ft_native_unrounded`), native hinting still distorts pairs by **`0.273 px` median (`0.758 px` p95)**.
   - Unrounded `hintless` and **`Clearstem`** both cut pairwise kerning error by **64×** to **`0.005 px` median (`0.014 px` p95)** and hold 520-char paragraph internal drift to **`0.39 px` median** (vs **`28.02 px` median / `224.4 px` p95** for `ft_native_rounded`) with **`0/240` line-count mismatches** across `100%–200%` scaling. *(Attribution note: these kerning and reflow gains come from unrounded metrics already supported by existing configuration APIs; Clearstem's distinct contribution is reducing phase-dependent grayscale contrast instability by `-48.8%` with zero chromatic fringing.)*
2. **Existing configuration APIs already fix layout metrics in modern GTK4, Qt6, and Chromium — *provided* legacy hinting/rounding flags aren't re-enabled.**
   - **GTK4 4.24.1 (`AUTOMATIC` default)** achieves **`0.0000 px`** pairwise kerning error and **`≤ 0.0027%`** logical width drift across `100%–200%`, whereas switching to `GTK_FONT_RENDERING_MANUAL` (default `gtk-hint-font-metrics=TRUE`) reintroduces **`0.3075 px` mean (`0.8232 px` max)** kerning error and a **`67.5 logical px`** width swing across `100%–200%`.
   - **Qt 6.12.1** (`PreferDefaultHinting` / `PreferNoHinting`) achieves **`0.0081 px`** kerning error and **`100%` DPR scaling invariance** (`0.0786%` vs design), whereas `PreferFullHinting` degrades kerning **`88×`** (`0.7161 px` mean, `1.8945 px` max) and collapses to 1-phase floor snapping (`0.9375 px` max centroid error).
   - **Chromium 159 (`@font-face`)** achieves **`0.0034–0.0062 px`** kerning error, **`0.00%–0.06%`** width drift, identical **`10` wrapped lines**, and active 4-phase Skia positioning (`0.125–0.167 devpx` max centroid error) at every scale from `100%` to `200%`.
3. **Genuine upstream bug discovered in Cairo 1.18.6 (`CAIRO_ROUND_GLYPH_POS_ON` vs `PHASE`):**
   - Cairo 1.18.6 *does* have 4-phase subpixel glyph caching (`cairo-image-compositor.c:1136-1137`), **but** `cairo-image-surface.c:1045` hardcodes `CAIRO_ROUND_GLYPH_POS_ON`, causing `_cairo_scaled_font_glyph_device_extents()` (`cairo-scaled-font.c:2221,2293`) to compute clip/mask rectangles using `_cairo_lround(x)` while compositing at `POSITION(x) = floor(x + 0.125)`.
   - On any masked glyph composite (`CAIRO_OPERATOR_SOURCE`, as used by Clearstem's GTK4 atlas uploader `gskgpucachedglyph.c:121`, or overlapping kerned runs under `OVER`), pixel column `x` is **sliced off at `phase = 0.50–0.56`**, losing **`-7.38%` ink coverage** and causing a **non-monotonic `+0.34 px` centroid jump**!
4. **Adaptive stem darkening (`Clearstem`) and fractional positioning reinforce each other without RGB LCD fringing:**
   - Moving from `1-phase` (integer snap) to `4-phase` (`0.25 px`) cuts optical centroid error from **`0.500 px` → `0.131–0.139 px`**, but introduces `9.76%` phase-dependent contrast shimmer under stock hintless grayscale.
   - **Clearstem grayscale (4-phase)** cuts that shimmer nearly in half (**`9.76% → 5.00%`**) with **`0.000` color fringe**, whereas RGB LCD (`FT_RENDER_MODE_LCD`) lowers shimmer to `0.57–0.62%` only by injecting **`0.134–0.146` edge chroma fringing** (making LCD strictly an optional 1× upright RGB-stripe optimization, never a prerequisite for fractional positioning).

---

## 1. Pairwise Kerning & Cumulative Paragraph Drift (69 Faces, 13 Scripts)

![Pairwise Kerning Error & Cumulative Paragraph Drift](results/kerning_and_drift_chart.png)

| FreeType / HarfBuzz Mode | Pairwise Kerning Median / p95 (`n = 5,062`) | Med Rel Kern Error | Paragraph Drift Med / p95 (`69 faces × 9 sizes`) | Max Internal Glyph Drift Med / p95 |
| :--- | :---: | :---: | :---: | :---: |
| `ft_native_rounded` | `0.320 px` / `0.890 px` | `35.1%` | `1.03%` / `4.92%` | `28.02 px` / `224.40 px` |
| `ft_native_unrounded` | `0.273 px` / `0.758 px` | `29.9%` | `0.94%` / `4.79%` | `26.12 px` / `222.27 px` |
| `ft_autohint_rounded` | `0.242 px` / `0.477 px` | `26.2%` | `0.81%` / `3.12%` | `21.33 px` / `130.12 px` |
| `ft_hintless_rounded` | `0.242 px` / `0.477 px` | `26.2%` | `0.81%` / `3.12%` | `21.33 px` / `130.12 px` |
| `ft_autohint_unrounded` | `0.005 px` / `0.014 px` | `0.6%` | `0.01%` / `0.05%` | `0.39 px` / `2.65 px` |
| `ft_hintless_unrounded` | `0.005 px` / `0.014 px` | `0.6%` | `0.01%` / `0.05%` | `0.39 px` / `2.65 px` |
| **`ft_clearstem_unrounded`** | **`0.005 px` / `0.014 px`** | **`0.6%`** | **`0.01%` / `0.05%`** | **`0.39 px` / `2.65 px`** |

---

## 2. Scaling Consistency (`100%, 125%, 133%, 150%, 175%, 200%`) & Live Application Stacks

![Layout & Line-Wrap Consistency Across 100%-200% Display Scaling](results/scaling_consistency_chart.png)

### Live Stack Measurements (`InterVariable.ttf`, SHA-256 `4989b125...`, 14px)

| Live Application Stack & Mode | Pairwise Kerning Mean / Max | Paragraph Width Drift (`100%–200%`) | Live Centroid Error Max / RMS | Observed Subpixel Phases |
| :--- | :---: | :---: | :---: | :---: |
| **Pango 1.58.2 / GTK4 `MANUAL`** (`HINT_METRICS_ON`, `round=TRUE`) | `0.3075 px` / `0.8232 px` | `-1.02%` to `+0.67%` (`67.5 px` swing) | `0.2358 px` / `0.1082 px` | 4-phase (`OVER`) |
| **Pango 1.58.2 / GTK4 `AUTO`** (`HINT_METRICS_OFF`, `round=FALSE`, `SLIGHT`) | **`0.0000 px` / `0.0000 px`** | **`0.0000%` to `0.0027%`** | `0.2358 px` / `0.1082 px` | 4-phase (`OVER`) |
| **Pango / GTK4 Clearstem** (`HINT_METRICS_OFF`, `round=FALSE`, `NONE`) | **`0.0000 px` / `0.0000 px`** | **`0.0000%` to `0.0027%`** | `0.2708 px` / `0.1197 px` | 4-phase (`OVER`) |
| **Qt 6.12.1** (`PreferFullHinting`) | `0.7161 px` / `1.8945 px` | `+0.2343%` (constant across DPR) | `0.9375 px` / `0.5502 px` | **1-phase (floor!)** |
| **Qt 6.12.1** (`PreferDefault` / `PreferVertical` / `PreferNoHinting`) | `0.0081 px` / `0.0146 px` | `-0.0786%` (constant across DPR) | `0.2171 px` / `0.1295 px` | 4-phase (floor bias) |
| **Chromium 159.0.8154.112** (`@font-face`, Skia+Fontations) | `0.0034–0.0062 px` | **`0.0000%` to `0.056%`** (`10` lines all scales) | `0.125–0.167 devpx` / `0.068–0.092` | 4-phase (`SkPackedGlyphID`) |

### Corpus Line-Wrap Reflow Audit (`12 faces × 5 logical sizes × 6 scales = 240 runs/mode`)

- `ft_native_rounded`: **`36.2%`** exact wrap match, **`13.8%` (`33/240`)** change total paragraph line count across scales.
- `ft_hintless_rounded`: **`43.8%`** exact wrap match, **`12.1%` (`29/240`)** change total line count.
- **`ft_clearstem_unrounded` / `ft_hintless_unrounded`**: **`95.0%`** exact wrap match, **`0.0%` (`0/240`)** line-count changes!

---

## 3. Glyph-Origin Quantization, Clearstem Interaction & RGB Subpixel AA Separation

![Glyph-Origin Quantization, Contrast Shimmer & RGB Subpixel AA Separation](results/phase_quantization_chart.png)

| Rasterizer Mode | Phase Buckets | Median Max Centroid Err | Median RMS Centroid Err | Median Contrast Shimmer | Edge Chroma Fringe |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `hintless` (Grayscale) | `1-phase` (integer snap) | `0.500 px` | `0.290 px` | `0.00%` (frozen) | `0.000` |
| `hintless` (Grayscale) | `4-phase` (`0.25 px`) | `0.131 px` | `0.077 px` | `9.76%` | `0.000` |
| `hintless` (Grayscale) | `8-phase` (`0.125 px`) | `0.073 px` | `0.045 px` | `10.55%` | `0.000` |
| **`clearstem` (Grayscale)** | **`4-phase` (`0.25 px`)** | **`0.139 px`** | **`0.078 px`** | **`5.00%` (`-48.8%`)** | **`0.000`** |
| **`clearstem` (Grayscale)** | **`8-phase` (`0.125 px`)** | **`0.077 px`** | **`0.046 px`** | **`5.74%` (`-45.6%`)** | **`0.000`** |
| `lcd_hintless` (RGB LCD) | `4-phase` (`0.25 px`) | `0.127 px` | `0.077 px` | `0.62%` | `0.137` |
| `lcd_clearstem` (RGB LCD) | `4-phase` (`0.25 px`) | `0.127 px` | `0.077 px` | `0.57%` | `0.134` |

---

## 4. Upstream Cairo 1.18.6 Masked Subpixel Extent-Clipping Bug

![Upstream Cairo 1.18.6 Subpixel Extent-Clipping Bug](results/cairo_extent_clip_bug.png)

**Independently verified against clean, unmodified upstream Cairo `1.18.6` (tag `1.18.6`, commit `018b3424a10e`, zero Clearstem patches, zero Pango/GTK)** via minimal standalone reproducer [`src/cairo_subpixel_clip_repro.c`](src/cairo_subpixel_clip_repro.c):

| Font (14 px `'H'`, Clean Upstream Cairo 1.18.6) | `OVER` (unmasked, `0.50`) | `SOURCE` (masked, `0.50`) | `OVERLAP-OVER` (2 overlapping glyphs under `OVER`, `0.50`) |
| :--- | :---: | :---: | :---: |
| **Inter Variable** (`InterVariable.ttf`) | `sum=37.235`, `bbox=[9..17]` | **`sum=34.486` (`-7.38%`), `bbox=[10..17]`** (`x_com` jumps `+0.34 px`) | **`sum=67.439` (`-3.96%`), `bbox=[10..21]`** (col `9` sliced off) |
| **Noto Sans Regular** (`NotoSans-Regular.ttf`) | `sum=35.588`, `bbox=[9..17]` | **`sum=33.816` (`-4.01%`), `bbox=[10..17]`** (col `9` sliced off) | **`sum=65.267` (`-2.12%`), `bbox=[10..21]`** (col `9` sliced off) |

Full 16-phase dataset in [`results/cairo_extent_clip_bug.csv`](results/cairo_extent_clip_bug.csv).

> **Follow-up on upstream Cairo `master` (`2b02ee86bd15`, `1.18.7`):** Upstream commit `2dc173f046b5` (`cairo#990`) already fixed the unhinted `CAIRO_ROUND_GLYPH_POS_ON` defect shown above on `master`. Re-testing on `master` isolated two distinct, still-unfixed `cairo-ft` bbox-clipping defects (`CAIRO_HINT_METRICS_OFF` with outline hinting `SLIGHT`/`MEDIUM`/`FULL`, and `CAIRO_ANTIALIAS_SUBPIXEL` FIR LCD filter padding — `3,863` failures → `0`). See [`../cairo-subpixel-clip-upstream/README.md`](../cairo-subpixel-clip-upstream/README.md) and [`../cairo-subpixel-clip-upstream/ISSUE_DRAFT.md`](../cairo-subpixel-clip-upstream/ISSUE_DRAFT.md) for the standalone 3-patch upstream submission package.

---

## 5. Reproducing & Running the macOS CoreText Companion Harness

### Linux (all corpus benchmarks + live Pango/GTK4, Qt6, Chromium probes + charts)
```bash
./run_all.sh
```

### macOS CoreText / CoreGraphics Parity (identical SHA-256 font binary)
```bash
clang -O2 -Wall -Wextra -fobjc-arc \
  -framework CoreText -framework CoreGraphics -framework Foundation -framework CoreFoundation \
  src/macos_positioning_bench.m -o macos_positioning_bench
./macos_positioning_bench /path/to/InterVariable.ttf results/macos_positioning.csv
```
