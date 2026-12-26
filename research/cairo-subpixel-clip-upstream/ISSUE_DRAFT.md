# Upstream Cairo Issue Draft (Ready for Submission — Not Yet Filed)

**Suggested GitLab Issue Title:**
`cairo-ft: hinted outline and LCD filter extents overflow glyph bbox in masked compositing paths`

**Target repository:** `https://gitlab.freedesktop.org/cairo/cairo/-/issues`
**Verified against:**
- Upstream Cairo `master` commit `2b02ee86bd1595c1a354ec676324f7a323189fd3` (`1.18.7`, **after** commit `2dc173f046b5` / issue `#990`)
- Unmodified upstream FreeType `7f8530a61d4619cccd20009ad41bcd578703d71f` (`2.15.0`)

---

## Summary

Even after commit `2dc173f046b5` (`scaled-font: Cover subpixel positions on image and Xlib surfaces`, fixing `#990`), FreeType outline glyphs still get clipped in masked compositing paths (non-rectangular clips, `CAIRO_OPERATOR_SOURCE`, and overlapping glyphs under `CAIRO_OPERATOR_OVER`) in two cases:

1. **`CAIRO_HINT_METRICS_OFF` combined with any outline hinting (`CAIRO_HINT_STYLE_SLIGHT`, `MEDIUM`, or `FULL`)**:
   - Note: `CAIRO_HINT_STYLE_SLIGHT` + `CAIRO_HINT_METRICS_OFF` is the standard configuration used by Pango/GTK4 for fractional glyph positioning on Linux.
   - Clipping occurs at **both integer and fractional glyph coordinates**, across positive and negative coordinates and both X and Y axes.
   - Measured ink loss on upstream `master` (`2b02ee86bd15`) with unmodified upstream FreeType:
     - Embedded 1064-byte synthetic TrueType font (`14 px`, `SLIGHT + HM_OFF`): **`-44.05%`** ink lost on `'-'`, `199` clipped positive phases, `199` clipped negative phases, `24/64` overlapping translucent `OVER` failures.
     - `InterVariable.ttf` (`14 px`, `SLIGHT + HM_OFF`): `16/94` ASCII glyphs clipped at integer `(16, 32)`, `58/94` clipped at `(16.5, 32.5)`, up to **`-16.69%`** ink lost on `'T'` (`-21.31%` on `'I'` under `FULL`).
     - `NotoSans-Regular.ttf` (`14 px`, `SLIGHT + HM_OFF`): `21/94` ASCII glyphs clipped at integer `(16, 32)`, up to **`-45.86%`** ink lost on `'-'`.

2. **`CAIRO_ANTIALIAS_SUBPIXEL` with FIR LCD filtering (`FT_LCD_FILTER_DEFAULT` / `FT_LCD_FILTER_LIGHT`)**:
   - FreeType's 3-tap/5-tap FIR LCD filter pads rendered glyph bitmaps by up to `±1` device pixel along the filter axis (`horizontal` for `RGB`/`BGR`, `vertical` for `VRGB`/`VBGR`).
   - Because `scaled_glyph->bbox` is computed from pre-filter outline metrics, overlapping glyphs under ordinary `CAIRO_OPERATOR_OVER` (which enter the masked `pixman_composite_glyphs()` path) clip the outer LCD filter column on real fonts (e.g., `InterVariable.ttf` `'H'` at `(16, 32)` loses all 11 outer blue-channel pixels `(0, 0, 24) -> (0, 0, 0)` even with `HINT_STYLE_NONE` and `HINT_METRICS_ON`).

---

## Root Cause

1. In `src/cairo-ft-font.c` (`_cairo_ft_scaled_glyph_init_metrics()`):
   - Line 3251 loads the glyph at the target device scale with outline hinting (`use_em_size = FALSE`, `load_flags`).
   - Line 3291 then (`if (!hint_metrics)`) reloads the glyph at `use_em_size = TRUE` (`face->units_per_EM`, unhinted) and calls `_cairo_ft_scaled_glyph_get_metrics()` → `_cairo_scaled_glyph_set_metrics()`.
   - `_cairo_scaled_glyph_set_metrics()` derives **both** public `scaled_glyph->metrics` (which must remain linear/unhinted when `CAIRO_HINT_METRICS_OFF` is set) **and** the internal compositing bounding box `scaled_glyph->bbox` strictly from that unhinted EM-size load.
   - Later, `_cairo_ft_scaled_glyph_init_surface()` renders the glyph at `use_em_size = FALSE` (**with outline hinting enabled**). Because vertical/horizontal outline hinting snaps stems, crossbars, and cap-heights to pixel boundaries (frequently shifting edges outward by `0.5–1.0 px`), the rasterized surface extends outside `scaled_glyph->bbox`.

2. In `_render_glyph_outline()`, `FT_Render_Glyph()` with `FT_RENDER_MODE_LCD` / `FT_RENDER_MODE_LCD_V` and a FIR filter widens the rendered bitmap by 1 device pixel along the filter axis, which is never reflected in `scaled_glyph->bbox`.

---

## Self-Contained Reproducer

See [`test_ft_glyph_extent_clip.c`](test_ft_glyph_extent_clip.c) and [`synthetic_test_font.h`](synthetic_test_font.h) (embedded 1064-byte synthetic TrueType font loaded via `FT_New_Memory_Face`; zero external font files required; optional font paths may be passed on `argv`).

```bash
gcc -O2 -Wall -Wextra test_ft_glyph_extent_clip.c \
    $(pkg-config --cflags --libs cairo cairo-ft freetype2) -lm \
    -o test_ft_glyph_extent_clip
./test_ft_glyph_extent_clip
```

### Observed Output on Unmodified Upstream `master` (`2b02ee86bd15`) + Unmodified FreeType (`7f8530a61d46`)

```text
Cairo runtime version: 1.18.7
FreeType runtime version: 2.15.0

=== Suite: Embedded Synthetic TrueType Font (1064 bytes, 1000 UPM) ===
  GRAY NONE   HM_OFF: pos_clip=  0  pos_SOURCE=  0  neg_clip=  0  max_diff=  0  worst='?' (0.00%)
  GRAY SLIGHT HM_OFF: pos_clip=199  pos_SOURCE=199  neg_clip=199  max_diff=164  worst='-' (-44.05%)
  GRAY FULL   HM_OFF: pos_clip=206  pos_SOURCE=206  neg_clip=206  max_diff=128  worst='-' (-25.36%)
  GRAY SLIGHT HM_OFF overlapping translucent OVER (64 phases): fails=24 max_diff=64
  CAIRO_OPERATOR_SOURCE on opaque red BG semantics (8 phases): fails=0
  SUBPIXEL RGB LCD overlapping OVER outer-column (8 phases): fails=0 max_diff=0
  Public HINT_METRICS_OFF linearity (14 vs 28px): adv_err=0.00e+00 h_err=0.00e+00 PASS
```

With Inter Variable and Noto Sans Regular passed as optional arguments, total failures = **3,863** (including `SUBPIXEL RGB LCD overlapping OVER outer-column: fails=2 max_diff=24`).

---

## Proposed Fix (Split into Independently Reviewable Commits)

1. **[`0001-ft-Cover-hinted-outline-extents-in-scaled-glyph-bbox.patch`](0001-ft-Cover-hinted-outline-extents-in-scaled-glyph-bbox.patch)** (`src/cairo-ft-font.c`, +28 lines):
   - Record `FT_Outline_Get_CBox(&face->glyph->outline, &outline_cbox)` from the target-size outline **already loaded at line 3251** (zero additional `FT_Load_Glyph()` calls).
   - After `_cairo_scaled_glyph_set_metrics()` runs (preserving public `fs_metrics` and `scaled_glyph->metrics` bit-exact unchanged), union `outline_cbox` into `scaled_glyph->bbox`.
   - Independently resolves all **3,861** hinted-outline failures (`3,863 → 2`).
2. **[`0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch`](0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch)** (`src/cairo-ft-font.c`, +18 lines):
   - When `CAIRO_ANTIALIAS_SUBPIXEL` or `CAIRO_ANTIALIAS_BEST` uses a FIR LCD filter (`DEFAULT`, `FIR5`, or `FIR3`, excluding `NONE` and `INTRA_PIXEL`), expand `outline_cbox` by `±CAIRO_FIXED_ONE` along the filter axis before taking the union into `scaled_glyph->bbox`.
   - Independently resolves the remaining **2** LCD outer-column failures (`2 → 0`).
3. **[`0003-test-Add-FreeType-hinted-glyph-bbox-clipping-regress.patch`](0003-test-Add-FreeType-hinted-glyph-bbox-clipping-regress.patch)** (`test/ft-glyph-bbox-extents.c`, `test/meson.build`):
   - Native `CAIRO_TEST(ft_glyph_bbox_extents, ...)` using the embedded 1,064-byte synthetic TTF via `FT_New_Memory_Face` (zero external font files).
   - Fails cleanly on unmodified `master` (`ft-glyph-bbox-extents: FAIL`), passes cleanly after Commit 1 (`ft-glyph-bbox-extents: PASS`), alongside `glyph-subpixel-extents: PASS` and `ft-font-create-for-ft-face: PASS`.

### Verification After Applying the Patches

- Standalone suite (`test_ft_glyph_extent_clip`): **`TOTAL FAILURES: 0 (PASS)`** (down from `3,863`).
- Native `cairo-test-suite -f ft-glyph-bbox-extents glyph-subpixel-extents ft-font-create-for-ft-face` (`CAIRO_TEST_TARGET=image`): **3/3 PASS**.
- Public `cairo_scaled_font_glyph_extents()` invariance across 564 `(hint_style × hint_metrics × ASCII)` cases on `InterVariable.ttf`: checksum **`8677.476562500000` unpatched vs `8677.476562500000` patched** (`0.00e+00` delta); `HINT_METRICS_OFF` linearity (`14 vs 28 px`): `adv_err=0.00e+00, h_err=0.00e+00`.
- Internal `scaled_glyph->bbox` grows only when the hinted outline or FIR LCD filter actually exceeds the unhinted box (at most `1–2 px` on affected edges; no excessive temporary mask allocations).
