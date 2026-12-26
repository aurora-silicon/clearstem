# Upstream Cairo Glyph Extent Clipping — Verification & Patch Package

This directory contains the clean upstream verification against **Cairo `master` (`2b02ee86bd1595c1a354ec676324f7a323189fd3`, `1.18.7`)** and **unmodified upstream FreeType (`7f8530a61d4619cccd20009ad41bcd578703d71f`, `2.15.0`)**.

> **Status:** Ready for upstream review/submission; **not yet submitted to GitLab.**

## Important Discovery: Two Separate Cairo Bugs

Verifying against Cairo's latest `master` branch revealed two distinct extent-clipping bugs:

| # | Defect | Cairo `1.18.6` (distros) | Cairo `master` (`2b02ee86bd15`) | Upstream Action |
|---|---|---|---|---|
| **1** | Unhinted subpixel positioning (`_cairo_lround` in `cairo-scaled-font.c` vs quarter-pixel `POSITION`/`PHASE` in image/Xlib compositors) | **Reproduces** (`-7.38%` Inter, `-4.01%` Noto) | **Already fixed** by commit `2dc173f046b5` (Behdad Esfahbod, 2026-11-01, fixes `cairo#990`, supersedes `!684`) | **Do NOT file a duplicate**; track 1.18.x / 1.20 release |
| **2** | `cairo-ft`: `CAIRO_HINT_METRICS_OFF` + outline hinting (`SLIGHT`/`MEDIUM`/`FULL`) computes `scaled_glyph->bbox` from unhinted EM-size metrics while rendering hinted target-size outlines; FIR LCD filter padding is also omitted from `scaled_glyph->bbox` | **Reproduces** | **Still reproduces on `master`** (`3,863` failures; up to **`-44.05%`** on synthetic TTF `'-'`, **`-45.86%`** on Noto `'-'`, **`-16.69%`** on Inter `'T'`, plus outer LCD column clipping on overlapping `OVER`) | **Submit independently** via [`ISSUE_DRAFT.md`](ISSUE_DRAFT.md) + 3 split commits (`0001`..`0003`) |

## Contents

- [`MR_DRAFT.md`](MR_DRAFT.md) — Ready-to-paste upstream GitLab Merge Request description for `gitlab.freedesktop.org/cairo/cairo`.
- [`CODE_REVIEW.md`](CODE_REVIEW.md) — Final line-by-line code review covering memory ownership, error handling, `FT_Outline_Get_BBox` refinement, ASan/LSan/UBSan verification, and `image`/`xlib` regression runs.
- [`ISSUE_DRAFT.md`](ISSUE_DRAFT.md) — Clean, standalone upstream GitLab issue report (purely focused on the Cairo/FreeType correctness defect; explicitly references `#990`).
- [`0001-ft-Cover-target-size-outline-bbox-in-scaled-glyph-bb.patch`](0001-ft-Cover-target-size-outline-bbox-in-scaled-glyph-bb.patch) — Commit 1 (`+30` lines in `src/cairo-ft-font.c`): union tight target-size `FT_Outline_Get_BBox()` into `scaled_glyph->bbox` (resolves `3,861/3,863` failures).
- [`0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch`](0002-ft-Include-FIR-LCD-filter-padding-in-scaled-glyph-bb.patch) — Commit 2 (`+21` lines in `src/cairo-ft-font.c`): include `±1 px` FIR LCD filter padding in `scaled_glyph->bbox` (resolves final `2/3,863` failures).
- [`0003-test-Add-FreeType-hinted-and-LCD-glyph-bbox-regressi.patch`](0003-test-Add-FreeType-hinted-and-LCD-glyph-bbox-regressi.patch) — Commit 3: native `CAIRO_TEST(ft_glyph_bbox_extents, ...)` in `test/ft-glyph-bbox-extents.c` + `test/meson.build` covering both hinted `HINT_METRICS_OFF` and `SUBPIXEL` FIR LCD padding, with `cairo_font_face_set_user_data()` lifetime management (verified on `image`, `xlib`, and `ASan+LSan+UBSan`).
- [`test_ft_glyph_extent_clip.c`](test_ft_glyph_extent_clip.c) — Standalone C reproducer & regression suite covering positive/negative coordinates, X/Y fractional phases, non-rectangular clip, `CAIRO_OPERATOR_SOURCE` (empty & opaque red background semantics), overlapping translucent `CAIRO_OPERATOR_OVER`, `CAIRO_ANTIALIAS_SUBPIXEL` outer LCD column preservation, and public `HINT_METRICS_OFF` linearity.
- [`synthetic_test_font.h`](synthetic_test_font.h) — Embedded 1,064-byte deterministic synthetic TrueType font (`1000 UPM`, `capHeight=730`, `xHeight=530`, glyphs `H, O, T, I, -, o, x`) loaded via `FT_New_Memory_Face` with zero external font dependencies.

## Verification Summary (Unmodified Upstream Cairo `master` + Unmodified Upstream FreeType)

| Test Suite | Unmodified `master` (`2b02ee86bd15`) | Patched `master` |
|---|---|---|
| Embedded Synthetic TTF (`GRAY SLIGHT/FULL HM_OFF`, pos/neg XY, clip/`SOURCE`/overlap `OVER`) | **1,239 failures** (worst `'-'` **`-44.05%`**) | **0 failures** |
| Inter Variable `14 px` (`GRAY SLIGHT/FULL HM_OFF` + `SUBPIXEL` overlap `OVER`) | **1,607 failures** (worst `'I'` **`-21.31%`**, `'T'` **`-16.69%`**, LCD `max_diff=24`) | **0 failures** |
| Noto Sans Regular `14 px` (`GRAY SLIGHT/FULL HM_OFF`) | **1,017 failures** (worst `'-'` **`-45.86%`**) | **0 failures** |
| `CAIRO_OPERATOR_SOURCE` on opaque red BG semantics | 0 failures | **0 failures** |
| Public `cairo_scaled_font_glyph_extents()` linearity (`14 vs 28 px`) | `0.00e+00` | **`0.00e+00`** |
| **Total** | **3,863 failures** | **0 failures (PASS)** |
