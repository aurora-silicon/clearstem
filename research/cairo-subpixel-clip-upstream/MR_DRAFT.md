# Merge Request Draft: `ft: Prevent masked glyph clipping from hinted outlines and FIR LCD padding`

**Target repository:** `https://gitlab.freedesktop.org/cairo/cairo` (`master`)  
**Target branch:** `master` (verified against `2b02ee86bd15`, `1.18.7`)  
**Patches included:**
1. `0001-ft-Cover-target-size-outline-bbox-in-scaled-glyph-bb.patch`
2. `0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch`
3. `0003-test-Add-FreeType-hinted-and-LCD-glyph-bbox-regressi.patch`

---

## Summary

Commit `2dc173f046b5` (MR !687, closing #990) fixed unhinted quarter-pixel glyph positioning extents in `cairo-scaled-font.c`. However, two `cairo-ft` bounding-box mismatches still cause glyph ink to be clipped in masked compositing paths (non-rectangular clip masks, `CAIRO_OPERATOR_SOURCE`, or overlapping `CAIRO_OPERATOR_OVER` runs) on current `master`:

1. **Hinted outline vs. EM-size metrics (`CAIRO_HINT_METRICS_OFF` + `HINT_STYLE_SLIGHT`/`MEDIUM`/`FULL`):**
   `_cairo_ft_scaled_glyph_init_metrics()` loads the glyph at the target pixel size, then reloads it at `units_per_EM` (unhinted) when `hint_metrics` is off and derives both public metrics and internal `scaled_glyph->bbox` from the unhinted outline. Meanwhile `_cairo_ft_scaled_glyph_init_surface()` renders the target-size hinted outline. When hinting shifts a stem, crossbar, or cap-height outward, the rendered ink extends beyond `scaled_glyph->bbox` and is clipped under masked compositing (e.g., up to `-45.9%` coverage loss on `-` and `-16.7%` on `T` at 14 px under `HINT_STYLE_SLIGHT` + `HINT_METRICS_OFF`, the standard Pango/GTK4 default).
2. **FIR LCD filter padding (`CAIRO_ANTIALIAS_SUBPIXEL` / `CAIRO_ANTIALIAS_BEST`):**
   FreeType's `FT_LCD_FILTER_DEFAULT` and `FT_LCD_FILTER_LIGHT` pad rendered bitmaps by up to `±1` device pixel along the filter axis (`RGB`/`BGR` horizontal, `VRGB`/`VBGR` vertical). This padding was omitted from `scaled_glyph->bbox`, clipping outer LCD filter columns/rows in overlapping `CAIRO_OPERATOR_OVER` runs.

## Changes

- **Commit 1 (`src/cairo-ft-font.c`):** Capture `FT_Outline_Get_BBox()` from the target-size outline already loaded in `_cairo_ft_scaled_glyph_init_metrics()` (zero extra `FT_Load_Glyph()` calls) and union it into internal `scaled_glyph->bbox` after `_cairo_scaled_glyph_set_metrics()`. Public `cairo_scaled_font_glyph_extents()` / `cairo_text_extents()` remain strictly linear and unchanged. *(Potential maintainer optimization: Commit 1 currently calls `FT_Outline_Get_BBox()` for all `CAIRO_FT_GLYPH_TYPE_OUTLINE` glyphs, which also covers synthetic oblique outlines whose `face->glyph->metrics` are not updated by `FT_GlyphSlot_Oblique()`. If glyph-cache initialization overhead is a concern, this can be narrowed to `!hint_metrics || (scaled_font->ft_options.synth_flags & CAIRO_FT_SYNTHESIZE_OBLIQUE)`.)*
- **Commit 2 (`src/cairo-ft-font.c`):** For non-empty outline glyphs rendered with `CAIRO_ANTIALIAS_SUBPIXEL`/`BEST` and a FIR LCD filter (excluding `NONE` and `INTRA_PIXEL`), expand internal `scaled_glyph->bbox` by `±CAIRO_FIXED_ONE` along the filter axis.
- **Commit 3 (`test/ft-glyph-bbox-extents.c`, `test/meson.build`):** Add a self-contained `CAIRO_TEST(ft_glyph_bbox_extents, ...)` using an embedded 1,064-byte synthetic TrueType font loaded via `FT_New_Memory_Face()` (zero external font dependencies) covering both hinted `HINT_METRICS_OFF` clipping and overlapping-`OVER` FIR LCD edge preservation across `image` and `xlib` targets.

## Upstream Coordination Note

- **Bug 1 (Hinted outline vs. EM-size metrics)** is tracked upstream as [Issue #987](https://gitlab.freedesktop.org/cairo/cairo/-/work_items/987), with two open MRs: [!684](https://gitlab.freedesktop.org/cairo/cairo/-/merge_requests/684) (unions hinted/unhinted `fs_metrics`) and Draft [!686](https://gitlab.freedesktop.org/cairo/cairo/-/merge_requests/686) (makes public ink bounds follow `hint_style`, currently awaiting review of 118 changed test images across 24 tests). Commit 1 differs by leaving public `fs_metrics` unchanged and widening only internal `scaled_glyph->bbox` (0 existing test-image regressions). Coordinate on `#987` / `!686` rather than opening a duplicate MR.
- **Bug 2 (FIR LCD filter ±1 px padding)** has no open upstream issue or MR and can be submitted independently (Commit 2 + the LCD portion of Commit 3).

## Verification

- `ft-glyph-bbox-extents` fails on unmodified `master` (`2b02ee86bd15`), fails on the LCD sub-case with Commit 1 alone, and passes with Commits 1+2 on both `image` and `xlib` (`xvfb-run`).
- `glyph-subpixel-extents` and `ft-font-create-for-ft-face` pass alongside `ft-glyph-bbox-extents`.
- Both `src/cairo-ft-font.c` and `test/ft-glyph-bbox-extents.c` compile cleanly under strict `-Werror` on GCC 16.2.1 and Clang 23.1.5; all 3 fast Meson checks (`meson test --no-suite=slow`) pass.
- Clean under AddressSanitizer, LeakSanitizer (`detect_leaks=1`), and UndefinedBehaviorSanitizer (`-Db_sanitize=address,undefined`).
- Public `cairo_scaled_font_glyph_extents()` linearity verified unchanged (`0.00e+00` delta).
