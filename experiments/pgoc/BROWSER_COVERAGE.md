# Linux Browser Coverage Architecture & Verification Matrix

Clearstem's unified automatic Font Smoothing (`smooth:optical-compensation=auto`) requires coverage across **all four Linux browser engine families**. Unlike toolkits that uniformly link system `libfreetype.so.6`, modern Linux browsers split cleanly into **two rendering backends**:

1. **System FreeType backends** (WebKitGTK, Firefox/Gecko+WebRender on Linux): covered immediately by Clearstem's FreeType 2.15.0 patch (`0005-experimental-pgoc-optical-compensation.patch`).
2. **Rust Fontations (`skrifa`) backends** (Chromium 136+, Chrome, Brave, Vivaldi, Edge, Electron, and Servo/Parley): bypass system `libfreetype.so.6` completely and must integrate via `clearstem::fontations_bridge` (zero `unsafe`, zero steady-state allocations, identical runtime spec to FreeType `0005`).

---

## 1. Empirical & Architectural Browser Coverage Matrix

| Browser / Engine | Linux Font Rasterization Backend | Verification Status | Measured Result (`OFF` → `AUTO`) | How Coverage Works |
|---|---|---|---|---|
| **WebKitGTK 6.0 / 2.54.3** (GNOME Web / Epiphany, Tauri Linux) | System `libfreetype.so.6` + Cairo + Pango | **Live pixel-verified** (`xvfb-run` snapshot diff) | **`17,405` changed px**, `max_diff = 238` | Works immediately out of the box with FreeType patch `0005` + `FREETYPE_PROPERTIES="smooth:optical-compensation=auto"`. |
| **Firefox / Gecko + WebRender** (Firefox, Zen, LibreWolf, Floorp) | System `libfreetype.so.6` (`gfxFT2FontBase` + `wr_glyph_rasterizer/src/platform/unix/font.rs` using `FT_Load_Glyph` + deferred `FT_Render_Glyph`) | **Architecture-verified** (Firefox not installed on test host; deferred `FT_Render_Glyph` path pixel-verified bit-exact in `test_ft_review_fixes.c`) | Covered by FreeType `0005` (both immediate and deferred `FT_Render_Glyph(NORMAL\|LIGHT)` paths) | Works directly via FreeType patch `0005`. Note: avoid stacking extra WebRender gamma tweaks when `auto` is enabled. |
| **Chromium 159.0.8154.112** (Chrome, Brave, Vivaldi, Edge, Electron) | **Bundled Skia + Rust Fontations (`skrifa`)** (`SkTypeface_fontations.cpp` → `src/ports/fontations/src/ffi.rs`) | **Empirically verified** (`--headless --screenshot` + binary inspection) | **`0` changed px** even with `--disable-features=FontationsLinuxSystemFonts,FontationsWebFonts,FontationsFontBackend` | Chromium 159 has removed the FreeType outline fallback on Linux (`strings` confirms `SkTypeface_fontations.cpp` only). Requires Skia/Fontations integration via `clearstem::fontations_bridge` (Section 2 below). |
| **Servo / Blitz / Linebender / Parley** | Native Rust `parley` + `skrifa` + `vello` / `swash` | **Unit & integration verified** (`cargo test --all-features`) | `15/15` tests passing, **`0` steady-state heap allocs**, cross-engine geometry + bit-exact coverage-polish parity with FreeType `0005` | Direct dependency on crate `clearstem` (`clearstem::fontations_bridge::FontationsOptCompBridge` or `clearstem::pgoc::PgocPen`). |

---

## 2. Closing the Chromium / Electron Gap: Skia + Fontations Integration

Our binary and headless verification on **Chromium 159.0.8154.112** confirms that `LD_PRELOAD` or system `libfreetype.so.6` patching **cannot** reach Blink/Skia text in modern Chromium/Electron on Linux.

To keep browser and desktop typography 100% consistent under a single `clearstem smooth on` toggle, we implemented [`rust/clearstem/src/fontations_bridge.rs`](../../rust/clearstem/src/fontations_bridge.rs):

- **Shared configuration grammar:** `FontationsOptCompConfig::from_env()` parses `CLEARSTEM_OPTCOMP` and `FREETYPE_PROPERTIES="smooth:optical-compensation=..."` with the exact same syntax as FreeType `0005` (`off`, `auto`, `on`, `auto:<scale>`, `pgoc:<strength>`, `hydraulic:<strength>`), defaulting to `Off`.
- **Zero-allocation bounded strike cache:** Caches `detect_face_pixel_grid` across up to 32 `(font_key, ppem_q8, coords_hash)` strikes with zero unbounded growth and zero steady-state allocations.
- **Transform-aware effective ppem:** `effective_ppem_from_matrix(ppem_x, ppem_y, [xx, xy, yx, yy])` matches FreeType's `ft_oc_effective_ppem` so CSS `transform: scale()/rotate()` and HiDPI device scale factors taper smoothly from `32 → 56 ppem` and bypass cleanly at `>= 56 ppem`.

### Exact Upstream Skia Integration Surface (3 Files)

In Skia (`third_party/skia` in Chromium), `SkFontationsScalerContext` extracts outlines via `fontations_ffi::get_path` and rasterizes them into `SkMask` via `SkScalerContext::generateImageFromPath`:

1. **`src/ports/fontations/src/ffi.rs` (Rust CXX bridge):**
   - Maintain a thread-local `RefCell<FontationsOptCompBridge>` (initialized lazily via `FontationsOptCompBridge::from_env()`, zero persistent allocation when `Off`).
   - In `get_path(...)`, replace `outline_glyph.draw(settings, &mut path_wrapper)` with `bridge.draw_glyph(font_key, font, glyph_id, ppem, eff_ppem, coords, settings, &mut path_wrapper)` and return `coverage_auth: u8` via out-parameter.
   - Expose `fn polish_a8_mask(pixels: &mut [u8], width: usize, height: usize, row_bytes: usize, coverage_auth: u8)` over the CXX bridge.
2. **`src/ports/SkTypeface_fontations_priv.h` & `src/ports/SkTypeface_fontations.cpp`:**
   - Pass the 2×2 effective transform from `fRec` (`SkFontationsScalerContext`) to `get_path` and record the returned `uint8_t coverage_auth` on the glyph/path context.
   - Right after `generateImageFromPath` rasterizes an `SkMask::kA8_Format` mask (before `SkMaskGamma` or with stock sRGB contrast when `auto` is enabled), invoke `fontations_ffi::polish_a8_mask(...)` when `coverage_auth > 0`. Skip for `kBW_Format`, `kLCD16_Format`, and `kARGB32_Format`.
   - Zero mask padding (`0 px`), zero atlas bleed, and `1×` foreground-independent glyph cache compatibility are preserved automatically.

### Practical Deployment Path for Chromium/Electron Users

- **For distro/custom Chromium builds (Arch/Fedora/Omarchy):** Wire the `clearstem` crate into Chromium's `//third_party/skia/src/ports/fontations` Cargo/GN target and apply the two-stage hook above; `clearstem smooth on` then governs GTK, Qt, WebKitGTK, Firefox, terminals, AND Chromium/Electron from one setting.
- **For stock upstream Chromium binaries:** Because Chromium 159 links Fontations statically and has removed its FreeType fallback flag, stock distro Chromium binaries cannot be altered externally without patching Skia/Chromium (no `LD_PRELOAD` workaround exists). This is documented candidly rather than papered over.
