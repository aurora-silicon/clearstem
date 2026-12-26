# Draft GitLab MR: `ft: Include FIR LCD filter padding in scaled glyph bbox`

**Target:** `https://gitlab.freedesktop.org/cairo/cairo` (`master`, verified against `2b02ee86bd15` / `1.18.7`)  
**Upstream overlap:** None — independent of `#987` / `!684` / `!686` and `#990` / `!687`.

---

## Summary

When FreeType renders subpixel glyphs (`CAIRO_ANTIALIAS_SUBPIXEL` or `CAIRO_ANTIALIAS_BEST`) with a FIR LCD filter (`FT_LCD_FILTER_DEFAULT` or `FT_LCD_FILTER_LIGHT`), the filtered bitmap is padded by up to ±1 device pixel along the filter axis (`RGB`/`BGR` horizontally, `VRGB`/`VBGR` vertically).

`_cairo_ft_scaled_glyph_init_metrics()` did not include this ±1 px padding in `scaled_glyph->bbox`. As a result, when subpixel glyphs enter masked compositing paths (for example, overlapping `CAIRO_OPERATOR_OVER` runs where Cairo renders into an intermediate component-alpha mask sized to `scaled_glyph->bbox`), the outer filtered edge column/row is clipped.

## Changes

1. **`0001-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch`** (`src/cairo-ft-font.c`, `+21` lines):
   - After `_cairo_scaled_glyph_set_metrics()`, if the glyph is a non-empty outline rendered with `CAIRO_ANTIALIAS_SUBPIXEL`/`CAIRO_ANTIALIAS_BEST` and a FIR LCD filter (excluding `CAIRO_LCD_FILTER_NONE` and `CAIRO_LCD_FILTER_INTRA_PIXEL`), expand `scaled_glyph->bbox` by `±CAIRO_FIXED_ONE` along the filter axis (`y` for `VRGB`/`VBGR`, `x` otherwise).
   - Public `cairo_scaled_font_glyph_extents()` / `cairo_text_extents()` remain unchanged.
2. **`0002-test-Add-FreeType-LCD-filter-glyph-bbox-regression-t.patch`** (`test/ft-lcd-filter-bbox.c`, `test/meson.build`):
   - Self-contained `CAIRO_TEST(ft_lcd_filter_bbox, ...)` using an embedded 1,064-byte synthetic TrueType font (`FT_New_Memory_Face`, zero external font dependencies, no `.ref.png` files).
   - Compares single-call vs. split-call `cairo_show_glyphs()` for two glyphs (`'T'` and `'-'`) whose bounding boxes overlap (triggering masked component-alpha `OVER`) while their ink pixels remain disjoint, across `RGB` and `VRGB` subpixel orders on `image` and `xlib`.

## Verification

- Fails on unmodified `master` (`2b02ee86bd15`): `image: subpixel-rgb overlapping OVER at (20, 32) clipped LCD filter edge`.
- Passes with Commit 1 on `image` (GCC 16.2.1 & Clang 23.1.5) and `xlib` (`xvfb-run`).
- Both touched files compile with `0` warnings under strict `-Werror` on GCC 16.2.1 and Clang 23.1.5.
- `meson test --no-suite=slow`: `3/3 OK` (`check-headers.sh`, `check-preprocessor-syntax.sh`, `check-doc-syntax.sh`).
