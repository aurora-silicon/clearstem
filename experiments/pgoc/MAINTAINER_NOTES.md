# Maintainer Discussion Notes: Experimental Optical Stem Compensation (PGOC & Hydraulic)

> **Status:** Experimental integration on Draft PR #15 (`experiment/pgoc-optical-compensation`).
> Shipping defaults are **not** changed; no toolkit/compositor patches are introduced; no external upstream submissions have been opened.

---

## 1. Architectural Goal

Provide a minimal, display-agnostic, foreground-agnostic, hinting-orthogonal optical stem compensation capability for outline rasterizers (**FreeType 2.15.0** and **Skrifa / Fontations**), exposing:

- **`pgoc`** — Anisotropic H/V stem-width measurement (opposite-direction segment pairing with hydraulic fallback), hairline protection for high-contrast serifs, and smooth interior-hole + inter-stroke clearance bounds.
- **`hydraulic`** — Simpler isotropic comparison model using hydraulic stem width $w_{\mathrm{hyd}} = 2|A|/P$ + clearance bounds (no H/V segment pairing).
- **Adjustable strength** (`0.0..=1.5` recommended UI range, `0.0..=2.0` hard bound), defaulting to **`off` (`0.0`)**.

`strength = 0.35` (`PGOC_WEAK_SRGB_CANDIDATE_STRENGTH`) is treated as a **promising experimentally selected operating point** for stock sRGB compositors—**not** a universally validated optimum, and not optimized solely for `Ink/GT = 1.0`.

---

## 2. FreeType 2.15.0 Integration Architecture

Patch: [`experiments/pgoc/patches/freetype2/0005-experimental-pgoc-optical-compensation.patch`](patches/freetype2/0005-experimental-pgoc-optical-compensation.patch)

### Minimal footprint (128 lines across existing files + 1 self-contained file)

| File | Diff | Responsibility |
|---|---|---|
| `include/freetype/internal/ftobjs.h` | `+44` | Neutral `FT_Optical_Compensation_Mode` / `FT_OptCompConfigRec` in `FT_LibraryRec`; per-face lazy `optcomp_scratch`; strike-cached `optcomp_grid_state` + `(x_ppem, y_ppem)` in `FT_Size_InternalRec` |
| `src/base/ftbase.c`, `src/base/ftbase.h` | `+6` | Unity-build inclusion of `ftoptcomp.c` (zero build-system changes) |
| `src/base/ftobjs.c` | `+30` | Default init (`OFF`) in `FT_New_Library`, free scratch in `destroy_face`, suppress driver/autofit double-darkening via `face->internal->no_stem_darkening` during load when active, call `ft_optcomp_apply_slot` post-transform / pre-render |
| `src/smooth/ftsmooth.c` | `+48/-3` | Minimal `FT_SERVICE_ID_PROPERTIES` exposing neutral `smooth:optical-compensation` and `smooth:optical-compensation-strength` via `FT_Property_Set`/`FT_Property_Get` and `FREETYPE_PROPERTIES` |
| `src/base/ftoptcomp.c` | new | Self-contained pure-C implementation (**zero `libm` dependency**, zero project-branded API names) |

### Key design invariants

1. **Zero ABI breakage / zero new exported symbols:** Configured exclusively through FreeType's standard `FT_Property_Set` / `FT_Property_Get` and `FREETYPE_PROPERTIES` (`smooth:optical-compensation=pgoc:0.35`, `smooth:optical-compensation=hydraulic:0.35`, `smooth:optical-compensation=off`).
2. **Format-agnostic & no double-darkening:** Running at the post-load / post-transform outline stage in `FT_Load_Glyph` covers TrueType, CFF, CFF2, Type 1, and autohinted glyphs uniformly. While active (and unless the face opted out via `FT_PARAM_TAG_STEM_DARKENING = FALSE`), `face->internal->no_stem_darkening` is temporarily set to `1` around driver/autofit loading and restored unconditionally on both success and `Exit` paths—suppressing CFF/Type 1/autofitter double-darkening without touching driver internals.
3. **Hinting-orthogonal:** Applies identically after `FT_LOAD_NO_HINTING` or `FT_LOAD_TARGET_LIGHT` (no forced continuous Y-alignment).
4. **1× foreground-agnostic cache semantics:** Produces bit-exact identical coverage bitmaps regardless of foreground/background colors; no compositor or toolkit glyph-atlas expansion.
5. **Glyph-slot ownership & metrics safety:**
   - Skips non-outline slots, color faces (`FT_HAS_COLOR`), monochrome (`FT_LOAD_MONOCHROME` / `FT_RENDER_MODE_MONO`), unscaled (`FT_LOAD_NO_SCALE`), `FT_LOAD_NO_RECURSE`, `FT_LOAD_BITMAP_METRICS_ONLY`, zero-ppem, and per-face opted-out faces.
   - Non-reentrant strike-level pixel-grid detection runs once per `(x_ppem, y_ppem)` using a temporary `FT_New_GlyphSlot` / `FT_Done_GlyphSlot` so the caller's `face->glyph` is never clobbered.
   - `FT_Outline_EmboldenXY` validates orientation before modifying points; checking its return code guarantees zero half-mutated outline state on error.
   - Untransformed `slot->metrics` (`horiBearingX`, `horiBearingY`, `width`, `height`) are updated via post-embolden `cbox` deltas while `horiAdvance`, `vertAdvance`, `advance`, `linearHoriAdvance`, and `linearVertAdvance` remain strictly invariant.

---

## 3. Skrifa (Fontations) Integration Architecture

Module: [`rust/clearstem/src/pgoc.rs`](../../rust/clearstem/src/pgoc.rs) (`#![forbid(unsafe_code)]`)

- Mirrors the FreeType math, constants, 1/64 px quantization, and hardening invariants directly in pure Rust.
- `PgocPen<'a, P: OutlinePen>` wraps any `skrifa::outline::OutlinePen` (e.g., `kurbo::BezPath`, `vello`, `tiny-skia`) with a caller-reusable `PgocScratch` (zero steady-state allocations) and works identically with `DrawSettings::unhinted(...)` and `DrawSettings::hinted(...)`.
- `detect_face_pixel_grid(&FontRef, ppem, coords, &mut PgocScratch)` mirrors FreeType's strike-level pixel-grid detector for caller strike caches.
- Shipping `Mode::Stock`, `Mode::CoreText`, `DarkeningParams`, and `EmboldenPen` are untouched.

---

## 4. Hardening Summary (C11, FreeType 2.15.0, and Rust/Skrifa)

| Failure mode | Behavior |
|---|---|
| Invalid params (`NaN`, `Inf`, negative, out-of-range `mode`/`strength`/`w0`/`delta_max`/`w_min`/`rho_thin`/`beta_clear`) | Rejected with error (`PGOC_ERR_INVALID_PARAM` / `FT_Err_Invalid_Argument` / `PgocError::InvalidParam`); existing state untouched |
| Extreme coordinates (`> ~8M px`) or malformed contour arrays | Rejected cleanly (`PGOC_ERR_INVALID_OUTLINE` / safe skip in FT / `PgocError::InvalidOutline`); outline untouched |
| Degenerate / zero-area / collinear / empty outlines | Safe no-op (`bypassed = 1`, `dx = dy = 0`); outline untouched |
| Scratch point overflow (`> 4096` flattened pts) or contour overflow (`> 256` contours) | Explicit `scratch_overflow = 1` safe no-op (never computes partial geometry with truncated holes); outline bit-exact untouched |
| Scratch H/V segment table overflow (`> 128` V or H segments, while all contours/area/clearance fit) | Explicit `fallback_hydraulic = 1`: gracefully uses exact `w_hyd` + exact `c_eff` clearance cap |
| FreeType `FT_Outline_Decompose` / `FT_Outline_EmboldenXY` error | Error checked and propagated; `FT_Outline_Translate` skipped; no half-mutated outline |

Verified by:
- C hardening suite: `experiments/pgoc/tests/test_pgoc_hardening.c` (48 assertions, `-Wall -Wextra -Werror`)
- Live patched `libfreetype.so.6` suite: `experiments/pgoc/tests/test_ft_patch.c` (40 assertions; bit-exact parity `ref_ink = 6391 == ft_pgoc_ink = 6391` against standalone `pgoc_geom.c`)
- Rust/Skrifa suite: `cargo test --all-features` and `cargo test --no-default-features` (`RUSTFLAGS="-D warnings"`, 11/11 tests passing)

---

## 5. Real Application Evaluation (Pango + Cairo) vs. Shipping `coretext`

Rendered via actual Pango 1.58.2 + Cairo 1.18.6 (`experiments/pgoc/src/app_eval_pango.c`), linking our patched `libfreetype.so.6` with **unmodified stock sRGB Cairo** (`CLEARSTEM_CAIRO_GAMMA=0`, zero toolkit patches) against shipping `coretext` (`0004` + `SkMaskGamma(1.8, 0.25)`):

| Configuration | Light Panel Ink Proxy | Dark Panel Ink Proxy | Dark / Light Ratio | Visual Assessment |
|---|---:|---:|---:|---|
| 1. Stock Linux (sRGB) | `17136.7` | `16619.2` | `0.970` | Clean & faithful, slightly airy at 10.5–14px |
| 2. Shipping `coretext` | `22580.7` (`+31.8%`) | `18982.5` (`+14.2%`) | `0.841` | Noticeably heavier on light theme; shifts Inter 400 toward Medium, thickens Liberation Serif hairlines, muddies dense CJK (`鬱憂警響驚`), strong Light/Dark asymmetry |
| 3. **PGOC `0.35` + stock sRGB** | `18039.3` (`+5.3%`) | `17463.7` (`+5.1%`) | `0.968` | Subtle, tasteful optical solidity; preserves Inter 100/300/400/700 weight separation, Liberation Serif hairlines, crisp dense CJK, and near-identical Light/Dark balance |
| 4. PGOC `0.50` + stock sRGB | `18472.3` (`+7.8%`) | `17865.8` (`+7.5%`) | `0.967` | Richer optical presence for users preferring slightly firmer strokes, still far cleaner than `coretext` on serifs & CJK |
| 5. Hydraulic `0.35` + stock sRGB | `18100.3` (`+5.6%`) | `17520.4` (`+5.4%`) | `0.968` | Nearly identical to PGOC on sans/mono; marginally heavier on serif hairlines |

Hinting orthogonality in Pango + Cairo (`hintslight` via isolated Fontconfig):
- `Stock + hintslight`: `17603.6` → `PGOC 0.35 + hintslight`: `18528.5` (`+5.25%`, matching `hintnone`'s `+5.27%`).

Comparison sheets saved in `experiments/pgoc/results/app_eval/`:
- `light_5way_pango_cairo.png`, `dark_5way_pango_cairo.png`, `hinting_orthogonality_pango_cairo.png`, `light_zoom2x_crops.png`, `dark_zoom2x_crops.png`.

---

## 6. Where Genuinely Linear-Light Compositing Requires a Different Response

Sweep (`experiments/pgoc/src/linear_vs_srgb_sweep.c`, 4 typefaces × 6 sizes `10–24 ppem` × 12 glyphs, perceived CIE `L*` ink vs. uncompensated outline coverage GT):

| Blend Space | PGOC Strength | BoW / GT | WoB / GT | WoB / BoW | 10–16 BoW | 10–16 WoB | 20–24 Avg | Mean `dx` (px) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **sRGB** | `0.00` | `0.969` | `1.028` | `1.060` | `0.964` | `1.032` | `1.000` | `0.0000` |
| **sRGB** | `0.20` | `0.994` | `1.052` | `1.059` | `0.993` | `1.061` | `1.014` | `0.0302` |
| **sRGB** | **`0.35`** | **`1.016`** | **`1.074`** | **`1.057`** | **`1.022`** | **`1.090`** | **`1.023`** | **`0.0573`** |
| **sRGB** | `0.50` | `1.038` | `1.096` | `1.056` | `1.047` | `1.116` | `1.037` | `0.0843` |
| **sRGB** | `1.00` | `1.107` | `1.165` | `1.053` | `1.131` | `1.199` | `1.078` | `0.1650` |
| **Linear (IEC)** | `0.00` | **`0.653`** | **`1.378`** | **`2.110`** | `0.604` | `1.439` | `1.003` | `0.0000` |
| **Linear (IEC)** | `0.35` | `0.693` | `1.433` | `2.066` | `0.653` | `1.507` | `1.028` | `0.0573` |
| **Linear (IEC)** | `1.00` | `0.776` | `1.533` | `1.976` | `0.750` | `1.627` | `1.086` | `0.1650` |
| **Linear (IEC)** | `1.50` | `0.836` | `1.604` | `1.917` | `0.822` | `1.712` | `1.126` | `0.2432` |

### Takeaway for upstream maintainers

- **sRGB / encoded-space stacks (Cairo, GTK, Qt, Skia sRGB):** sRGB's `~2.2` curve already sits close to CIE `L*` perceptual linearity (`WoB/BoW = 1.06×`). A weak, foreground-agnostic outline compensation (`~0.25–0.50`, experimental candidate `0.35`) gives clean optical stability with `1×` glyph caching and **zero** compositor changes.
- **Genuinely linear-light compositors (Vello, linear `wgpu`/HDR render targets, Skia linear FBOs):** Linear-light alpha blending creates an inherent **`2.11×` WoB/BoW perceptual asymmetry** (`BoW/GT = 0.653`, `WoB/GT = 1.378` at `strength = 0`). Increasing foreground-agnostic outline expansion alone **cannot** fix both polarities: raising strength to `1.50` lifts BoW to `0.836` while inflating WoB to `1.604` (`1.712` at `10–16 ppem`).
- Therefore, genuinely linear-light renderers require a **different, polarity-aware optical compensation response** (e.g., foreground-luminance-conditioned compensation—stronger positive stem compensation for dark-on-light foregrounds and near-zero or mild thinning for light-on-dark foregrounds—or compositor-side perceptual coverage remapping), **not** `C2_TRUE` background readback in production compositors and **not** applying the sRGB scalar globally in linear light.

---

## 7. Open Questions for Upstream Discussion

1. **PGOC vs. Hydraulic complexity trade-off:** Hydraulic (`2|A|/P` + clearance cap) eliminates H/V segment pairing (`~120` fewer lines) and performs within `~0.3%` ink of PGOC on sans/mono, while PGOC adds measurable hairline protection on high-contrast serifs. Is the anisotropic hairline safeguard worth the extra complexity upstream?
2. **Module ownership in FreeType:** Should a format-agnostic optical compensation property live on `smooth` (as prototyped here for zero new symbols), on a dedicated library-level API (`FT_Library_SetOpticalCompensation`), or via `FT_DRIVER` properties?
3. **User strength preference across stacks:** Weak `0.35` preserves typeface weight faithfully on sRGB, whereas users migrating from `coretext` / macOS smoothing may prefer `0.50–0.75`. Exposing a single continuous strength control (`0.0..1.5`) cleanly separates algorithm design from taste.
