# Linux Browser Coverage Architecture & Verification Matrix

Clearstem's frozen sRGB Auto Font Smoothing (`smooth:optical-compensation=auto`) spans **two distinct Linux font rasterization backends**:

1. **System FreeType backends** (WebKitGTK, Mozilla Firefox / Gecko + WebRender): covered immediately by Clearstem's FreeType 2.15.0 patch (`0005-experimental-pgoc-optical-compensation.patch`).
2. **Rust Fontations (`skrifa`) backends** (Skia Fontations in Chromium 136+, Chrome, Brave, Vivaldi, Edge, Electron, plus Servo/Parley): bypass system `libfreetype.so.6` and integrate via `clearstem::fontations_bridge` + our verified upstream Skia patch (`experiments/pgoc/patches/skia/0001-experimental-skia-fontations-optical-compensation.patch`).

> **Scope Honesty:** We strictly distinguish **live-verified rendered browser/engine output** (WebKitGTK 6.0, Mozilla Firefox 162.0.2, and our real compiled upstream Skia + Fontations binary) from **integration code ready for full Chromium/Electron builds** (stock prebuilt Chromium binaries statically bundle unpatched Skia and remain unaffected until rebuilt with the Skia patch).

---

## 1. Live-Verified vs. Integration-Ready Coverage Matrix

| Target / Browser | Rasterization Backend | Verification Tier | Measured Pixel-Diff Result (`OFF` → `AUTO`) | Practical Availability Today |
|---|---|---|---|---|
| **WebKitGTK 6.0 / 2.54.3** (GNOME Web, Tauri Linux) | System `libfreetype.so.6` + Cairo + Pango | **Live browser pixel-verified** (`xvfb-run` snapshot diff) | **`17,405` changed px**, `max_diff = 238` | **Working out of the box** with patched `libfreetype.so.6` (`0005`). |
| **Mozilla Firefox 162.0.2** (Firefox, Zen, LibreWolf, Floorp) | System `libfreetype.so.6` (`gfxFT2FontBase` + WebRender) | **Live browser pixel-verified** (official Mozilla Firefox 162.0.2 headless screenshot diff, `900×520`) | **`19,227` changed px** (`max_diff = 42`): Light 13–15 px **`11,888` px** (`1.059×` ink), Dark 14–15 px **`7,339` px** (`max_diff = 36`), **58 px Display bypass: `0` changed px (`1.0000×`)** | **Working out of the box** with patched `libfreetype.so.6` (`0005`). Proof: [`results/snapshots/firefox_162_off_vs_auto.png`](results/snapshots/firefox_162_off_vs_auto.png). |
| **Upstream Skia + Fontations** (`SkTypeface_Make_Fontations` + `SkCanvas`) | Bundled Rust `skrifa` + CXX bridge (`SkTypeface_fontations.cpp`) | **Real compiled Skia engine pixel-verified** (Bazel `//src/ports:fontations_support` + `SkSurfaces::Raster`, `860×360`) | **`11,103` changed px**: Light 14–15 px **`5,480` px** (`max_diff = 112`, `1.197×`), Dark 14–15 px **`5,623` px** (`max_diff = 140`, `1.151×`), **58 px Display bypass: `0` changed px (`1.0000×`)**; exact `unset == off` and `CLEARSTEM_OPTCOMP=auto == FREETYPE_PROPERTIES=auto` | **Verified Skia patch available** at [`patches/skia/0001-experimental-skia-fontations-optical-compensation.patch`](patches/skia/0001-experimental-skia-fontations-optical-compensation.patch). Proof: [`results/snapshots/skia_fontations_off_vs_auto.png`](results/snapshots/skia_fontations_off_vs_auto.png). |
| **Chromium / Chrome / Electron** (stock prebuilt binaries, tested on Chromium 159.0.8154.112) | Statically bundled Skia + Fontations (FreeType outline fallback removed) | **Unbuilt browser binary / integration-ready Skia patch** (stock binary empirically confirmed **`0` changed px**) | Stock binary: **`0` changed px** (even with `--disable-features=Fontations*`). Patched Chromium build: **not yet compiled**; requires applying our verified Skia patch inside Chromium's `third_party/skia`. | **Requires custom/distro Chromium rebuild** applying the verified Skia patch; no `LD_PRELOAD` workaround exists for stock Chromium binaries. |
| **Servo / Blitz / Linebender / Parley** | Native Rust `parley` + `skrifa` + `vello` / `swash` | **Rust crate integration-verified** (`cargo test --all-features`) | All Rust unit & integration suites passing, `0` steady-state heap allocs, cross-engine geometry + coverage-polish parity with FreeType `0005` | Direct dependency on `rust/clearstem` (`FontationsOptCompBridge` or `PgocPen`). |

---

## 2. Live Visual Verification Snapshots

### Mozilla Firefox 162.0.2 (Top: `OFF`, Bottom: `AUTO`, `LD_LIBRARY_PATH` → FreeType `0005`)
![Firefox 162.0.2 OFF vs AUTO](results/snapshots/firefox_162_off_vs_auto.png)

### Real Upstream Skia + Fontations Build (Top: `OFF`, Bottom: `AUTO`, `SkTypeface_Make_Fontations` + `SkCanvas`)
![Skia Fontations OFF vs AUTO](results/snapshots/skia_fontations_off_vs_auto.png)

---

## 3. Verified Skia + Fontations Integration Architecture

The exported patch [`patches/skia/0001-experimental-skia-fontations-optical-compensation.patch`](patches/skia/0001-experimental-skia-fontations-optical-compensation.patch) wires `clearstem::fontations_bridge` directly into upstream Skia's Fontations backend with zero `unsafe` code in Clearstem and zero external crate dependencies beyond Skia's own `@crates//:skrifa`:

1. **`src/ports/fontations/BUILD.bazel`:** Adds `rust_library(name = "clearstem_optcomp", ...)` depending only on `@crates//:skrifa` and links it into `bridge_rust_side`.
2. **`src/ports/fontations/src/ffi.rs` & `verbs_points_pen.rs`:**
   - Adds `coverage_auth: u8` to `BridgeScalerMetrics` and exports `polish_a8_mask(pixels, width, height, row_bytes, coverage_auth)`.
   - Uses a thread-local `FontationsOptCompBridge::from_env()` reading `CLEARSTEM_OPTCOMP` or `FREETYPE_PROPERTIES="smooth:optical-compensation=..."` (strictly `Off` by default with zero overhead).
   - Stage 1 wraps `VerbsPointsPen` via `bridge.draw_glyph(...)` using transform-aware `effective_ppem`, preserving `AdjustedMetrics` (`has_overlaps`, `advance_width`) verbatim.
3. **`src/ports/SkTypeface_fontations.cpp`:**
   - Computes transform-aware `effectivePpem` from `yScale` and `fRemainingMatrix`, records per-glyph `coverage_auth` under `fPathMutex`.
   - In `SkFontationsScalerContext::generateImage`, right after `generateImageFromPath`, calls `fontations_ffi::polish_a8_mask(...)` strictly for `SkMask::kA8_Format` masks when `coverage_auth > 0` (`0 px` padding, `0` atlas bleed, `1×` cache). Skipped for BW, LCD16, and ARGB32 masks.

### Honest Status for Chromium / Electron End Users
- **Today (without rebuilding Chromium):** Installing FreeType `0005` immediately improves **GTK4/Pango, Qt6, Kitty, WebKitGTK 6.0, and Mozilla Firefox 162+**, while **prebuilt stock Chromium/Electron binaries remain unchanged**.
- **For distro maintainers / Chromium builders:** Applying `0001-experimental-skia-fontations-optical-compensation.patch` to `third_party/skia` inside Chromium's build tree (wiring `clearstem_optcomp` into Chromium's `//third_party/skia/src/ports/fontations` GN rules matching the verified Bazel target) activates identical `CLEARSTEM_OPTCOMP=auto` / `FREETYPE_PROPERTIES` optical compensation inside Blink/Skia.
