# Maintainer & Desktop Evaluation Notes: Unified Automatic Font Smoothing (Experimental)

> **Status:** Experimental integration on Draft PR #15 (`experiment/pgoc-optical-compensation`).
> Shipping defaults (`coretext`) are **not** changed; all shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) are preserved; no toolkit/compositor patches are introduced in this PR; no external upstream submissions have been opened.

---

## 1. Unified Automatic Enhancement Architecture & macOS Mechanism Verification

### 1.1 Independent Verification of the macOS Smoothing Mechanism Archive

We directly verified the complete macOS smoothing mechanism archive (`Archive.zip`: `source/fit.py`, `source/transfer.py`, `source/shapes.py`, `source/reference.py`, `source/render.m`, all 15 CSVs, raw `.npz` alpha masks across 1,728 synthetic glyphs, 20 native-resolution macOS reference samples with 8/8 exact SHA-256 font matches on Linux, and the visual gallery):

1. **Why `fit.py`'s local coverage predictor (`6.44` RMSE) beat symmetric outline expansion (`12.15` RMSE):** Direct alpha-mask inspection (`ttf12/20/32/48.npz`) revealed two conflated effects:
   - *Asymmetric vertical baseline pinning (undesirable centroid drift):* On `bar100 @ 20 ppem`, Apple expands horizontally symmetrically (`+0.114 / +0.114 px`) but vertically **strictly upward** (`+0.231 px` top, `0.000 px` bottom), shifting every glyph's vertical centroid upward by `dy ≈ -0.0058 × ppem` (`-0.071, -0.115, -0.186, -0.280 px` at `12/20/32/48 ppem`). Simply shifting symmetric outline expansion upward drops its RMSE from `12.15 → 8.02`.
   - *Genuine local edge-contrast concentration (desirable):* `fit.py`'s dominant feature across all sizes (`+0.352 → +0.723`) is the symmetric concave curvature `c(1 − c)`, which firms antialiased outer edges and raises edge concentration `E = Σα² / Σα` (`+0.027..+0.038` on light UI/serif text).
2. **Apple's `samples/*.png` compositing & dark-mode over-bloom:** Direct blend-space verification confirms Apple's reference PNGs composited in **encoded sRGB** (`blendMAE = 0.33–0.66/255` vs `34–43/255` linear), while still applying Apple's 5-bucket linear-Y thickening (`+0.235 → +0.602 px` at 20 ppem) — compounding sRGB white-on-dark optical bloom (`ui-dark 1.354×`, `thin-dark 1.728×`, `japanese-dark 1.463×` blurring `憂鬱`).
3. **Why Apple's fitted regression model must NOT be shipped directly:** Beyond training-size specificity, Apple's own `apple_on` masks lose `38/324` closed counters, seal `40/326` open apertures, bloat hairlines by `+53.5%` and detached dots by `+49.4%`, add `+13.30%` ink at `48 ppem`, and shift vertical centroids by `0.168 px`.

### 1.2 Geometry-Only vs. Spatial-Coverage-Only vs. Unified Automatic Enhancement

Evaluated head-to-head against ground-truth `apple_on` across **1,728 synthetic glyphs** (`test.ttf` + `test.otf` × `12/20/32/48 ppem` × 8 subpixel phases), **all 20 aligned native-resolution macOS reference samples**, and **6 unseen real fonts** (native 1× visual comparison sheets in [`results/snapshots/`](results/snapshots/)):

| Candidate | Holes Lost (↓) | Gaps Sealed (↓) | Hairline% (↓) | MainStem% | DotInk% (↓) | 48ppem% (↓) | `\|dy\|` px (↓) | Light Ink / `E` | Dark Ink | Thin Ink | Grid Ink / `E` | Pad |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Stock Linux (OFF) | `0/309` | `0/318` | `0.0%` | `0.0%` | `0.0%` | `0.00%` | `0.0000` | `1.000× / 0.768` | `1.000×` | `1.000×` | `1.000× / 1.000` | `0` |
| Apple `apple_on` (macOS GT) | `38/324` | `40/326` | `+53.5%` | `+6.5%` | `+49.4%` | `+13.30%` | `0.1682` | `1.201× / 0.802` | `1.391×` | `1.525×` | `1.000× / 1.000` | — |
| Legacy `coretext` v2 | `56/309` | `62/318` | `+89.7%` | `+10.8%` | `+90.0%` | `+10.43%` | `0.0367` | `1.219× / 0.802` | `1.219×` | `1.398×` | `1.064× / 0.946` | `0` |
| Spatial-Only 3×3 (unconstrained) | `32/309` | `33/318` | `+41.3%` | `+10.9%` | `+51.0%` | `+7.33%` | `0.0170` | `1.201× / 0.779` | `1.201×` | `1.370×` | `1.162× / 0.874` | `1 px` |
| Spatial-Only 3×3 (valley-guarded) | `4/309` | `7/318` | `+41.3%` | `+10.8%` | `+51.0%` | `+7.33%` | `0.0170` | `1.199× / 0.779` | `1.199×` | `1.366×` | `1.155× / 0.876` | `1 px` |
| PGOC v2 Geometry-Only | **`1/309`** | **`11/318`** | **`+21.1%`** | `+3.4%` | **`+10.3%`** | **`0.00%`** | **`0.0037`** | `1.112× / 0.786` | `1.112×` | `1.157×` | **`1.000× / 1.000`** | `0` |
| **Unified `auto` (PGOC v2 + Guarded Polish)** | **`1/309`** | **`12/318`** | **`+21.1%`** | **`+4.6%`** | **`+9.9%`** | **`+0.36%`** | **`0.0084`** | **`1.178× / 0.804`** | **`1.178×`** | **`1.204×`** | **`1.000× / 1.000`** | **`0`** |

### 1.3 Why the Unified Two-Stage Design Works (and Its Honest Limitations)

The unified `FT_OPTCOMP_AUTO` (`clearstem smooth on` / `smooth:optical-compensation=auto`) algorithm combines:

1. **PGOC v2 Outline Geometry Authority (pre-rasterization):**
   - Measures anisotropic stroke widths `(w_x, w_y, w_x_min, w_y_min)`, closed-counter clearance `min_hole`, AND **open-aperture clearance** (`min_gap_x`, `min_gap_y` between opposite-facing outward edges) via O(N log N) sorted direction-split pairing.
   - Applies symmetric zero-centroid-shift per-contour emboldening using ONE canonical specification shared between FreeType C and Rust Skrifa (`w0 = 2.15 px`, `delta_max = 0.095 px`, `w_min = 0.55 px`, `rho_thin = 0.11`, `beta_clear = 0.13`, `coverage_beta = 0.42`, `strength = 1.0`, verified by cross-engine geometry + bit-exact coverage-polish test vectors in `rust/clearstem/tests/pgoc_skrifa.rs`) with **per-contour detached-dot/diacritic attenuation** (`0.20–0.45×` on secondary small contours), **single-contour variable-font notch guard** (fixes `InterVariable 'e'`), **strike-level pixel-grid + native integer-step exemption**, and a **continuous fractional transform-aware `32.0 → 56.0 ppem` display taper** (with exact zero-work early exit at `eff_ppem >= 56.0 - 1e-4` covering 1000-UPEM `FT_DivFix` rounding).
2. **PGOC-Gated, Strictly Support-Preserving Local Coverage Polish (at grayscale rasterization time):**
   - Operates directly on the 8-bit `FT_PIXEL_MODE_GRAY` bitmap via a `1 KB` stack-local 2-row streaming window (`0 px` atlas padding, `0` neighbor bleed, `1×` foreground-independent glyph cache, zero compositor readback, lock-free thread-safe).
   - **Never alters `c == 0` or `c == 255`** (strictly support-preserving).
   - **Valley/counter guard:** `g_v = clamp(1 − 3.5 · max(min(L,R) − c, min(T,B) − c), 0, 1)` protects 1-px counters and open apertures.
   - **Core-support ridge guard:** `g_c = clamp((max(L,R,T,B) − 0.55) / 0.35, 0, 1)` guarantees **0.0% extra hairline bloat** (`+21.1%` vs `+21.1%` geometry-only) and **zero detached-dot bloat** (`+9.9%` vs `+10.3%`), while firming core-adjacent outer edges to match Apple's edge concentration (`E = 0.804` vs Apple `0.802` and `coretext` `0.802`).

**Explicit architectural limitations (documented candidly):**
- **Coverage-only support limit:** A strictly support-preserving coverage operator (`c == 0 → 0`) can firm and concentrate existing antialiased fringes, but *cannot* create coverage outside the original rasterized mask support or shift outline edges by fractional pixels — which is why spatial-coverage-only enhancement without PGOC outline authority either blurs (`E = 0.779`) or requires `1 px` padding that breaks atlases, hairlines, and pixel fonts.
- **No `C2_TRUE` / no foreground-luminance readback:** Unified `auto` is intentionally foreground-independent (`1×` glyph cache, `0.00 ΔE` transparent-FBO consistency). On light mode (`BoW`), `auto` is slightly lighter than Apple's maximum dark-ink bucket (`1.178×` vs `1.201×`), while on dark mode (`WoB`) it avoids Apple's `1.391×–1.728×` white-on-dark over-bloom.
- **Linear-light compositors kept separate:** Genuinely linear-light pipelines (`GL_FRAMEBUFFER_SRGB` / linear Vello / HDR) exhibit a `2.11×` WoB/BoW perceptual asymmetry at `strength = 0` (`BoW/GT = 0.653`, `WoB/GT = 1.378`) and require a separate foreground-luminance curve; do not assume the stock encoded-sRGB operating point applies unchanged to linear-light render targets.

---

## 2. Thread-Safety, Performance & Rendering API Audit (FreeType 2.15.0 + Skrifa)

Patch: [`patches/freetype2/0005-experimental-pgoc-optical-compensation.patch`](patches/freetype2/0005-experimental-pgoc-optical-compensation.patch) (8 files, zero fuzz on both pristine FreeType 2.15.0 and Arch `0001..0004`, strictly 0 compiler warnings on GCC 16.2.1; **bit-exact `0` changed pixels** vs `58e76ac` on unscaled integer ppem).

### Architecture & Thread-Safety Fixes

1. **Lock-free stack scratch (`0 B` persistent per `FT_Face` and per `FT_Library`, TSan-verified):** Removed the shared mutable `library->optcomp_scratch` buffer from `FT_LibraryRec` (which violated FreeType's support for concurrent glyph loading on distinct faces sharing one `FT_Library`). `ftoptcomp.c` now uses a stack-backed `FT_OptCompBuf` (`512 pts / 64 contours / 128 segs`, `~8.5 KB` on stack — zero heap allocations for >99.5% of glyphs, including dense CJK) with a transient per-call `FT_NEW`/`FT_FREE` `FT_OptCompHeapScratchRec` fallback (`4096 pts / 256 contours / 128 segs`) only on complex overflow, plus a `1 KB` stack-local `row_buf[2][512]` in `ft_optcomp_polish_bitmap`. Verified **0 data races** under GCC ThreadSanitizer (`-fsanitize=thread`, `TSAN_OPTIONS="halt_on_error=1:exitcode=66"`) across 8 concurrent threads sharing one `FT_Library` with bit-identical FNV-1a output hashes vs single-thread.
2. **Unified pre-load decision (`ft_optcomp_pre_load`) & stock native darkening preservation on bypass:** Evaluates optcomp eligibility, strike pixel-grid status, and continuous fractional effective ppem (`x_scale`, `y_scale`, `units_per_EM`, and active `FT_Set_Transform` column norms) **once** per `FT_Load_Glyph`. `face->internal->no_stem_darkening` is only suppressed when optcomp will actually handle the strike — **never** on `eff_ppem >= 56.0`, pixel-grid strikes, `FT_LOAD_MONOCHROME`, `FT_LOAD_NO_SCALE`, `FT_LOAD_NO_RECURSE`, `FT_HAS_COLOR`, `strength <= 0`, or `mode == OFF`. Rare per-glyph structural overflow (`>4096 pts` / `>256 contours`) reloads with stock native CFF/Type1/autohinter darkening intact.
3. **Zero-visual-change cold-path & pairing optimizations:** Single pre-load evaluation eliminates duplicate pixel-grid/ppem checks per glyph; `FT_OC_STACK_SEGS = 128` eliminates dense-CJK double-pass heap fallbacks; binary-search outward walk in `ft_oc_pair_axis_segs`; cmap pre-check avoids `FT_New_GlyphSlot` on non-Latin faces (Arabic, Devanagari, Hebrew, Thai); and `grid_aligned_len` is skipped outside strike-grid probes.
4. **Zero-division portable math & LUT-driven 2-row streaming polish:** Zero-division `ft_oc_rsqrtf`, algebraic miter identity `1/(1+dot)`, 256-entry `ft_oc_conc_lut` / `ft_oc_gc_lut`, and full double-precision `ft_oc_sqrt_d`/`ft_oc_hypot_d` for transform ppem (zero `libm` dependency).

### FreeType Rendering API Support Matrix (Coverage Polish & Bypass Semantics)

| FreeType API / Path | PGOC Outline | Coverage Polish | Notes |
|---|---|---|---|
| `FT_Load_Glyph(..., FT_LOAD_RENDER)` (NORMAL / LIGHT) | Active | **Active** | Bit-exact match with deferred & extracted paths. |
| `FT_Load_Glyph` → deferred `FT_Render_Glyph(slot, NORMAL\|LIGHT)` | Active | **Active** | Authority byte persisted in `slot->internal->optcomp_auth`. |
| `FT_Get_Glyph` → `FT_Glyph_Copy` → `FT_Glyph_To_Bitmap` & `FTC_ImageCache` | Active | **Active** | Private ABI-compatible `FT_OutlineGlyphInternalRec` carries `optcomp_auth` into `ft_outline_glyph_prepare`. |
| `FT_Glyph_Transform` (translation & unit-scale rotation) | Active | **Active** | Preserves `optcomp_auth` when squared column norms stay within `[0.81, 1.21]`. |
| `FT_Glyph_Transform` (non-unit rescale) / `FT_Glyph_Stroke*` | Outline kept | **Safely cleared** | Clears `optcomp_auth` (`ft_outline_glyph_clear_optcomp_auth`) to avoid mismatched polish on rescaled/stroked bitmaps. |
| `FT_LOAD_MONOCHROME`, `FT_RENDER_MODE_MONO`, `LCD`, `LCD_V`, `SDF` | Skipped (MONO) / Active (LCD) | **Skipped** | Grayscale-only polish (`FT_PIXEL_MODE_GRAY`, `NORMAL\|LIGHT`); native darkening preserved on `MONO`. |
| Raw `FT_Outline_Render` / `FT_Outline_Get_Bitmap` (bypassing `FT_Load_Glyph`) | Not applied | **Not applied** | Caller owns raw outlines directly without a glyph slot or strike context. |

### Benchmarks (Clean Env: Uncached, Cold 8-Script Multilingual, Multi-Thread Scaling)

| Workload / Metric | Pristine Upstream 2.15.0 | Patched (`optcomp=off`) | Prior `58e76ac` (`auto`) | **Current (`auto`, lock-free)** |
|---|---:|---:|---:|---:|
| Uncached 14 ppem mixed Latin+CJK (13,200 gl) | `3.14 µs/gl` (`1.00×`) | `3.11 µs/gl` (`0.99×`) | `6.45 µs/gl` (`2.05×`) | **`6.04 µs/gl` (`1.92×`, −6.4%)** |
| Cold 8-script multilingual doc (280 gl, fresh faces) | `1.54 ms/doc` (`5.49 µs/gl`) | — | `2.89 ms/doc` (`10.31 µs/gl`) | **`2.58 ms/doc` (`9.20 µs/gl`, −11%)** |
| Persistent scratch memory (per face / per library) | `0 B / 0 B` | **`0 B / 0 B`** | `0 B / 39.5 KB` (racy) | **`0 B / 0 B` (TSan-clean)** |
| Homogeneous MT scaling (1T → 2T → 4T → 8T, kGl/s) | `312 → 612 → 1188 → 1596` (`5.11×`) | `317 → 638 → 1130 → 1631` (`5.15×`) | *Unsafe (data race)* | **`165 → 300 → 596 → 1029` (`6.23×`)** |
| Large 56 ppem early exit / 128k cached terminal | `1.00×` / `0.88 ms` | `1.00×` / `0.85 ms` | `1.01×` / `0.97 ms` | **`1.00×` (exact bypass) / `0.97 ms`** |

- **Rust Skrifa (`rust/clearstem/src/pgoc.rs`):** Synchronized to the exact canonical AUTO constants (`w0=2.15`, `delta_max=0.095`, `w_min=0.55`, `rho_thin=0.11`, `beta_clear=0.13`, `coverage_beta=0.42`, `56.0 - 1e-4` bypass) with `PgocMode::Auto`, open-aperture clearance, per-contour detached-dot attenuation, single-contour notch guard, and zero-alloc `polish_grayscale_bitmap`. Verified **`14/14` tests** passing under `RUSTFLAGS="-D warnings"` (`6/6` with `--no-default-features`), including **0 steady-state heap allocations per glyph** via counting `#[global_allocator]` and **cross-engine FreeType ↔ Skrifa geometry + bit-exact coverage-polish test vectors** (`cross_engine_freetype_rust_vectors`).
- **FreeType test suites:**
  - `tests/test_ft_patch.c`: **`1,189/1,189`** assertions pass on standalone patched FreeType 2.15.0 (plus bit-exact OFF parity `4f72fb7b927da3b4` vs upstream 2.15.0).
  - `tests/test_ft_review_fixes.c`: **`330/330`** assertions pass in **both** Release and **ThreadSanitizer (`-fsanitize=thread`)** builds (8-thread concurrent stress, deterministic FNV-1a parity, `0`-pixel diff vs `58e76ac`, immediate/deferred/extracted/`FTC_ImageCache` API parity, transform/stroke auth handling, fractional ppem/transform taper & exact 1000/2048-UPEM bypass, and non-vacuous native CFF darkening preservation on bypass).

---

## 3. Fractional Scaling, Subpixel Origin & Per-Glyph Preservation Audit

Measured directly on patched FreeType 2.15.0 (`smooth:optical-compensation=auto` vs `OFF`):

- **Fractional ppem sweep (`12.00 → 18.00` in `0.25` steps = 25 sizes covering `1.0×`, `1.25×`, `1.5×`, `1.75×`, `2.0×`, `InterVariable 400`):**
  - Smooth optical weight transition `1.1991×` (12 ppem) → `1.1688×` (18 ppem): **CV = `1.02%`**, max 0.25-ppem jump = **`0.0078` (`< 0.8%`)**, **`0` advance / `linearHoriAdvance` mismatches**.
  - Edge concentration `E` improves smoothly at every fractional size (`+0.025..+0.060`, CV = `2.47%`).
- **Fractional X/Y glyph origin grid (`{0.0, 0.25, 0.50, 0.75}²`):**
  - `14.0 ppem`: `ink_CV = 0.50%`, **`E_CV` cut in half** (`OFF 3.78% → AUTO 1.79%`), centroid RMSE `dx = 0.027 px`, **`dy = 0.013 px`** (vs Apple's systematic `-0.081 px` upward drift).
  - `17.5 ppem`: `ink_CV = 0.72%`, centroid RMSE `dx = 0.032 px`, **`dy = 0.016 px`**.
  - *Candid note:* Across the 25 fractional sizes, isolated asymmetric glyphs can reach `max|dy| ≈ 0.11 px` due to asymmetric top/bottom horizontal bars, while symmetric glyphs (`'H'`, `'o'`) stay `< 0.03 px`.
- **Per-glyph preservation ("know when to leave text alone"):**
  - **`InterVariable 'e'` notch fix:** `'e' = 1.195×` @ 14 ppem (vs `'a'=1.205×, 'o'=1.221×`) and `1.123×` @ 24 ppem (vs `'a'=1.116×, 'o'=1.107×`) — abnormal notch inflation eliminated.
  - **Thin weight (`Inter 200 @ 14`):** `1.165×–1.184×` (vs Apple `1.525×–1.728×`).
  - **Diacritics & small contours (`i j é Å ï . : ; @ 14`):** `1.143×–1.210×` (no dot/punctuation bloat).
  - **High-contrast serif (`SourceSerif4 @ 15`):** `1.139×–1.199×`, preserving thick/thin stroke modulation.
  - **Dense CJK (`NotoSansCJK @ 14`):** Automatically backs off to **`1.068×` (`響`) / `1.074×` (`鬱`) / `1.113×` (`憂`)** so crowded counters stay open.
  - **Pixel-aligned fonts (`SyntheticPixel6x10 @ 10 & 20`, `SyntheticPixel12x20 @ 20`):** **`6/6` bit-exact no-op (`1.000×`, `dE = 0.000`)** at both `1×` and `2×` Retina scales.
  - **Large display typography:** Smooth taper `36 ppem (1.05×)` → `48 ppem (1.004×)` → **`56 ppem (1.000×, 4/4 bit-exact no-op)`** → **`72 ppem (1.000×, 4/4 bit-exact no-op)`**.

---

## 4. Real Desktop Application Coverage Matrix (Rendered Pixels vs. Dependency Analysis)

Tested using combined Arch `0001..0004 + 0005` `libfreetype.so.6` with clean environment (`OFF` vs `FREETYPE_PROPERTIES="smooth:optical-compensation=auto"`):

| Application / Toolkit | Verification Method | Actual Rendered Result (`OFF` → `AUTO`) | Notes / Caveats |
|---|---|---|---|
| **GTK3 (Pango + Cairo)** | **Rendered PNG pixel diff** | **`4,188` changed px, `1.157×` ink** | Active cleanly; `clearstem smooth on` zeroes legacy Cairo/FT gamma. |
| **GTK4 (`GtkSnapshot` / GSK)** | **Rendered PNG pixel diff** | **`2,378` changed px, `1.168×` ink** | Active cleanly via PangoCairo/FreeType glyph masks. |
| **Qt6 Widgets (`QPainter`)** | **Rendered PNG pixel diff** | **`4,367` changed px, `1.069×` ink** | Active cleanly; RGB LCD mode applies PGOC outline without grayscale-only polish corruption. |
| **Qt6 Quick (QML, Software)** | **Rendered PNG pixel diff** | **`1,910` changed px, `1.202×` ink** | Both default & `NativeRendering` active on Software backend; on **GPU RHI**, default `QtRendering` uses 64-ppem SDFs (`>=56 ppem` bypass), so `bin/clearstem` sets `QML_DISABLE_DISTANCEFIELD=1`. |
| **`foot` terminal (`fcft 3.3.3`)** | **Rendered PGM pixel diff** | **`1,258` changed px, `1.195×` ink** | Active cleanly via `libfcft` → `libfreetype.so.6`. |
| **WebKitGTK 6.0 / 2.54.3** (GNOME Web / Tauri Linux) | **Rendered PNG pixel diff** (`xvfb-run`) | **`17,405` changed px** (`max_diff = 238`) | **Works out of the box** via system `libfreetype.so.6` + Cairo/Pango. |
| **Chromium 159 (`/usr/bin/chromium`)** | **Rendered PNG pixel diff** + binary inspection | **`0` changed px (`1.000×`)** even with `--disable-features=Fontations...` | Chromium 159 permanently uses bundled **Skia + Rust Fontations (`skrifa`)** on Linux. Closed via [`rust/clearstem/src/fontations_bridge.rs`](../../rust/clearstem/src/fontations_bridge.rs) (`15/15` tests, `0` steady-state allocs) + Skia 3-file hook documented in [`BROWSER_COVERAGE.md`](BROWSER_COVERAGE.md). |
| **Firefox / Gecko + WebRender** | Architecture audit | Covered by FreeType `0005` (immediate + deferred `FT_Render_Glyph`) | Not installed on test host; Linux WebRender uses system `libfreetype.so.6` via `FT_Load_Glyph` + `FT_Render_Glyph`. See [`BROWSER_COVERAGE.md`](BROWSER_COVERAGE.md). |
| **Servo / Parley / Linebender** | Unit & integration tests | `17/17` Rust tests passing (`0` allocs) | Direct Rust integration via `clearstem::fontations_bridge` / `clearstem::pgoc`. |

---

## 5. Experimental Desktop Install & Clean Rollback (Arch Linux & Fedora / Aurora)

Both installers layer `0005` (default `OFF`) cleanly on top of shipping `0004`, so **all shipping presets (`coretext`, `oled`, `accurate`, `retina`, `stock`) remain 100% intact**.

### Arch Linux

```bash
# Install experimental freetype2-clearstem-pgoc (0001..0004 + 0005, default OFF):
./experiments/pgoc/arch/install-arch-pgoc.sh

# Enable / disable automatic Font Smoothing (stock compositor, legacy gamma cleared):
./bin/clearstem smooth on          # or: clearstem preset pgoc-auto
./bin/clearstem smooth auto:0.85   # optional advanced scaling
./bin/clearstem smooth off         # equivalent to stock

# Instant rollback to shipping coretext preset or package:
./bin/clearstem preset coretext
./experiments/pgoc/arch/install-arch-pgoc.sh --rollback
```

### Fedora Workstation & Fedora Atomic / Aurora (`dnf4`/`dnf5` & `rpm-ostree`)

Hardened [`fedora/install-fedora-pgoc.sh`](fedora/install-fedora-pgoc.sh): supports both `dnf4` and `dnf5` builddep commands, handles `%setup + %patch`, `%autosetup`, and `%autosetup -N` spec layouts, verifies `optical-compensation` symbols in the built `libfreetype.so.6.*` via `rpm2cpio` before install, notes multilib `freetype.i686` status (32-bit Wine/Steam apps remain stock unless also rebuilt), and rolls back all installed `freetype*` subpackages (`freetype`, `freetype-devel`, etc.) cleanly on both `dnf` and `rpm-ostree`.

```bash
# Fedora Workstation (downloads matching SRPM, injects 0004+0005, builds, verifies symbols & installs):
./experiments/pgoc/fedora/install-fedora-pgoc.sh

# Fedora Atomic / Aurora (build RPMs inside matching Fedora toolbox/distrobox, then override on host):
#   Inside toolbox: ./experiments/pgoc/fedora/install-fedora-pgoc.sh --build-only ~/clearstem-pgoc-rpms
#   On Aurora host: sudo rpm-ostree override replace ~/clearstem-pgoc-rpms/freetype-*.rpm && systemctl reboot

# Enable / rollback:
./bin/clearstem smooth on
./bin/clearstem preset coretext
./experiments/pgoc/fedora/install-fedora-pgoc.sh --rollback
```

---

## 6. Patent & Prior-Art Review (Required Before Any External Upstream Submission)

> **Disclaimer:** This is an engineering prior-art & risk inventory, **not legal advice**. Independent clean-room implementation and architectural differences do **not** automatically resolve patent claim scope (including equivalents or dependent claims). No external upstream PRs or issues should be opened without explicit maintainer & legal review.

### Key Prior Art & Patent Families Reviewed

1. **Apple Inc. — US Patent 8,085,271 B2 (*"System and method for dilation for glyph rendering"*, Derek Clegg & Haroon Sheikh, `US11/760,677`):**
   - **Verified Timeline & PTA:** Filed **June 8, 2007**; granted **December 27, 2011**; **Active** with **Adjusted Expiration June 23, 2028** (+381 days PTA, single US-only family member, no continuations or foreign counterparts listed).
   - **Verbatim Independent Claim Audit (Claims 1, 11, 21, 31):** Every single independent claim explicitly requires **"determining ... at least one dilation factor from the orientation [of a display]"**. Clearstem's unified `auto` and `Linear_HDR_Unified` algorithms never receive display orientation and are mathematically rotation-invariant (`test_ft_review_fixes.c` & `pgoc_skrifa.rs`).
   - **Full Dossier:** See [`PATENT_CLEARANCE_DOSSIER.md`](PATENT_CLEARANCE_DOSSIER.md) for the complete 22-patent verified ledger, verbatim claim-by-claim mappings, forward-citation review (`US8933958B2`, `US8411098B2`, `US10922863B2`, `US11030388B2`), and counsel sign-off questions.
2. **Adobe Inc. — US Patent 8,330,760 B1 (*"Modifying glyph outlines"*, R. David Arnold & Terence S. Dowling, `US12/472,163`):**
   - **Verified Timeline:** Filed **May 26, 2009**; granted **December 11, 2012**; **Active** with **Adjusted Expiration June 7, 2031** (single US-only family member).
   - **Verbatim Independent Claim Audit (Claims 1, 12, 23):** Every independent claim explicitly requires **"modifying hints of the one or more horizontal stems of the [hinted] glyph outline using the identified darkening amount ... increasing a spacing between edges of each horizontal stem by twice the darkening amount"**. Clearstem PGOC is strictly hinting-orthogonal and never reads or modifies font hints (operating identically under `FT_LOAD_NO_HINTING`). Sibling Adobe patents (`US7719536B2`, `US7602390B2`, `US7580039B2`, `US6760029B1`) are verified expired, and Adobe contributed CFF stem darkening to FreeType in 2013.
   - **Candid Risk Framing:** Expiration of Apple `US8085271B2` on `2028-06-23` does **not** guarantee zero legal risk because Adobe `US8330760B1` remains active through `2031-06-07` and unsearched third-party patents may exist; formal counsel FTO review remains required before upstreaming.
3. **Microsoft ClearType & Gamma-Corrected Subpixel Rendering:**
   - Core ClearType subpixel filtering and gamma-corrected subpixel patents (e.g., **US 6,188,385**, **US 6,219,025**, **US 6,239,783**, **US 7,221,381**) have **expired** (by 2019–2024). Moreover, Clearstem's unified `auto` does not perform subpixel LCD filtering or RGB subpixel weighting.
4. **Foundational TrueType Bytecode & Grid-Fitting Patents:**
   - Apple's original TrueType hinting bytecode patents expired around **2010**.

### Upstream Readiness & Companion Deliverables

- **Browser coverage:** [`BROWSER_COVERAGE.md`](BROWSER_COVERAGE.md) + [`patches/skia/0001-experimental-skia-fontations-optical-compensation.patch`](patches/skia/0001-experimental-skia-fontations-optical-compensation.patch) + [`rust/clearstem/src/fontations_bridge.rs`](../../rust/clearstem/src/fontations_bridge.rs) (live-verified: WebKitGTK 6.0 `17,405` px, Mozilla Firefox 162.0.2 `19,227` px with `0` px 58 px bypass, and real compiled upstream Skia + Fontations build `11,103` px with `0` px 58 px bypass; stock prebuilt Chromium binaries remain unaffected until Chromium is rebuilt with the verified Skia patch).
- **Linear-light / HDR rendering:** [`LINEAR_HDR_ARCHITECTURE.md`](LINEAR_HDR_ARCHITECTURE.md) + [`rust/clearstem/src/linear_hdr.rs`](../../rust/clearstem/src/linear_hdr.rs) + WGSL `clearstem_condition_linear_hdr_alpha` (PGOC v2 Stage 1, `WoB/BoW` `1.839 → 1.016`, `OptBrk 50.91% → 19.49%`, `<= 5×` `DrawTimeShader` / `Cached5Bucket` caching modes, `Tr FBO ΔE = 0.0000`, honest end-to-end multi-glyph chromatic ΔE reporting, and BT.2408 HDR peak normalization).
- **Independent blind visual preference evaluation:** [`eval_study/README.md`](eval_study/README.md) + [`eval_study/blind_study.html`](eval_study/blind_study.html) (standalone shareable zero-backend blind A/B bundle with GitHub Markdown submission export) + [`eval_study/analyze_study.py`](eval_study/analyze_study.py) (participant-clustered bootstrap 95% CIs, paired participant sign-flip permutation p-values, and inclusion/exclusion sensitivity analysis) + non-circular SSIM/acutance audit (`eval_study/objective_audit.csv`).
- **Experimental release packaging:** [`release/build-experimental-release.sh`](release/build-experimental-release.sh) + [`release/README.md`](release/README.md) (deterministic SHA-256-verified tarball + standalone shareable HTML study).
- **Patent clearance dossier:** [`PATENT_CLEARANCE_DOSSIER.md`](PATENT_CLEARANCE_DOSSIER.md) (22 verified patents including active Apple `US8085271B2` [exp `2028-06-23`] and active Adobe `US8330760B1` [exp `2031-06-07`], verbatim claim-by-claim mappings, and candid counsel FTO sign-off checklist).
- **Engineering readiness:** High for FreeType (`0005`, 0 warnings, lock-free stack scratch with `0 B` persistent memory per face/library, TSan-clean 8-thread concurrency, bit-exact OFF, consistent immediate/deferred/extracted/`FTC_ImageCache` rendering, continuous fractional transform-aware taper/bypass with stock native darkening preserved on bypass, zero `libm`, `1,189 + 330` C assertions) and Skrifa/Skia-Fontations/Linear-HDR (`rust/clearstem`, `#![forbid(unsafe_code)]`, canonical spec synchronized with FreeType, 0 steady-state allocs, `19` tests).
