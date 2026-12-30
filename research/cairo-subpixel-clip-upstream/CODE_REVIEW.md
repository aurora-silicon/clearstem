# Pre-Submission Code Review: FreeType `scaled_glyph->bbox` Clipping Patches

**Base commit:** upstream Cairo `master` `2b02ee86bd15` (`1.18.7`)  
**Reviewed patches:**
1. [`0001-ft-Cover-target-size-outline-bbox-in-scaled-glyph-bb.patch`](0001-ft-Cover-target-size-outline-bbox-in-scaled-glyph-bb.patch) (`+30` lines in `src/cairo-ft-font.c`)
2. [`0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch`](0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch) (`+21` lines in `src/cairo-ft-font.c`)
3. [`0003-test-Add-FreeType-hinted-and-LCD-glyph-bbox-regressi.patch`](0003-test-Add-FreeType-hinted-and-LCD-glyph-bbox-regressi.patch) (`+426` lines in `test/ft-glyph-bbox-extents.c` + `test/meson.build`)

---

## 1. Findings Fixed During Final Code Review

Four concrete issues were identified during line-by-line review of the initial patch series and resolved before regenerating the final patches:

| # | Severity | Finding | Resolution |
| :--- | :---: | :--- | :--- |
| **1** | **High** (Memory safety) | `test/ft-glyph-bbox-extents.c` originally called `FT_Done_Face()` and `FT_Done_FreeType()` directly after `cairo_font_face_destroy()`. Because Cairo keeps `cairo_scaled_font_t` entries alive in its global holdover cache (`_cairo_scaled_font_map`), freeing `FT_Face` / `FT_Library` early risks a use-after-free on later cache eviction or `cairo_debug_reset_static_data()`. | Bound `{FT_Library, FT_Face}` ownership to the `cairo_font_face_t` via `cairo_font_face_set_user_data()` with `_destroy_ft_test_font()`, matching Cairo's documented pattern (`test/cairo-test.c:1886`). Verified clean under `ASan + LSan + UBSan`. |
| **2** | **Medium** (Precision) | Patch 1 originally used `FT_Outline_Get_CBox()`, which returns the convex hull of off-curve Bezier control points rather than the tight curve extrema, potentially causing unnecessary bbox inflation and spurious `overlap` detection on curved glyphs. | Switched to `FT_Outline_Get_BBox()` (`#include FT_BBOX_H`), which computes the exact tight curve bounding box and checks its `FT_Error == 0` return value. |
| **3** | **Medium** (Test coverage) | Patch 3 originally tested only `CAIRO_ANTIALIAS_GRAY` (`HINT_STYLE_SLIGHT` / `FULL`), leaving Patch 2 (FIR LCD filter padding) uncovered in `cairo-test-suite`. | Added Part 2 in `test/ft-glyph-bbox-extents.c` testing `CAIRO_ANTIALIAS_SUBPIXEL` (`RGB` and `VRGB`) via two glyphs (`'T'` and `'-'`) whose bboxes overlap (forcing masked component-alpha `OVER`) while their ink pixels are disjoint. Verified to FAIL without Patch 2 and PASS with Patch 2. |
| **4** | **Low** (Error handling & stride safety) | `test/ft-glyph-bbox-extents.c` lacked explicit checks on `cairo_font_face_status()`, `target->cleanup(closure)` on early `surface` error return, `images[mode] == NULL`, and compared full `stride * height` including row padding bytes. | Added explicit status/NULL checks on every allocation and error path, cleanup on early exit, and row-by-row `width * 4` pixel comparison in `images_equal()`. |

---

## 2. Line-by-Line Audit Checklist

### Patch 1 (`src/cairo-ft-font.c`)
- **Memory ownership:** No heap allocations; stack-only `FT_BBox` and `cairo_fixed_t` locals. `FT_Face` lock/unlock symmetry in `_cairo_ft_scaled_glyph_init()` is unchanged.
- **Error handling:** `FT_Outline_Get_BBox()` return value is checked (`== 0`); all upstream early-return `if (unlikely (status)) return status;` paths remain intact before the bbox union runs.
- **Public API invariance:** `_cairo_scaled_glyph_set_metrics()` computes `scaled_glyph->fs_metrics` and `scaled_glyph->metrics` first; Patch 1 only widens internal `scaled_glyph->bbox`. Public `cairo_scaled_font_glyph_extents()` linearity error verified at `0.00e+00`.
- **Edge cases:**
  - Empty/space glyphs (`xMin >= xMax || yMin >= yMax`): `have_outline_bbox == FALSE`, `bbox` untouched.
  - Color (`COLR_V0`, `COLR_V1`), `SVG`, and `BITMAP` glyphs: skipped (`glyph_priv->format == CAIRO_FT_GLYPH_TYPE_OUTLINE` guard).
  - Rotated/sheared/reflected CTMs, variable fonts, synthetic bold/oblique, and vertical layout: all already applied inside `_cairo_ft_scaled_glyph_load_glyph()` (`src/cairo-ft-font.c:2429-2468`) prior to `FT_Outline_Get_BBox()`, so `outline_bbox` is already in Cairo device space (Y-up negated to Y-down via `-yMax`/`-yMin`).
  - Zero extra `FT_Load_Glyph()` calls: reuses the target-size outline already loaded on line 3251.

### Patch 2 (`src/cairo-ft-font.c`)
- **Axis & filter parity:** Matches `_render_glyph_outline()` (`src/cairo-ft-font.c:1445-1478`) identically:
  - Applies only to non-empty `CAIRO_FT_GLYPH_TYPE_OUTLINE` glyphs.
  - Triggers for `CAIRO_ANTIALIAS_SUBPIXEL` and `CAIRO_ANTIALIAS_BEST`.
  - Excludes `CAIRO_LCD_FILTER_NONE` and `CAIRO_LCD_FILTER_INTRA_PIXEL` (`FT_LCD_FILTER_LEGACY`), which add no cross-pixel padding.
  - Pads `p1.y`/`p2.y` by `±CAIRO_FIXED_ONE` for `VRGB`/`VBGR`, and `p1.x`/`p2.x` otherwise (`DEFAULT`/`RGB`/`BGR`).
- **Independence:** Operates directly on `scaled_glyph->bbox`, so it covers both `CAIRO_HINT_METRICS_ON` and `CAIRO_HINT_METRICS_OFF`.
- **Memory & error handling:** Pure arithmetic on `scaled_glyph->bbox`; zero allocations.

### Patch 3 (`test/ft-glyph-bbox-extents.c`, `test/meson.build`)
- **Memory ownership:** Heap-allocated `ft_test_font_t` (`{FT_Library, FT_Face}`) bound via `cairo_font_face_set_user_data()` (`_destroy_ft_test_font`). On every error path prior to `set_user_data()` succeeding, resources are explicitly freed.
- **Determinism:** Uses embedded 1,064-byte synthetic TrueType font loaded via `FT_New_Memory_Face()`; zero dependency on host system fonts or Fontconfig configuration.
- **Build cleanliness:** Both `src/cairo-ft-font.c` and `test/ft-glyph-bbox-extents.c` compile cleanly under strict `-Werror` with both GCC 16.2.1 and Clang 23.1.5, pass all 3 fast Meson checks (`check-headers.sh`, `check-preprocessor-syntax.sh`, `check-doc-syntax.sh`), follow `CODING_STYLE` (top-of-function declarations, ≤80-col wrapped diagnostics and 12-byte/line font array), and include `Copyright © 2026 Diljit Singh` per `HACKING`.

---

## 3. Regression Suite Verification Results

| Verification Run | Result | Notes |
| :--- | :---: | :--- |
| Unpatched `master` (`2b02ee86bd15`) + `ft-glyph-bbox-extents` | **FAIL** (expected) | `image: gray-slight glyph 'H' at (16, 32.5) clipped under mask` |
| Patch 1 only + `ft-glyph-bbox-extents` | **FAIL** (expected) | Part 1 (`gray-slight` & `gray-full`, 512 cases) passes; Part 2 fails on `image: subpixel-rgb overlapping OVER at (20, 32) clipped LCD filter edge` |
| Patch 1 + Patch 2 + `ft-glyph-bbox-extents` (`CAIRO_TEST_TARGET=image`) | **PASS** | `ft-glyph-bbox-extents`, `glyph-subpixel-extents`, `ft-font-create-for-ft-face`: `3 Passed, 0 Failed` |
| Patch 1 + Patch 2 (`xvfb-run`, `CAIRO_TEST_TARGET=xlib`) | **PASS** | `ft-glyph-bbox-extents`, `glyph-subpixel-extents`: `2 Passed, 0 Failed` |
| Strict `-Werror` compile (GCC 16.2.1 & Clang 23.1.5) | **PASS** | `src/cairo-ft-font.c` and `test/ft-glyph-bbox-extents.c` compile with `0` warnings under both compilers; Clang `cairo-test-suite` (`image`): `2 Passed, 0 Failed` |
| Fast Meson checks (`meson test --no-suite=slow`) | **PASS** | `3/3 OK` (`check-headers.sh`, `check-preprocessor-syntax.sh`, `check-doc-syntax.sh`) |
| **ASan + LSan + UBSan** (`-Db_sanitize=address,undefined`, `detect_leaks=1`) | **PASS** | `3 Passed, 0 Failed` — zero leaks, zero UAF, zero UB |
| 27 upstream FT/text/glyph tests (`CAIRO_TEST_TARGET=image`) | **0 crashes / 0 new failures** | Exact same pass/fail set as unmodified `master` plus new `ft-glyph-bbox-extents: PASS` |
| Standalone verifier (`test_ft_glyph_extent_clip.c`: Synthetic + Noto Sans) | **0 failures** | `TOTAL FAILURES: 0 (PASS)`, public linearity `adv_err=0.00e+00 h_err=0.00e+00` |
