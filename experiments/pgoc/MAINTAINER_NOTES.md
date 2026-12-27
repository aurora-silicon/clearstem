# Maintainer & Desktop Evaluation Notes: Experimental Optical Smoothing (PGOC & Auto-Smooth)

> **Status:** Experimental integration on Draft PR #15 (`experiment/pgoc-optical-compensation`).
> Shipping defaults (`coretext`) are **not** changed; all existing presets are preserved; no toolkit/compositor patches are introduced in this PR; no external upstream submissions have been opened.

---

## 1. Product Philosophy & Automatic Smoothing Direction

Font smoothing should work as a single coherent **ON/OFF** feature that users simply enable and enjoy—automatically deriving the appropriate intervention from measurable glyph-geometry and rasterization properties rather than forcing users to pick between algorithms, display presets, gamma curves, or strength numbers (`0.35`, `0.60`, etc.). Optional continuous strength adjustment remains available for advanced evaluation, without making customization compensate for an inadequate automatic default.

### Native 1× Typography Evaluation (24-Face Unseen Corpus + Visual Inspection)

Evaluated across the 24-face unseen corpus (`experiments/pgoc/results/unseen_audit_manifest.tsv`, 10–24 ppem) AND visually inspected at **native 1× viewing sizes** (`experiments/pgoc/results/snapshots/native1x_light_dark_columns.png`, `native1x_preservation_stress.png`) covering UI/prose (Inter 12/14/20px), high-contrast CFF serif (Source Serif 4 14px), monospace code (JetBrains Mono 12px), Thin 100→Black 900 weight ladder, dense CJK (`鬱鑿響鷹`), colored text, and transparent-FBO compositing:

| Candidate | BoW/GT | WoB/GT | WoB/BoW | PhCV% (10–16) | Geom% | OptBr% | Dx 12–16 | Dx 20–24 | Compositor |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| Stock Linux (sRGB) | `0.967` | `1.028` | `1.062` | `0.29%` (`0.32%`) | `0.00%` | `10.22%` | `0.000` | `0.000` | Stock sRGB |
| TRUE `coretext` v2 (`0004` + `SkMask 1.8/0.25`) | `0.964` | `1.499` | `1.555` | `1.16%` (`1.30%`) | `1.15%` | `33.46%` | `0.215` | `0.122` | 1D `SkMask` LUT |
| macOS PR #13 (Ref Fit + sRGB) | `1.130` | `1.455` | `1.288` | `0.27%` (`0.31%`) | `0.77%` | `2.17%` | `0.157` | `0.263` | Stock sRGB (5× cache) |
| PGOC `0.35` + stock sRGB | `1.008` | `1.069` | `1.060` | `0.28%` (`0.32%`) | `0.38%` | `4.73%` | `0.055` | `0.046` | Stock sRGB |
| PGOC `0.60` + stock sRGB | `1.037` | `1.098` | `1.059` | `0.28%` (`0.31%`) | `0.51%` | `4.34%` | `0.094` | `0.079` | Stock sRGB |
| PGOC `1.00` + stock sRGB | `1.091` | `1.153` | `1.057` | `0.27%` (`0.30%`) | `1.15%` | `3.19%` | `0.157` | `0.133` | Stock sRGB |
| **`pgoc-auto` (Auto-Smooth, stock sRGB)** | **`1.060`** | **`1.122`** | **`1.058`** | **`0.28%` (`0.31%`)** | **`0.51%`** | **`3.96%`** | **`0.121`** | **`0.103`** | **Stock sRGB (0 toolkit patches)** |
| *Research: `Auto-Smooth+` (+ 1D BalLUT 1.32/0.88)* | `1.033` | `1.083` | `1.048` | `0.41%` (`0.45%`) | `1.02%` | `8.17%` | `0.149` | `0.130` | 1D fg-luma LUT (`0.00 ΔE` FBO) |

### Candid Aesthetic vs. Objective Preservation Trade-Offs

1. **Why `PGOC 0.35 + sRGB` is visually too timid as an automatic default:** At native 1× viewing size, `0.35` (`Dx12-16 = 0.055 px`) is barely distinguishable from Stock Linux on light backgrounds—it hits `BoW/GT = 1.008` numerically, yet leaves 12px UI, 14px Source Serif 4, and 12px monospace looking frail and under-inked compared to `coretext`.
2. **Why `coretext` v2 looks compelling on Light mode yet fails on Dark mode & thin counters:** `coretext` combines strong stem emboldening (`0.215 px`) with `SkMaskGamma(1.8, 0.25)`, which trims outer BoW halos for a crisp, velvety light-mode look—but causes severe **dark-mode bloom (`WoB/GT = 1.499`, `WoB/BoW = 1.555`)**, 4× worse subpixel phase shimmer (`1.16%`), and `33.46%` optical counter breakage.
3. **Why `pgoc-auto` (`w0 = 2.10 px, delta_max = 0.105 px`, stock sRGB) is our best zero-toolkit-patch automatic mode:** Visually delivers noticeable optical solidity, smooth 20–32 ppem Retina continuity (`w0 = 2.10`), crisp serif hairlines, open dense CJK (`鬱鑿響鷹`), clear `100→900` weight separation, and near-identical Light/Dark weight (`WoB/BoW = 1.058`), while beating Stock Linux by 2.6× on optical counter breaks (`3.96%` vs `10.22%`) and requiring **zero** toolkit patches.
4. **Why a polarity-balanced 1D `BalLUT` (`Auto-Smooth+`) remains worth future toolkit evaluation:** Pairing `Auto-PGOC` (`d = 0.135, w0 = 2.10`) with a compositor-safe 1D foreground-luma LUT (`g = 1.32, c = 0.25` on dark ink → `g = 0.88, c = 0.00` on light ink; `1×` glyph cache, `0.0000 ΔE` transparent-FBO drift, zero destination readback) captures CoreText's crisp light-mode edge polish with **the tightest Light/Dark balance (`WoB/BoW = 1.048`)** and zero dark-mode bloom—at the modest cost of `+0.13%` phase CV, `+4.2%` optical counter break (still better than stock), and toolkit LUT plumbing. It is kept out of production toolkits in this PR.

---

## 2. FreeType 2.15.0 Integration & Hardening Fixes

Patch: [`experiments/pgoc/patches/freetype2/0005-experimental-pgoc-optical-compensation.patch`](patches/freetype2/0005-experimental-pgoc-optical-compensation.patch)

### Source-review findings resolved

1. **Exact outline & pixel parity (`test_ft_patch.c`, 1,301 assertions):** Replaced bitmap-sum assertions with **exact vertex-by-vertex outline** (`n_points`, `n_contours`, `contours[]`, `tags[]`, `points[k].x/y`) AND **exact pixel-by-pixel `memcmp` bitmap** equality against standalone `pgoc_geom.c` across TrueType (`InterVariable`, `JetBrainsMono`), CFF (`SourceSerif4`), Variable (`wght=400`), and CJK (`NotoSansCJK`) for `auto`, `pgoc:0.20`, `pgoc:0.35`, `pgoc:0.60`, `pgoc:1.00`, and `hydraulic:0.50`.
2. **Bit-exact OFF regression check vs. pristine upstream FreeType 2.15.0:** Verified identical FNV-1a digest (`glyphs=156, hash=4f72fb7b927da3b4`) across outlines, bitmaps, horizontal & vertical metrics, and transformed loads between pristine upstream FreeType 2.15.0 and patched FreeType (`optcomp=off`).
3. **Hardened strike-cache invalidation (`FT_Size_InternalRec`):** Cache key now tracks `optcomp_grid_x_scale` (16.16), `optcomp_grid_y_scale` (16.16), `optcomp_grid_has_matrix`, full 2×2 `optcomp_grid_matrix`, and `optcomp_grid_var_hash` (FNV-1a of `FT_Service_MultiMasters::get_mm_blend` normalized coordinates). Strike probing uses exact `FT_MulFix(x, x_scale)` / `FT_MulFix(y, y_scale)` + `FT_Vector_Transform`. Verified invalidation across fractional sizes (`13.25` vs `13.75`), nonuniform scales (`14×14` vs `14×20`), active transforms, and variable `wght` changes (`200` vs `800`).
4. **Vertical & transformed glyph metrics:** Untransformed glyphs update `horiBearingX/Y`, `width`, `height`, AND `vertBearingX/Y` (`FT_HAS_VERTICAL` / `vertAdvance != 0`) while keeping `horiAdvance`, `vertAdvance`, `advance`, and `linear*Advance` strictly invariant. Transformed glyphs preserve untransformed `slot->metrics` (per FreeType's `FT_Load_Glyph` contract) and transformed `slot->advance` while compensating the transformed outline/bitmap cleanly.
5. **Cache compatibility:** Verified bit-for-bit equality through FreeType `FTC_Manager` / `FTC_ImageCache` AND foreground-agnostic Cairo scaled-font glyph caching.
6. **Arch `0001..0004` + `0005` coexistence:** Verified clean patch application, zero-warning build, and 1,301/1,301 runtime parity assertions on a combined `0004+0005` FreeType 2.15.0 library.

### Measured Memory & Performance Overhead (`bench_ft_pgoc.c`, 4 fonts: TT/CFF/Mono/CJK @ 14 ppem)

- **Per-face persistent scratch (`sizeof(FT_OptCompScratchRec)`):** **`0 bytes`** when disabled (`optcomp_scratch == NULL`); **`38,932 bytes` (~38.0 KB)** per active `FT_Face` when enabled (`float` flattened points/segments + transient strike-probe buffers freed immediately after probe).
- **Full `FT_Load_Glyph` + `FT_Render_Glyph` (13,200 uncached glyph loads):**

| Build / Mode | µs / glyph | kGlyphs / s | Delta vs. Upstream |
|---|---:|---:|---:|
| Pristine Upstream 2.15.0 | `1.94 µs` | `514.4` | baseline |
| Patched (`optcomp=off`) | `2.08 µs` | `479.6` | `+0.14 µs` (noise; bit-exact output) |
| Patched (`hydraulic:0.35`) | `4.08 µs` | `244.9` | `+2.14 µs` on cache miss |
| Patched (`pgoc:0.35`) | `4.87 µs` | `205.3` | `+2.93 µs` on cache miss |
| Patched (`auto`) | `5.19 µs` | `192.8` | `+3.25 µs` on cache miss |

*Known geometric nuance noted for maintainers:* On single-contour variable-font ribbons (e.g., `InterVariable.ttf` `'e'`, which has `n_contours=1`), interior hole clearance is absent (`c_eff=100`) and tiny vertical terminal notches can produce a smaller `w_x` than `w_hyd` at display sizes (`48 ppem`, yielding `0.14 px` on a `3.6 px` stem, `< 4%`). Ordinary multi-contour stemmed glyphs (`'H'`, `'n'`, CFF, static TTF) taper strictly with size.

---

## 3. Skrifa (Fontations) Reusable Storage Refactor (`rust/clearstem/src/pgoc.rs`)

- `PgocScratch` now owns genuinely reusable flat input/output/embolden buffers (`in_cmds`, `in_contours`, `out_cmds`, `emb_pts`, `emb_pt_ranges`, `emb_shifted`) alongside its analysis buffers.
- `PgocPen<'a, P: OutlinePen>`, `detect_face_pixel_grid`, and `compensate_in_scratch` execute with **0 steady-state heap allocations per glyph**, proved directly by a thread-local counting `#[global_allocator]` test (`pgoc_pen_zero_steady_state_allocations`) across repeated TTF and CFF draws.
- Added `PgocParams::auto()` and `PgocParams::auto_scaled(scale)` matching FreeType `smooth:optical-compensation=auto`.
- Convenience function `compensate_contours` is accurately documented as allocating its returned `Vec<Vec<ContourCmd>>`.
- `RUSTFLAGS="-D warnings" cargo test --all-features` (12/12) and `--no-default-features` (6/6) pass cleanly.

---

## 4. Practical Desktop Evaluation: Install, Switch Modes & Clean Rollback

> **Note:** On Arch Linux, `experiments/pgoc/arch/freetype2-clearstem-pgoc/PKGBUILD` layers `0005` (default OFF) cleanly on top of shipping `0001..0004`, so **all shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) remain 100% functional** even while the experimental package is installed.

### A. Install experimental FreeType + CLI (opt-in)

```bash
# 1. Build and install experimental FreeType 2.15.0 (0001..0004 + 0005, default OFF)
cd experiments/pgoc/arch/freetype2-clearstem-pgoc
makepkg -si

# 2. Install or run the updated clearstem CLI from this branch
sudo install -Dm755 bin/clearstem /usr/local/bin/clearstem
```

### B. Switch between automatic mode, fixed strengths, and custom values

All experimental PGOC / Hydraulic commands automatically configure **stock compositor behavior** and explicitly zero **all** legacy Clearstem / `cairo-macos` / `gtk4` / `freetype` gamma and stem-darkening variables (`CLEARSTEM_MODE=stock`, `CLEARSTEM_CAIRO_GAMMA=0`, `CLEARSTEM_GTK_GAMMA=0`, `CAIRO_MACOS_GAMMA=0`, `CLEARSTEM_FT_GAMMA=1.0`, `FREETYPE_MACOS_GAMMA=1.0`, `CLEARSTEM_DARKEN=0`, `FREETYPE_MACOS_DARKEN=0`), verified bit-exact against host `libcairo` in Pango+Cairo:

```bash
clearstem preset pgoc-auto     # Automatic ON mode (w0=2.10, d=0.105, stock sRGB)
clearstem preset pgoc-0.20     # Subtle PGOC (strength 0.20)
clearstem preset pgoc-0.35     # Light/balanced PGOC (strength 0.35)
clearstem preset pgoc-0.60     # Medium PGOC (strength 0.60)
clearstem preset pgoc-1.00     # Full PGOC (strength 1.00)

# Continuous custom strength (any float in 0.0..2.0) or hydraulic comparison:
clearstem pgoc 0.45
clearstem pgoc auto:0.85
clearstem hydraulic 0.35

# Inspect active state:
clearstem status
```

Restart open apps (or open a new window) to observe changes; note that live Pango+Cairo verification confirms monotonic Light/Dark scaling (`+2.7%` at `0.20`, `+5.2%` at `0.35`, `+8.2%` at `0.60`, `+10.9%` at `pgoc-auto`, `+15.2%` at `1.00`) with zero legacy gamma leakage (`cmp` bit-exact against isolated clean environment).

### C. Clean Rollback to Shipping `coretext`

```bash
# 1. Restore shipping coretext runtime configuration immediately:
clearstem preset coretext

# 2. (Optional) Revert FreeType package to standard freetype2-clearstem or Arch stock:
cd arch/freetype2-clearstem && makepkg -si
# — or to revert to Arch upstream FreeType:
# sudo pacman -S freetype2
```

---

## 5. Linear-Light Compositing (Kept as Separate Research Problem)

As documented in `experiments/pgoc/src/linear_vs_srgb_sweep.c`, genuinely linear-light compositors (`GL_FRAMEBUFFER_SRGB` / linear Vello / HDR targets) exhibit a `2.11×` WoB/BoW perceptual asymmetry at `strength = 0` (`BoW/GT = 0.653`, `WoB/GT = 1.378`). Foreground-agnostic geometry compensation alone cannot solve both polarities in linear light and is explicitly kept separate from this sRGB/desktop evaluation work; no `C2_TRUE` destination readback or hardware-specific policy is introduced.
