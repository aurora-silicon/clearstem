# Draft GitLab MR: `ft: Cover target-size outline bbox in scaled glyph bbox`

**Target:** `https://gitlab.freedesktop.org/cairo/cairo` (`master`, verified against `2b02ee86bd15` / `1.18.7`)  
**Related upstream:** [Issue #987](https://gitlab.freedesktop.org/cairo/cairo/-/work_items/987), [MR !684](https://gitlab.freedesktop.org/cairo/cairo/-/merge_requests/684), [Draft MR !686](https://gitlab.freedesktop.org/cairo/cairo/-/merge_requests/686)  
**When to open:** Only after checking on `#987` / `!686` (see `COMMENT_ON_987_AND_686.md`) if maintainers prefer preserving linear public `fs_metrics` and fixing clipping solely via internal `scaled_glyph->bbox`.

---

## Summary

When `CAIRO_HINT_METRICS_OFF` is combined with outline hinting (`CAIRO_HINT_STYLE_SLIGHT`, `MEDIUM`, or `FULL`), `_cairo_ft_scaled_glyph_init_metrics()` reloads the glyph at `units_per_EM` (unhinted) and computes both public metrics and internal `scaled_glyph->bbox` from that unhinted outline, while `_cairo_ft_scaled_glyph_init_surface()` renders the target-size hinted outline.

When hinting (or synthetic oblique) moves rasterized ink outside the unhinted box, masked compositing paths clip the glyph — even after commit `2dc173f046b5` (`#990`).

Unlike `!684` and `!686` (which modify public `fs_metrics` and alter existing test-suite reference outputs), this MR leaves public `cairo_scaled_font_glyph_extents()` strictly linear and unchanged, widening only internal `scaled_glyph->bbox`.

## Changes

1. **`0001-ft-Cover-target-size-outline-bbox-in-scaled-glyph-bb.patch`** (`src/cairo-ft-font.c`, `+30` lines):
   - Compute tight `FT_Outline_Get_BBox()` from the target-size outline already loaded in `_cairo_ft_scaled_glyph_init_metrics()` (no extra `FT_Load_Glyph()` call) and union it into `scaled_glyph->bbox` after `_cairo_scaled_glyph_set_metrics()`.
   - *(Note for reviewers: if per-glyph cache-init cost is a concern, the `FT_Outline_Get_BBox()` call can be gated to `!hint_metrics || (scaled_font->ft_options.synth_flags & CAIRO_FT_SYNTHESIZE_OBLIQUE)`.)*
2. **`0002-test-Add-FreeType-hinted-outline-glyph-bbox-regressi.patch`** (`test/ft-hinted-outline-bbox.c`, `test/meson.build`):
   - Self-contained `CAIRO_TEST(ft_hinted_outline_bbox, ...)` using an embedded 1,064-byte synthetic TrueType font (`FT_New_Memory_Face`, zero external font dependencies, no `.ref.png` files).
   - Tests `HINT_STYLE_SLIGHT` and `HINT_STYLE_FULL` with `HINT_METRICS_OFF` under non-rectangular clip masks across 64 fractional positions on `image` and `xlib`.

## Verification

- Fails on unmodified `master` (`2b02ee86bd15`): `image: gray-slight glyph 'H' at (16, 32.5) clipped under mask`.
- Passes with Commit 1 on `image` (GCC 16.2.1 & Clang 23.1.5) and `xlib` (`xvfb-run`).
- Both touched files compile with `0` warnings under strict `-Werror` on GCC 16.2.1 and Clang 23.1.5.
- `meson test --no-suite=slow`: `3/3 OK` (`check-headers.sh`, `check-preprocessor-syntax.sh`, `check-doc-syntax.sh`).
- Public `cairo_scaled_font_glyph_extents()` linearity delta: `0.00e+00`; `0` existing test-image regressions.
