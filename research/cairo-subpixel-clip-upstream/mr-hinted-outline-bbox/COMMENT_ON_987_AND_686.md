# Draft Comment for Upstream Cairo `#987` / `!686`

> Post this on [Issue #987](https://gitlab.freedesktop.org/cairo/cairo/-/work_items/987) or [Draft MR !686](https://gitlab.freedesktop.org/cairo/cairo/-/merge_requests/686) before opening a separate MR, so maintainers can choose between changing public ink metrics (`!686`) vs. widening only internal `scaled_glyph->bbox`.

---

Hi — I ran into the same `HINT_METRICS_OFF` + hinted-outline clipping bug independently and wanted to share a quick data point before opening anything competing with `!686`.

If changing public ink metrics across the 24 existing tests in `!686` turns out to be undesirable (or if keeping `cairo_scaled_font_glyph_extents()` strictly linear when `CAIRO_HINT_METRICS_OFF` is preferred), there is a smaller alternative that avoids all reference-image churn:

- Capture `FT_Outline_Get_BBox()` from the target-size outline already loaded in `_cairo_ft_scaled_glyph_init_metrics()` (no extra `FT_Load_Glyph()` call; optionally gated to `!hint_metrics || (synth_flags & CAIRO_FT_SYNTHESIZE_OBLIQUE)`).
- Union that tight device-space bbox into internal `scaled_glyph->bbox` only, right after `_cairo_scaled_glyph_set_metrics()`.

That fixes the masked clipping (tested across `HINT_STYLE_SLIGHT`/`FULL` + `HINT_METRICS_OFF` on `image` and `xlib`, including synthetic oblique outlines) while keeping public glyph extents linear and leaving existing test-suite outputs unchanged.

Happy to open an MR with that approach + a self-contained `FT_New_Memory_Face` regression test if you'd prefer keeping public extents unchanged, or defer to `!686` if updating the public ink-metric semantics is the direction you want to go.
