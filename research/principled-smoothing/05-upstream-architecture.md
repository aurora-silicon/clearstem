# Phase 5: Upstream-Compatible Architecture & Maintainer Design Proposal

> **Deliverable 6:** Clean architectural separation of responsibilities across FreeType/Fontations (Skrifa), Cairo/GTK4/Qt6/Skia/WebRender, and Fontconfig/Desktop Environments — zero project-branded public APIs, predictable `1×` glyph-cache semantics, explicit opt-outs, and focused architectural questions ready for upstream maintainers.

---

## 1. Core Architectural Principle: Clean Separation of Concerns

Our ablations in Phases 2–4 prove that **no single layer can solve font smoothing alone cleanly**:
- Doing everything in the **compositor** (`A3_coverage_only`) cannot fix sub-pixel sampling shimmer or lost stroke contrast, and blurs edges (`ShH` drops from `0.511` to `0.484`).
- Doing everything in the **rasterizer** (`A5_pr13_macos_fit`) forces foreground color into the glyph cache (`5×` memory blowup) and breaks compositor independence.

The clean, upstream-first split assigns each physical phenomenon to the exact layer that owns it:

| Layer | Owns | Does **NOT** Own | Cache Key / Memory Impact |
|---|---|---|---|
| **1. Font Rasterizer** (`FreeType`, `Fontations/Skrifa`) | Geometry-derived optical stem compensation (`PGOC`, `G4`), optional continuous Y-alignment (`H2`), exact post-compensation outline CBox, pixel-aligned outline detection flag, zero-error horizontal advances | Foreground/background color, gamma blending, display PPI/EDID/panel type | **`1×` cache** (keyed only by `face, size, coords, subpixel_x, smoothing_strength`) |
| **2. Compositor / Toolkit** (`Cairo`, `GTK4 GSK`, `Qt6`, `Skia`, `WebRender`) | Foreground-luminance-coupled perceptual blending & contrast shaping (`C2`) on the single cached A8 mask; respecting per-font `opticalcompensation=none` opt-out; fractional glyph positioning | Outline emboldening heuristics, `OS/2` weight guesses, panel-model quirks | **`0` extra glyph atlas bytes** (LUT/shader evaluated per draw call by quantized `fg_lum`) |
| **3. Policy / Configuration** (`Fontconfig`, `xdg-desktop-portal`, DE settings) | Single user preference **`Font smoothing: Off / Light / Standard / Strong`** (`s ∈ {0.0, 0.5, 1.0, 1.5}`) + per-font `opticalcompensation` opt-out (`auto` / `none`) | Raw darkening break-points, manual gamma env vars, hardware presets | Static policy properties on `FcPattern` / portal setting |

---

## 2. Concrete Upstream Design per Subsystem

### 2.1 FreeType (`truetype`, `cff`, `autofitter`) & Fontations (`skrifa`)
- **Zero project-branded APIs & decomposed upstream landing:** Never propose a `FT_CLEARSTEM_*` or `FT_MACOS_*` API, and do **not** bundle `G4 + H2 + C2` into one monolithic pitch. Based on the methodological audit ([`06-methodological-audit.md`](06-methodological-audit.md)), prefer **minimal, independently reviewable increments**:
  - **FreeType:** Start maintainer discussion with the **simpler hydraulic-width + hole-clearance operator (`A9_simple_hyd_c2`: `w = 2|A|/P` + `c_eff`, ~50% less code, zero segment pairing)** behind existing `darken-params` / `FT_PARAM_TAG_STEM_DARKENING` abstractions, while presenting full H/V anisotropic segment pairing (`G4`) as an empirically quantified optional refinement (`-2.5 to -4.3 pp` overall hole loss, `-8.6 pp` on Thin/ExtraLight). Both run in $O(N)$ time with **verified `0` Stage-2 heap allocations** (`~2.9–3.1 µs/glyph`), uniform across TrueType (`glyf`), CFF, and CFF2, with exact post-embolden `cbox` updates.
  - **Pixel-aligned outline detection:** Evaluate `f_grid` at **face/strike level** (`0 / 936` false positives across 117 ordinary faces) rather than per-glyph (`5 / 16,224` = `0.03%` FPs on rectangular glyphs), backed by explicit `opticalcompensation=none` opt-outs for off-grid pixel sizes (`Unbroken @ 14 ppem`).
  - **Keep `H2` continuous Y-alignment separate & optional:** Audit Item 9 showed `H2` still exhibits up to `2.06 px` discrete per-`0.25 ppem` Y vertex jumps at `10–13 ppem` and requires callers to read `linearHoriAdvance` (`0.0002 px` error vs `0.508 px` rounded `horiAdvance`).
  - **Fontations (`skrifa`):** Fit cleanly inside `skrifa::outline::DrawSettings` (`OpticalCompensation { strength: f32, bypass_pixel_aligned: bool }`) using a caller-owned reusable scratch buffer (`~3 µs/glyph`, `0` heap allocations, identical mathematical law to FreeType).

### 2.2 Compositors & Toolkits (`Cairo`, `GTK4`, `Qt6`, `Skia`, `WebRender`)
- **Immediate P0 cross-toolkit fix (Qt6):** Align Qt6 `NativeRendering` (`QColorTrcLut` / `QFontEngineFT`) with Skia/GTK4/Cairo so TrueType glyphs receive consistent foreground-aware perceptual compositing rather than raw sRGB blending (eliminating the stark KDE vs GTK visual split).
- **Foreground-aware `C2` blending in the shader / blitter (highest single-layer impact):**
  - Factorial audit (`B8_pgoc_ship_lut` vs `A6_pgoc_c2`) proved that replacing fixed `γ = 1.8` `SkMaskGamma` LUT (which leaves `WoB/BoW = 1.48–1.53` and `Red/Green ΔE = 18.97`) with foreground-luminance-coupled blending (`γ_eff(L_fg) = 1.55 - 0.45·L_fg`, `c_eff(L_fg) = 0.20·(1 - L_fg)`) cuts unseen `WoB/BoW` to `1.23`, cuts `Red/Green ΔE` from `18.97 → 12.86`, and cuts 4-connected hole loss from `18.3% → 11.4%` at **`1×` glyph cache**. *(Note: `C2` is still a perceptual compromise vs `γ = 2.2` linear light; toolkits targeting strict HDR/wide-gamut chromatic accuracy should also evaluate linear-light blending + calibrated geometry compensation.)*
  - In GPU compositors (GTK4 GSK, Qt6 QRhi, Skia Ganesh/Graphite, Firefox WebRender), `γ_eff` and `c_eff` are two scalar uniforms per text draw call — zero extra textures, zero atlas expansion.
- **Propagate per-font opt-out end-to-end:** Check `opticalcompensation == "none"` (from `FcPattern` / `cairo_font_options_t` / `QFont`) to disable **both** rasterizer geometry compensation *and* compositor contrast/gamma warping on opted-out fonts (e.g., `Unbroken`, `Terminus`, custom pixel/bitmap-intent designs), while keeping normal grayscale antialiasing intact.
- **Independent upstream Cairo hygiene fixes (already prepared in PRs #6 & #7):**
  - LCD filter bounding-box expansion (submit independently upstream).
  - Hinted outline internal ink-bounds expansion while preserving public metrics (discuss collaboratively in Cairo `#987` / `!686`).

### 2.3 Fontconfig & Desktop Environments (`GNOME`, `KDE Plasma`, `Niri/Wayland`)
- **Single user-facing setting:**
  ```text
  Font smoothing:  [ Off | Light | Standard | Strong ]
  ```
  Exposed via `org.freedesktop.portal.Settings` (`org.freedesktop.appearance.font-smoothing` or equivalent) and mirrored to Fontconfig (`<edit name="opticalcompensation">`).
- **Zero hardware/panel knobs in the core algorithm:** No `lcd`, `oled`, `retina`, `1080p`, or EDID switches in the smoothing math. Because PGOC depends solely on physical rasterized glyph geometry (`w_x, w_y, c_eff, ppem`), a 14 pt font at 1× (14 ppem) vs 2× HiDPI (28 ppem) automatically receives the right resolution-aware compensation!
- **Explicit per-font Fontconfig opt-out policy:**
  ```xml
  <match target="font">
    <test name="family"><string>Unbroken</string></test>
    <edit name="opticalcompensation" mode="assign"><string>none</string></edit>
  </match>
  ```

---

## 3. Focused Questions for Upstream Maintainers

Before opening external upstream MRs/issues (none submitted without explicit approval), these five concrete technical questions should guide upstream discussion:

1. **FreeType maintainers:** Would FreeType accept a generic, format-agnostic geometry-aware stem compensation mode (reading scaled stroke width & interior counter clearance from the outline in $O(N)$ scratch memory) behind an opt-in module property — unifying `truetype`, `cff`, and `autofitter` darkening under one smooth curve without `OS/2 usWeightClass` guesses?
2. **FreeType autofitter maintainers:** Is there interest in an opt-in continuous Y-alignment factor (`0..1` blend between unhinted and `FT_LOAD_TARGET_LIGHT` Y-coordinates with unmodified `linearHoriAdvance`) to eliminate the binary `hintnone` vs `hintslight` transition cliff at `14–22 ppem`?
3. **Fontconfig / Cairo / Pango / GTK4 / Qt6 maintainers:** What is the preferred standardized property name and value domain (e.g., `opticalcompensation = auto | none | light | standard | strong`) so that per-font opt-outs (such as pixel-aligned vector fonts) reliably suppress *both* outline stem compensation and compositor contrast/gamma LUTs end-to-end?
4. **Skia / GTK4 / Qt6 compositor maintainers:** Given empirical evidence that fixed `γ = 1.8` blending leaves `WoB/BoW ≈ 1.43–1.47` while foreground-coupled perceptual gamma (`γ_eff(L_fg)`) cuts polarity asymmetry in half at `1×` glyph-cache cost, would toolkits consider parameterizing their mask-gamma shader/LUT by foreground luminance?
5. **Fontations (`skrifa`) maintainers:** Would `skrifa` consider standardizing an optional, reusable-scratch-buffer geometry-aware optical compensation pass alongside `ftgrays`/`zeno` so Rust/Chromium and FreeType desktop stacks converge on consistent rendering?
