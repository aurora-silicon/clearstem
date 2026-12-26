# Phase 2: Source-Grounded Trace of Modern Chromium/Electron Text Rendering on Linux (Blink → Skia → Fontations/Skrifa)

## 0. Upstream Snapshots & Local Environment Verified

Every symbol, line number, and behavior in this report was verified directly against the following pinned upstream commits and local artifacts (copied under `/tmp/fontations-research/upstream-src/`):

| Component | Exact Ref / Version | Commit Date (UTC) | Upstream URL |
| :--- | :--- | :--- | :--- |
| **Chromium (`chromium/src`)** | `0334f09162d22f0c8baed410af8e064573cae829` | 2026-12-26 15:01:35Z | `https://github.com/chromium/chromium/tree/0334f09162d22f0c8baed410af8e064573cae829` |
| **Skia (`google/skia`)** | `21dc7d41d8e010f4cee892b8d38c4e311c440bd2` | 2026-12-25 05:53:21Z | `https://github.com/google/skia/tree/21dc7d41d8e010f4cee892b8d38c4e311c440bd2` |
| **Fontations (`googlefonts/fontations`)** | `47dc906e3a90de658fb91de56c12771ee08fd72b` (`skrifa 0.50.0`, `read-fonts 0.47.0`) | 2026-12-24 20:27:51Z | `https://github.com/googlefonts/fontations/tree/47dc906e3a90de658fb91de56c12771ee08fd72b` |
| **Chromium vendored Rust crates** | `skrifa = "0.50.0"` (`features = ["type1"]`), `read_fonts v0_47`, `font_types v0_12` | Matches HEAD | `chromium/skia/BUILD.gn:48-52`, `chromium/third_party/rust/chromium_crates_io/Cargo.toml:196-198` |
| **Local system Chromium** | `Chromium 159.0.8154.112 Omarchy` | — | Local binary (`chromium --version`) |
| **Local cargo crate cache** | `skrifa-0.50.0`, `read-fonts-0.47.0` | Matches Chromium HEAD | `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/` |

> **Executive Headline — Current Rollout Status on Linux (Late 2026 / Chromium 159+):**
> The migration from FreeType to Fontations on Linux is **complete and unconditional** in upstream Chromium HEAD for **both system fonts and web fonts**—and even Fontconfig's own font indexing is switched to Fontations via `FC_FONTATIONS=1`. The legacy `FontationsLinuxSystemFonts` / `FontationsFontBackend` feature flags and `skia/ext/fontations_feature.{h,cc}` have been **deleted** from Chromium. The only remaining Fontations toggle in `chrome/browser/about_flags.cc` is `pdf-enable-fontations` (`chrome_pdf::features::kPdfEnableFontations`) for PDFium. FreeType (`enable_freetype`) remains compiled into Skia solely as a build-time dependency for PDFium/custom empty font manager fallback (`skia/BUILD.gn:430-440`), not for Blink/Linux text rendering.

---

## 1. End-to-End Pipeline Architecture

```
Fontconfig (FC_FONTATIONS=1 set in ContentMainRunnerImpl::Initialize)
  │
  ├─► Browser Process: FontServiceApp (Mojo) ──► gfx::GetFontRenderParams()
  │     • MatchFamilyName (SkFontConfigInterface::GetSingletonDirectInterface)
  │     • FallbackFontForCharacter (gfx::GetFallbackFontForChar)
  │     • FontRenderStyleForStrike (per-family Fontconfig <match> rules)
  │     • OpenStream (FD passed to renderer, mmap'd in FontLoader)
  │
  └─► Renderer Process (Blink)
        1. Font Selection:
           • System fonts: FontCache::MatchFamilyStyle() → skia::DefaultFontMgr()
             (= SkFontMgr_New_FCI(FontLoader, SkFontScanner_Make_Fontations()))
             → SkTypeface_FCI (SkTypeface_proxy) wrapping SkTypeface_Fontations
           • Fallback by FCI ID/filename: sktypeface_factory.cc → SkFontMgr_New_Fontations_Empty()
           • Web fonts (@font-face): WebFontTypefaceFactory::CreateTypeface()
             → SkTypeface_Make_Fontations(data, SkFontArguments())
        2. Style Resolution:
           • System fonts: FontPlatformData::QuerySystemRenderStyle() → FontService Mojo IPC
           • Web fonts: empty family_ → skips Fontconfig per-family rules; uses global
             WebFontRenderStyle::GetDefault() (from WebViewImpl / RendererPreferences)
           • FontPlatformData::CreateSkFont() → WebFontRenderStyle::ApplyToSkFont()
        3. Shaping (HarfBuzz / HarfRust):
           • HarfBuzzFace::GetGlyphHorizontalAdvance(s) → SkFontGetGlyphWidthForHarfBuzz()
             → SkStrikeRef (from SkStrikeSpec::MakeCanonicalized) → SkFontationsScalerContext
        4. Glyph Rasterization & Caching (Skia):
           • SkStrikeCache::findOrCreateStrike(SkStrikeSpec) keyed by SkDescriptor(SkScalerContextRec)
           • SkScalerContext::PreprocessRec() → SkTypeface_Fontations::onFilterRec()
           • SkFontationsScalerContext (C++) ◄──cxx FFI──► skia/src/ports/fontations/src/*.rs ──► skrifa 0.50
             • HintingInstance (glyf bytecode / CFF-CFF2 / autohint / mono for tricky fonts)
             • VerbsPointsPen → SkPath (winding)
           • SkScalerContext::GenerateImageFromPath() (C++)
             • SkStrokeRec synthetic bold (if kEmbolden_Flag → rec->useStrokeForFakeBold())
             • skcpu::Draw::drawPath() → SkScan::AntiFillPath() → SkA8Blitter
             • LCD16: 4xH supersampling + 12-tap Gaussian FIR (pack4xHToMask) + SkMaskGamma LUT (R,G,B)
             • A8: direct coverage + SkMaskGamma LUT (fG) [ACTIVE in Fontations even without SK_GAMMA_APPLY_TO_A8!]
        5. Final Compositing:
           • CPU: skcpu::Draw::paintMasks() → SkBlitter::Choose() / SkRasterPipelineBlitter
           • GPU (Ganesh): SubRunContainer (DirectMaskSubRun) → GrAtlasManager → AtlasTextOp
           • GPU (Graphite): SubRunContainer → TextAtlasManager → BitmapTextRenderStep
```

---

## 2. Stage-by-Stage Source Trace

### 2.1 Fontconfig Initialization, Matching & `SkFontMgr` / `SkTypeface` Creation

1. **Fontconfig Fontations Indexing (`FC_FONTATIONS=1`):**
   - `content/app/content_main_runner_impl.cc:1111-1119`: In the browser process (`process_type.empty()`), prior to thread creation on `IS_LINUX || IS_CHROMEOS`, Chromium executes `environment->SetVar("FC_FONTATIONS", "1");` so libfontconfig itself uses Fontations instead of FreeType for font indexing. Confirmed by comment in `ui/gfx/linux/fontconfig_util.cc:48-52`.
   - `ui/gfx/linux/fontconfig_util.cc:54-83`: `GlobalFontConfig` calls `FcInit()`, holds a reference to `FcConfigGetCurrent()`, and disables background rescanning (`FcConfigSetRescanInterval(fc_config_, 0)`).
   - `skia/config/SkUserConfig.h:174`: Defines `SK_FONT_CONFIG_INTERFACE_ONLY_ALLOW_SFNT_FONTS`; `ui/gfx/font_render_params_linux.cc:146-147` similarly restricts Fontconfig queries with `FC_SCALABLE = FcTrue` and `FC_FONT_WRAPPER = "SFNT"`.

2. **Browser ↔ Renderer Sandboxed Font Service (`FontServiceApp` & `FontLoader`):**
   - In the browser process, `components/services/font/font_service_app.cc:92-190` implements `font_service::mojom::FontService`:
     - `MatchFamilyName()` (`:92-154`) calls `SkFontConfigInterface::GetSingletonDirectInterface()->matchFamilyName(...)`, caches up to `kCacheFontFamilyMaxSize = 3000` results, and returns a `FontIdentity` (path ID + TTC index + style).
     - `OpenStream()` (`:156-165`) opens the font file descriptor on disk and sends the `base::File` handle over Mojo.
     - `FallbackFontForCharacter()` (`:167-186`) delegates to `gfx::GetFallbackFontForChar()`.
     - `FontRenderStyleForStrike()` (`:188-219`) runs `gfx::GetFontRenderParams()` for a specific `(family, size, is_bold, is_italic, device_scale_factor)`.
   - In the renderer process, `components/services/font/public/cpp/font_loader.cc:45-87` (`font_service::FontLoader`, subclassing `SkFontConfigInterface`) is installed as `SkFontConfigInterface::RefGlobal()`. It memory-maps font FDs returned by `OpenStream` (`mapped_font_files_`) and caches up to `kMaxTypefacesCached = 42` `SkTypeface`s.

3. **Skia `SkFontMgr` Creation (`Fontations` Unconditional on Linux):**
   - `skia/ext/font_utils.cc:88-93` (`skia::fontmgr_factory()`):
     ```cpp
     #elif BUILDFLAG(IS_CHROMEOS) || BUILDFLAG(IS_LINUX)
       sk_sp<SkFontConfigInterface> fci(SkFontConfigInterface::RefGlobal());
       return fci ? SkFontMgr_New_FCI(std::move(fci),
                                      SkFontScanner_Make_Fontations())
                  : nullptr;
     ```
     Notice that Android (`:75-85`) and Fuchsia (`:94-98`) also unconditionally pass `SkFontScanner_Make_Fontations()`.
   - `skia/src/ports/SkFontMgr_FontConfigInterface.cpp:173-209` (`SkFontMgr_FCI::onMatchFamilyStyle()`):
     - Queries `fFCI->matchFamilyName(...)` for a `FontIdentity`.
     - Calls `fScanner->MakeFromStream(fFCI->openStream(identity), SkFontArguments().setCollectionIndex(identity.fTTCIndex))`.
     - `SkFontScanner_Fontations::MakeFromStream()` (`skia/src/ports/SkFontScanner_fontations.cpp:207-210`) invokes `SkTypeface_Fontations::MakeFromStream()`.
     - Wraps the resulting `SkTypeface_Fontations` in `SkTypeface_FCI` (`skia/src/ports/SkFontConfigTypeface.h:18-92`, inheriting `SkTypeface_proxy`), which forwards `onCreateScalerContext` to `SkTypeface_Fontations::onCreateScalerContextAsProxyTypeface()` (`skia/src/ports/SkTypeface_fontations.cpp:1049-1057`).
   - **Character Fallback & Direct Filename Creation:**
     - `third_party/blink/renderer/platform/fonts/linux/font_cache_linux.cc:62-192` (`FontCache::PlatformFallbackFontForCharacter`) queries `GetSandboxSupport()->GetFallbackFontForCharacter()`, constructs `FontFaceCreationParams(filepath, fci_id, ttc_index)`, and calls `FontCache::CreateTypeface()` (`third_party/blink/renderer/platform/fonts/skia/font_cache_skia.cc:261-280`).
     - `third_party/blink/renderer/platform/fonts/skia/sktypeface_factory.cc:19-44`:
       - `CreateSkTypefaceFromFontConfigInterfaceIdAndTtcIndex()` calls `fci->makeTypeface(font_identity, SkFontMgr_New_Fontations_Empty())`.
       - `CreateSkTypefaceFromFilenameAndTtcIndex()` calls `SkFontMgr_New_Fontations_Empty()->makeFromFile(...)`.
   - **Web Fonts (`@font-face`):**
     - `third_party/blink/renderer/platform/fonts/web_font_typeface_factory.cc:47-59` (`MakeTypefaceDefaultFontMgr`):
       ```cpp
       #if !(BUILDFLAG(IS_WIN) || BUILDFLAG(IS_APPLE))
         return SkTypeface_Make_Fontations(data, SkFontArguments());
       #endif
       ```
     - All web fonts on Linux—conventional TrueType/OpenType, variable fonts, CFF2, avar2, COLRv0/v1, CBDT/CBLC, and sbix—are instantiated directly via `SkTypeface_Make_Fontations(data, SkFontArguments())` (`web_font_typeface_factory.cc:131-208`).
     - Crucially, `FontCustomPlatformData::GetFontPlatformData()` (`third_party/blink/renderer/platform/fonts/font_custom_platform_data.cc:420-424`) passes an **empty family string (`std::string()`)** to `FontPlatformData`.

### 2.2 HarfBuzz / HarfRust Shaping Interaction with Skia

- `third_party/blink/renderer/platform/fonts/font_platform_data.cc:173-180`: `FontPlatformData::GetHarfBuzzFace()` lazily instantiates a `HarfBuzzFace` (switching between C++ HarfBuzz and Rust HarfRust based on `hb_shim::IsHarfRustEnabled()`).
- `third_party/blink/renderer/platform/fonts/shaping/harfbuzz_face.cc:524-552`: Both `BackendTraits<false>` (HarfBuzz) and `BackendTraits<true>` (HarfRust) register Blink's `GetGlyphHorizontalAdvance` / `GetGlyphHorizontalAdvances` callbacks, which delegate to `SkFontGetGlyphWidthForHarfBuzz()` (`third_party/blink/renderer/platform/fonts/skia/skia_text_metrics.cc:18-97`).
- `SkFontGetGlyphWidthForHarfBuzz()` queries `hb_font_data->EnsureStrikeRef()` (an `SkStrikeRef` backed by `SkStrikeSpec::MakeCanonicalized()` in `skia/src/core/SkStrikeSpec.cpp:69-88`, which uses default `SkSurfaceProps()` with `kUnknown_SkPixelGeometry`).
  - If `!font.isSubpixel()`, advances are rounded to integer pixels (`SkScalarRoundToInt` / `SkScalarRoundToScalar`, `skia_text_metrics.cc:32-34, 82-95`).
  - Because `SkStrikeSpec::MakeCanonicalized` uses `kUnknown_SkPixelGeometry`, Skia historically downgraded `SkFontHinting::kFull` to `kNormal` during shaping while keeping `kFull` (`SmoothMode::Lcd`) on opaque LCD surfaces—causing shaping/painting mismatch fixed recently in `crbug.com/472679086` (see §4).

---

## 3. Inside `SkFontationsScalerContext`: Rust/Skrifa vs C++/Skia Split

### 3.1 What Runs in Rust (`skia/src/ports/fontations/src/` + `skrifa 0.50.0`)

1. **Typeface Initialization (`SkTypeface_Fontations::MakeFromData`, `SkTypeface_fontations.cpp:146-214`):**
   - Wraps the `SkData` byte slice in `BridgeFontRef` (`read_fonts::FontRef`), builds `BridgeMappingIndex` (cmap acceleration), resolves variation coordinates into `BridgeNormalizedCoords`, builds `BridgeOutlineCollection` (`skrifa::outline::OutlineGlyphCollection`), allocates a lazy `OnceLock<GlyphStyles>` (`BridgeGlyphStyles`) for autohinting, and resolves CPAL color palettes.

2. **Hinting Instance Creation (`SkFontationsScalerContext` ctor, `SkTypeface_fontations.cpp:299-413` → `skia/src/ports/fontations/src/hinting.rs:41-129`):**
   - `fRec.computeMatrices(PreMatrixScale::kVertical, &fScale, &fRemainingMatrix)` decomposes the total text+device matrix into uniform vertical ppem scale `fScale.y()` (passed to Skrifa) and `fRemainingMatrix` (horizontal scale, skew, rotation—applied later to `SkPath` in C++).
   - **Linear metrics override for CFF/CFF2 (`SkTypeface_fontations.cpp:314-322`):**
     When `!fDoLinearMetrics && !forceAutoHinting`, if `outline_format(*fOutlines)` is `OutlineFormat::Cff` or `OutlineFormat::Cff2`, Skia forces `fDoLinearMetrics = true`. Rationale: Skrifa's CFF/CFF2 hinter only adjusts vertical stems and never adjusts horizontal advance widths, whereas `AdjustedMetrics::advance_width` rounds advances to integers whenever hinting is active; forcing linear metrics preserves fractional CFF/CFF2 advances unless autohinting is forced.
   - **Hinting engine selection (`hinting.rs:79-97`):**
     - `AutoHintingControl::ForceForGlyf` (used by `SkFontHinting::kSlight`) when `OutlineGlyphFormat::Glyf` → `Engine::Auto(Some(glyph_styles))`. For CFF/CFF2 under `kSlight`, falls through to `Engine::AutoFallback` → `Engine::Interpreter` (matching FreeType's `ftobjs.c:1001`, which does not force-autohint CFF in light mode!).
     - `AutoHintingControl::ForceForGlyfAndCff` (when `kForceAutohinting_Flag` / Fontconfig `autohint=true` is set) → `Engine::Auto(Some(glyph_styles))` for both `glyf` and `CFF`/`CFF2`.
     - `AutoHintingControl::ForceOff` (Android framework default only) → `Engine::Interpreter`.
     - `AutoHintingControl::Fallback` (default for `kNormal`/`kFull` on Linux) → `Engine::AutoFallback`: calls `OutlineGlyphCollection::prefer_interpreter()` (`skrifa/src/outline/mod.rs:711-717`). CFF/CFF2 always use `Engine::Interpreter`; TrueType (`glyf`) uses the TrueType bytecode interpreter if `fpgm` or `prep` is non-empty, otherwise falls back to `Engine::Auto(None)`.
   - **Hinting target (`hinting.rs:51-69`):**
     Always sets `Target::Smooth { mode, symmetric_rendering: true, preserve_linear_metrics: false }` for AA modes, or `HintingMode::Strong` (`Target::Mono`) for `kBW_Format` and tricky fonts.
   - **Inside Skrifa (`skrifa/src/outline/hint.rs:344-456`):**
     - **`glyf` bytecode interpreter (`HinterKind::Glyf`):** `FreeTypeScaler::hinted()` executes TrueType `fpgm`/`prep`/glyph bytecode instructions with FreeType v40-compatible ClearType semantics (`symmetric_rendering: true`, fixed-point rounded ppem per `fontations#1544`), emitting quadratic/line segments and rounding `advance_width`.
     - **`CFF`/`CFF2` hinter (`HinterKind::Cff`):** `skrifa/src/outline/cff/mod.rs` + `cff/hint.rs` evaluates PostScript Type 2 charstrings through `HintingSink`, snapping horizontal stem hints to blue zones (`HintState`) vertically only, emitting cubic/line segments.
     - **Autohinter (`HinterKind::Auto`):** `skrifa/src/outline/autohint/instance.rs` runs a FreeType-ported script/style-aware autohinter (`GlyphStyles`, `UnscaledStyleMetricsSet`, `hint_outline()`) supporting `glyf`, `CFF`, `CFF2`, and `VARC`. In `SmoothMode::Light` (`is_light == true`), it snaps vertically only and preserves linear horizontal metrics (`instance.rs:285-327`).

3. **Outline Extraction (`SkFontationsScalerContext::generatePathForGlyphId`, `SkTypeface_fontations.cpp:432-463` → `verbs_points_pen.rs:124-166`):**
   - Calls `fontations_ffi::get_path_verbs_points(...)` → `glyph.draw(DrawSettings::hinted(instance, false) | DrawSettings::unhinted(...), &mut VerbsPointsPen)`.
   - `VerbsPointsPen` flips Y (`-y`) and packs verbs (`MoveTo=0, LineTo=1, QuadTo=2, CubicTo=4, Close=5`) and `FfiPoint`s into reusable buffers (`PATH_EXTRACTION_RESERVE = 150`, protected by `fPathMutex` for COLRv1 drawable thread safety per `crbug.com/390889644`).
   - Returns `SkPath::Make(..., SkPathFillType::kWinding)` directly—**intentionally skipping `PathOps::Simplify`** even when `scalerMetrics.has_overlaps` is true (`SkTypeface_fontations.cpp:453-457`, referencing `issues.skia.org/345178242`).
   - Color/bitmap glyphs: COLRv0/v1 paint graphs are walked in Rust (`draw_colr_glyph`) calling back into C++ `ColorPainter` (`SkCanvas`); CBDT/CBLC/sbix/EBDT bitmap payloads are extracted in Rust (`bitmap.rs`) and decoded/blitted via Skia codecs/canvas in C++.

### 3.2 What Runs in C++/Skia (`SkScalerContext`, `SkDraw`, `SkStrike`, Ganesh/Graphite)

1. **Path Transformation & Synthetic Emboldening (`SkScalerContext::internalGetPath`, `skia/src/core/SkScalerContext.cpp:902-983`):**
   - `SkFontationsScalerContext::generatePathImpl()` (`SkTypeface_fontations.cpp:855-866`) applies `fRemainingMatrix` (skew for synthetic italic `-1/4`, horizontal scale, rotation).
   - `SkScalerContext::internalGetPath()` offsets the path by subpixel `(dx, dy)` (`kSubpixelPositioning_Flag`, 2-bit X/Y subpixel quantization in `SkPackedGlyphID`).
   - **Synthetic Bold (`fakeBold`):** Because `SkTypeface_Fontations::onFilterRec()` unconditionally calls `rec->useStrokeForFakeBold()` (`SkTypeface_fontations.cpp:260`), `kEmbolden_Flag` is cleared and replaced with `kFrameAndFill_Flag` + `fFrameWidth = fTextSize * SkFloatInterpFunc(fTextSize, kStdFakeBoldInterpKeys, kStdFakeBoldInterpValues)` (`SkScalerContext.cpp:1132-1155`). `internalGetPath()` then expands the outline in user space using `SkStrokeRec::applyToPath()`.
     - *Historical FreeType contrast:* Chromium defines `#define SK_USE_FREETYPE_EMBOLDEN` in `skia/config/SkUserConfig.h:95`, which caused `SkTypeface_FreeType::onFilterRec()` (`SkFontHost_FreeType.cpp:837-839`) to skip `useStrokeForFakeBold()` and instead run `FT_Outline_Embolden()` with `strength = y_scale * upem / 24` (`SkFontHost_FreeType.cpp:1819-1834`). **Under Fontations, `SK_USE_FREETYPE_EMBOLDEN` is completely ignored—synthetic bold always uses Skia's `SkStrokeRec`!**

2. **Rasterization (`SkFontationsScalerContext::generateImage` → `SkScalerContext::GenerateImageFromPath`, `SkScalerContext.cpp:587-696`):**
   - Unlike FreeType (which rasterized bitmaps internally via `FT_Render_Glyph` using FreeType's smooth rasterizer and 3x 5-tap LCD filter), Fontations **always hands an `SkPath` to Skia's own CPU path rasterizer**:
     ```cpp
     skcpu::Draw draw;
     draw.fBlitterChooser = SkA8Blitter_Choose;
     draw.fDst = dst;
     draw.fRC = &clip;
     draw.fCTM = &matrix;
     draw.drawPath(*pathToUse, paint, nullptr);
     ```
   - `skcpu::Draw::drawPath()` (`skia/src/core/SkDraw.cpp:934-939`) dispatches to `SkScan::AntiFillPath` (analytical supersampled coverage scan-converter) for AA/LCD or `SkScan::FillPath` for `kBW_Format`.
   - **Mask Format Post-Processing (`SkScalerContext.cpp:620-693`):**
     - `kBW_Format`: `packA8ToA1()` thresholds coverage at `byte >> 7` (no gamma LUT).
     - `kA8_Format`: `SkTypeface_Fontations::onFilterRec()` strips `kGenA8FromLCD_Flag` (`SkTypeface_fontations.cpp:266`, per `issues.skia.org/issues/396360753`), so `fromLCD` is `false`. If `maskPreBlend.isApplicable()`, Skia runs **`applyLUTToA8Mask(dstMask, maskPreBlend.fG)`** (`SkScalerContext.cpp:684-685`).
     - `kLCD16_Format`: Chromium does **NOT** define `SK_USE_LCD_TEXT_3X_FILTER` in `skia/BUILD.gn` or `SkUserConfig.h`. Therefore Skia rasterizes the path at **4x horizontal supersampling** (`samplesPerPixel = 4`) and filters it through **`pack4xHToMask()`** (`SkScalerContext.cpp:365-471`)—a 12-tap Gaussian FIR filter (`coefficients[3][12]` spanning 3 pixels) followed by per-channel `SkMaskGamma` LUTs (`maskPreBlend.fR[r]`, `fG[g]`, `fB[b]`) packed into RGB565 (`SkPack888ToRGB16`). *(If `SK_USE_LCD_TEXT_3X_FILTER` were defined, Skia would instead use `pack3xHToMask()` with FreeType's 5-tap filter `{0x08, 0x4D, 0x56, 0x4D, 0x08}`, `SkScalerContext.cpp:473-553`.)*

3. **Glyph Cache Keys (`SkStrike` / `SkDescriptor` / `SkScalerContextRec`):**
   - `SkStrikeCache::findOrCreateStrike(const SkStrikeSpec&)` (`skia/src/core/SkStrikeCache.cpp:40-48`) keys strikes by an `SkDescriptor` containing a dense `SkScalerContextRec` (`skia/src/core/SkScalerContext.h:70-150`) plus flattened `SkPathEffect` / `SkMaskFilter` (`SkScalerContext.cpp:1360-1384`).
   - Key fields in `SkScalerContextRec` that split strike cache entries: `fTypefaceID`, `fTextSize`, `fPreScaleX`, `fPreSkewX`, `fPost2x2[2][2]` (relaxed to 1/1024 precision via `sk_relax`), `fFrameWidth`/`fMiterLimit`/`fStrokeJoin`/`fStrokeCap`, `fForegroundColor` (for COLR), `fLumBits` (canonicalized 3-bit/channel paint luminance from `SkTMaskGamma<3,3,3>`), `fDeviceGamma` (2.6 fixed-point), `fContrast` (0.8 fixed-point), `fMaskFormat`, and `fFlags` (hinting, LCD BGR/vertical, subpixel, autohint, linear metrics, baseline snap, embedded bitmaps).
   - Inside an `SkStrike`, individual glyphs are keyed by `SkPackedGlyphID` (16-bit glyph ID + 2-bit subpixel X + 2-bit subpixel Y).

4. **Final Compositing (CPU vs GPU Ganesh vs GPU Graphite):**
   - **CPU (`skcpu::Draw::paintMasks`, `skia/src/core/SkDraw_text.cpp:54-129`):** Selects an `SkBlitter` (`SkBlitter::Choose` → `SkRasterPipelineBlitter`) and calls `blitter->blitMask(mask, bounds)` (or `drawSprite` for `kARGB32_Format` color glyphs). Because `SkMaskGamma` was already baked into the glyph mask, the blitter performs standard linear-in-gamma-space alpha/LCD blending.
   - **GPU Ganesh (`src/text/gpu/SubRunContainer.cpp`, `src/gpu/ganesh/ops/AtlasTextOp.cpp`):** Normal text creates a `DirectMaskSubRun` (`SubRunContainer.cpp:735-759`) whose `SkStrikeSpec` uses `Device::strikeDeviceInfo()` (`ganesh/Device.cpp:1388-1390`, forwarding `surfaceProps()` and `scalerContextFlags()`). Glyphs are rasterized **on CPU** by `SkFontationsScalerContext::generateImage()` (with `SkMaskGamma` baked in!), uploaded to a `GrDrawOpAtlas` (`GrAtlasManager`), and drawn as textured quads via `AtlasTextOp` (dual-source blending for LCD16 / standard alpha blend for A8). Only **SDF text** (`make_sdft_strike_spec`, `SubRunContainer.cpp:1454-1491`) passes `SkScalerContextFlags::kNone` and applies gamma in the fragment shader—where A8 SDF gamma correction IS gated by `#if defined(SK_GAMMA_APPLY_TO_A8)` (`AtlasTextOp.cpp:782-790`), meaning it is **OFF** for A8 SDF on Linux!
   - **GPU Graphite (`src/gpu/graphite/Device.cpp:684-686`, `src/gpu/graphite/render/BitmapTextRenderStep.cpp`):** Identical CPU-side `SkFontationsScalerContext` mask generation into `TextAtlasManager`, drawn via `BitmapTextRenderStep` (`MaskFormat::kA8` or `MaskFormat::kA565` LCD dual-source coverage).

---

## 4. Fontconfig Hinting, Antialiasing & Subpixel Propagation Table

### Step 1: Fontconfig → `gfx::FontRenderParams` (`ui/gfx/linux/fontconfig_util.cc:282-316`, `ui/gfx/font_render_params_linux.cc:227-313`)

1. Starts from desktop toolkit defaults (`ui::LinuxUi::instance()->GetDefaultFontRenderParams()`, e.g., GTK/Qt settings), then lets `QueryFontconfig()` override with matched `FcPattern` properties (`FC_ANTIALIAS`, `FC_AUTOHINT`, `FC_EMBEDDED_BITMAP`, `FC_HINTING` + `FC_HINT_STYLE`, `FC_RGBA`).
2. `params.subpixel_positioning = ShouldUseSubpixelPositioning(params.antialiasing, device_scale_factor)` (`font_render_params_linux.cc:82-96`):
   - On Linux (`!IS_CHROMEOS`): **`true` whenever `antialiasing && device_scale_factor > 1.0f`** (unless `--disable-font-subpixel-positioning` is set).
   - On ChromeOS: `true` only for fractional scale factors.
3. **Critical hinting overrides in `gfx::GetFontRenderParams()` (`font_render_params_linux.cc:278-298`):**
   - If `!params.antialiasing` → forces `params.hinting = HINTING_FULL` (matching Cairo) and `subpixel_rendering = SUBPIXEL_RENDERING_NONE`.
   - Else if `params.subpixel_positioning` (e.g., HiDPI `> 1x` on Linux):
     - If `features::kSlightHintingWithSubpixelPositioning` is enabled (**ENABLED BY DEFAULT** on Linux at `ui/gfx/switches.cc:81-82`), caps hinting at `std::min(params.hinting, HINTING_SLIGHT)` (preserving vertical-only slight hinting at HiDPI).
     - If disabled (via `--disable-features=SlightHintingWithSubpixelPositioning`), drops hinting to `HINTING_NONE`.

### Step 2: System Fonts vs Web Fonts in Blink

- **System fonts:** `FontPlatformData::QuerySystemRenderStyle()` (`third_party/blink/renderer/platform/fonts/font_platform_data.cc:205-236`) sends `(family, text_size, is_bold, is_italic, DeviceScaleFactor)` over Mojo to `FontServiceApp::FontRenderStyleForStrike()`, receiving per-family Fontconfig results (`HINTING_NONE=0, SLIGHT=1, MEDIUM=2, FULL=3`).
- **Web fonts (`@font-face`):** `family` is `""` (`font_custom_platform_data.cc:421`), so `QuerySystemRenderStyle()` **skips the Fontconfig IPC** and uses only `WebFontRenderStyle::GetDefault()`, which was populated from `WebViewImpl` global `RendererPreferences` (`third_party/blink/renderer/core/exported/web_view_impl.cc:3776-3785`, queried from Fontconfig with an empty family pattern). **Consequence:** Per-family Fontconfig `<match>` rules never affect `@font-face` web fonts in Chromium.
- **CSS override:** `text-rendering: geometricPrecision` (`font_platform_data.cc:226-231`) forces `use_subpixel_positioning = true`, `use_hinting = false`, `hint_style = 0` (`kNone`) whenever AA is enabled.

### Step 3: Blink `WebFontRenderStyle::ApplyToSkFont()` → Skia → Skrifa

In `third_party/blink/renderer/platform/fonts/web_font_render_style.cc:93-122`:
- **Recent upstream change (`crbug.com/472679086`, lines 95-105):** Blink maps **`SkFontHinting::kFull` → `SkFontHinting::kNormal`** when calling `font->setHinting(...)` (so shaping via `MakeCanonicalized()` and opaque LCD surfaces use identical hinting!), while still checking the original `sk_hint_style != SkFontHinting::kFull` to decide `force_subpixel_positioning` (preserving integer glyph positioning at 1x scale when full hinting is requested).
- `font->setForceAutoHinting(use_auto_hint)` sets `SkScalerContext::kForceAutohinting_Flag`.
- `font->setSubpixel(force_subpixel_positioning || use_subpixel_positioning)` enables subpixel positioning for all AA text except `hintfull` at 1x scale (and web tests).
- `font->setLinearMetrics(use_subpixel_positioning == 1)` sets `kLinearMetrics_Flag` (primarily at HiDPI `> 1x`).

### Complete Mapping Table (Fontconfig → Skrifa `HintingOptions`)

| Fontconfig Setting | `FontRenderParams::Hinting` (at 1x / >1x) | `SkFontHinting` after `ApplyToSkFont` & `onFilterRec` | `SkFontationsScalerContext` → `make_hinting_instance` (`hinting.rs`) | Skrifa `Engine` & `Target` |
| :--- | :--- | :--- | :--- | :--- |
| `antialias=false` | `HINTING_FULL` (forced) | `kFull` (collapsed to `kNormal` in `ApplyToSkFont` / `onFilterRec`, ignored for `kBW_Format` unless `kNone`) | `make_mono_hinting_instance()` (`fDoLinearMetrics = false`) | `Engine::AutoFallback` + `Target::Mono` (`HintingMode::Strong`) |
| `hinting=false` or `hintnone` | `HINTING_NONE` | `kNone` | `no_hinting_instance()` (`fDoLinearMetrics = true`) | None (`DrawSettings::unhinted`) |
| `hintslight` (or any `medium`/`full` capped at >1x HiDPI) | `HINTING_SLIGHT` | `kSlight` | `do_light_hinting=true`, `AutoHinting::ForceForGlyf` (or `ForceForGlyfAndCff` if `autohint=true`), `fDoLinearMetrics = true` | **glyf:** `Engine::Auto` + `SmoothMode::Light` (vertical-only)<br>**CFF/CFF2:** `Engine::Interpreter` (unless `autohint=true`) + `SmoothMode::Light` |
| `hintmedium` (1x) | `HINTING_MEDIUM` | `kNormal` | `do_light_hinting=false`, `do_lcd=false`, `AutoHinting::Fallback` (or `ForceForGlyfAndCff` if `autohint=true`) | **glyf:** `Engine::AutoFallback` (bytecode if `fpgm`/`prep`, else Auto) + `SmoothMode::Normal`<br>**CFF/CFF2:** `Engine::Interpreter` + `SmoothMode::Normal` (linear advances preserved) |
| `hintfull` (1x) | `HINTING_FULL` | **Mapped to `kNormal` by Blink (`crbug.com/472679086`)**; even in standalone Skia, collapsed to `kNormal` if `!isLCD(*rec)` | Identical to `kNormal` in Blink (`SmoothMode::Normal`); integer glyph positioning preserved via `subpixel=false`! *(Standalone Skia with `kFull` + LCD uses `SmoothMode::Lcd` / `VerticalLcd`)* | Same as `kNormal` in Blink (`SmoothMode::Normal`, `symmetric_rendering: true`, `preserve_linear_metrics: false`) |
| Rotated / non-axis-aligned matrix | Any | Forced to `kNone` in `onFilterRec()` (`SkTypeface_fontations.cpp:275-277`) | `no_hinting_instance()` | Unhinted |
| Tricky font (`is_hint_reliant`) | Any (overrides all above!) | Overridden in `SkFontationsScalerContext` ctor (`:331-335`) | `make_mono_hinting_instance()`, `fDoLinearMetrics = false` | `Engine::AutoFallback` (resolves to `Interpreter`) + `Target::Mono` |

---

## 5. Stem Darkening Status (TrueType, CFF, CFF2, Autohint)

**Summary: Stem darkening is COMPLETELY UNIMPLEMENTED in both `skrifa 0.50.0` (HEAD `47dc906e`) and Skia's `SkTypeface_fontations`.**

Exact source verification across the entire `skrifa-0.50.0` crate:
- **TrueType (`skrifa/src/outline/glyf/`):** Zero stem-darkening code or API.
- **Autohinter (`skrifa/src/outline/autohint/`):** Zero stem-darkening code or API.
- **CFF & CFF2 (`skrifa/src/outline/cff/hint.rs`):** Contains leftover struct field `darken_y: Fixed` (`hint.rs:87`) and blue-zone offset formulas (`twice(self.darken_y)` at lines `164-165, 221, 245, 451, 777`) ported from FreeType's Adobe CFF engine, **but `darken_y` is hardcoded to `Fixed::ZERO` at `hint.rs:103` and `hint.rs:749`**. There is no `darken_x`, no contour-expansion pass, and no API in `HintingOptions` or `DrawSettings` to enable stem darkening.
- **Skia `SkTypeface_fontations` (`src/ports/SkTypeface_fontations.cpp`, `src/ports/fontations/src/`):** Zero stem-darkening logic.
- **Historical FreeType comparison (`SkFontHost_FreeType.cpp`):** Skia's FreeType backend never called `FT_Property_Set(..., "no-stem-darkening", ...)` either (verified by grepping `SkFontHost_FreeType.cpp`), so FreeType's default CFF darkening depended on the linked FreeType build (usually enabled for CFF/CFF2 in upstream FreeType, disabled for autofitter by default). However, on Linux distributions linking system FreeType, users could previously set `FREETYPE_PROPERTIES="autofitter:no-stem-darkening=0"` or `cff:no-stem-darkening=0` to darken text in Chromium. **With Fontations, `FREETYPE_PROPERTIES` has zero effect on Chromium.**
- **Upstream tracking:**
  - `googlefonts/fontations#1407` (**open**, filed Mar 2025 by `madig`, author of FreeType's autohinter stem darkening): *"Support stem darkening for CFF driver and when autohinting"*. Skrifa author `dfrg` confirmed Skia does not enable stem darkening and discussed implementing a general-purpose `OutlinePen` adapter in the future.
  - `googlefonts/fontations#1493` (**open**, filed May 2025, updated May 2026): *"[skrifa] Glyphs stem-darkening configuration"*—requesting a Linux user-configurable equivalent to `FREETYPE_PROPERTIES="autofitter:no-stem-darkening=0"`.

---

## 6. Text Gamma & Contrast (`SK_GAMMA_*`, `SkMaskGamma`) on Linux Today

### 6.1 Compile-Time Configuration in Chromium (`skia/BUILD.gn:118-150`)

| Platform | `SK_GAMMA_EXPONENT` | `SK_GAMMA_CONTRAST` | `SK_GAMMA_APPLY_TO_A8` |
| :--- | :--- | :--- | :--- |
| **Linux / ChromeOS** (`skia/BUILD.gn:120-124`) | **`1.2`** | **`0.2`** | **NOT defined** |
| Android (`skia/BUILD.gn:125-132`) | `1.4` | `0.0` | **Defined** |
| macOS (`skia/BUILD.gn:133-138`) | `SK_GAMMA_SRGB` (`0.0`) | `0.0` | NOT defined |
| Windows (`skia/BUILD.gn:144-149`) | `SK_GAMMA_SRGB` (`0.0`) | `1.0` (overridden by ClearType registry if enabled) | NOT defined |

### 6.2 How `SkMaskGamma` Computes the LUT (`skia/src/core/SkMaskGamma.cpp:74-128`, `SkMaskGamma.h:112-238`)

- `SkMaskGamma` is `SkTMaskGamma<3, 3, 3>` (`SkScalerContext.h:52`), storing `8 × 256` bytes (8 quantized foreground luminance levels `0, 36, 73, ..., 255` × 256 alpha input levels).
- For each foreground luminance `src` (`0..1`), `SkTMaskGamma_build_correcting_lut()` guesses the background as the perceptual inverse `dst = 1.0 - src`, tapers contrast as `adjustedContrast = contrast * toLuma(gamma, dst)` (full `0.2` contrast boost for black text on white; `0.0` contrast boost for white text on black!), applies `srca = rawSrca + (1 - rawSrca) * adjustedContrast * rawSrca`, blends in gamma `1.2` linear space (`linSrc * srca + (1 - srca) * linDst`), converts back via `fromLuma(1.2, linOut)`, and solves for the pre-blended alpha `(out - dst) / (src - dst)` that compensates for linear gamma-incorrect compositing.

### 6.3 Major FreeType → Fontations Behavioral Divergence on Linux!

> **CRITICAL SOURCE-GROUNDED FINDING:**
> On Linux (`SK_GAMMA_APPLY_TO_A8` is **NOT** defined in `skia/BUILD.gn:120-124`), **`SkMaskGamma` is NOW ACTIVE FOR GRAYSCALE (`kA8_Format`) GLYPHS UNDER FONTATIONS, whereas FreeType previously DISABLED it for `kA8_Format`!**

Exact code comparison:
- **Historical FreeType (`skia/src/ports/SkFontHost_FreeType.cpp:861-866`, `SkTypeface_FreeType::onFilterRec`):**
  ```cpp
  #ifndef SK_GAMMA_APPLY_TO_A8
      if (!isLCD(*rec)) {
          // SRGBTODO: Is this correct? Do we want contrast boost?
          rec->ignorePreBlend();
      }
  #endif
  ```
  Under FreeType on Linux, every grayscale (`kA8_Format`) glyph had `fPreBlend` stripped (`gamma=1.0, contrast=0.0`). Only `kLCD16_Format` received `SK_GAMMA_EXPONENT=1.2` + `SK_GAMMA_CONTRAST=0.2`.
- **Current Fontations (`skia/src/ports/SkTypeface_fontations.cpp:259-279`, `SkTypeface_Fontations::onFilterRec`):**
  Does **NOT** contain `#ifndef SK_GAMMA_APPLY_TO_A8` or `rec->ignorePreBlend()`!
  - Therefore, in `SkScalerContext::PreprocessRec()` (`SkScalerContext.cpp:76-82`), for `kA8_Format`, `lumColor` is collapsed to grayscale luminance (`SkComputeLuminance`), and `SkScalerContext::fPreBlend` is initialized from `SkMaskGamma(contrast=0.2, gamma=1.2)`.
  - Then in `SkScalerContext::GenerateImageFromPath()` (`SkScalerContext.cpp:680-687`):
    ```cpp
    case SkMask::kA8_Format:
        if (fromLCD) {
            pack4xHToMask(dst, dstMask, maskPreBlend, doBGR, verticalLCD);
        } else if (maskPreBlend.isApplicable()) {
            applyLUTToA8Mask(dstMask, maskPreBlend.fG);
        }
        break;
    ```
    `maskPreBlend.isApplicable()` is `true`, so **`applyLUTToA8Mask(dstMask, maskPreBlend.fG)` executes on every Fontations A8 glyph on Linux!**

### 6.4 Exact Conditions Matrix: When `SkMaskGamma` Applies Under Fontations on Linux

| Rendering Path / Mask Format | `SkMaskGamma` Active? | Exact Condition & Source Citation |
| :--- | :--- | :--- |
| **CPU or GPU Direct Mask, `kLCD16_Format`** (opaque sRGB/untagged surface, size ≤ 48px) | **YES** (per-channel R/G/B LUT, `gamma=1.2`, `contrast=0.2`) | `SkDevice::scalerContextFlags()` returns `kFakeGammaAndBoostContrast` (`SkDevice.cpp:519`); `pack4xHToMask()` applies `fR/fG/fB` (`SkScalerContext.cpp:462-466`). Baked into CPU atlas mask before GPU upload. |
| **CPU or GPU Direct Mask, `kA8_Format`** (grayscale AA, non-opaque composited layers, Wayland/HiDPI without LCD, or size > 48px) | **YES** (luma-collapsed `fG` LUT, `gamma=1.2`, `contrast=0.2`) | `SkTypeface_Fontations::onFilterRec()` does NOT call `ignorePreBlend()`. `GenerateImageFromPath()` runs `applyLUTToA8Mask(dstMask, maskPreBlend.fG)` (`SkScalerContext.cpp:684-685`). |
| **Linear color space target** (`cs && cs->gammaIsLinear()`) | **Contrast ONLY** (`gamma=1.0`, `contrast=0.2`) | `SkDevice::scalerContextFlags()` returns `kBoostContrast` (`SkDevice.cpp:516-517`); `MakeRecAndEffects()` calls `rec->ignoreGamma()` (`SkScalerContext.cpp:1342`) while keeping `fContrast=0.2`. |
| **`kBW_Format`** (aliased 1-bit) | **NO** | `packA8ToA1()` ignores `maskPreBlend` (`SkScalerContext.cpp:677-679`). |
| **Mask-filtered text** (e.g., CSS `text-shadow` blur) | **NO** | `PreprocessRec()` calls `rec.ignorePreBlend()` when `effects.fMaskFilter != nullptr` (`SkScalerContext.cpp:66-72`). |
| **GPU Distance-Field (SDF) text, A8** (rotated/animated/large GPU text) | **NO** on Linux | `make_sdft_strike_spec()` uses `SkScalerContextFlags::kNone` (`SubRunContainer.cpp:1486`); Ganesh shader adjustment is guarded by `#if defined(SK_GAMMA_APPLY_TO_A8)` (`AtlasTextOp.cpp:782`), which is unset on Linux. |
| **GPU Distance-Field (SDF) text, LCD** | **YES** (shader-side distance adjust) | `AtlasTextOp.cpp:774-780` uses `GrDistanceFieldLCDTextGeoProc` distance adjust table. |

---

## 7. Command-Line Flags & Feature Switches on Linux (Current vs Removed)

| Flag / Feature | Status at Chromium HEAD (`0334f091`) | Exact Effect on Linux | Source Citation |
| :--- | :--- | :--- | :--- |
| `FontationsLinuxSystemFonts` / `FontationsFontBackend` / `chrome://flags/#enable-fontations-backend` | **REMOVED** | No longer exists; Fontations is unconditionally enabled for Linux system & web fonts. Passing `--disable-features=FontationsLinuxSystemFonts` is a **no-op** on current Chromium (only works on older Chromium/Electron milestones prior to flag removal). | `skia/ext/font_utils.cc:88-93`, `web_font_typeface_factory.cc:56-58`, `chrome/browser/about_flags.cc` |
| `--enable-features=PdfEnableFontations` / `chrome://flags/#pdf-enable-fontations` | **Active** | Enables Fontations inside PDFium (only remaining Fontations flag in `about_flags.cc`). | `chrome/browser/about_flags.cc:7643-7645` |
| `--disable-features=SlightHintingWithSubpixelPositioning` | **Active** (Enabled by default) | Killswitch on Linux: when enabled (default), HiDPI (`device_scale_factor > 1.0`) caps hinting at `HINTING_SLIGHT` instead of dropping all hinting to `HINTING_NONE`. Disabling drops HiDPI hinting to `HINTING_NONE`. | `ui/gfx/switches.cc:81-82`, `ui/gfx/font_render_params_linux.cc:286-297` |
| `--disable-font-subpixel-positioning` | **Active** | Forces `ShouldUseSubpixelPositioning()` to return `false` even at HiDPI `> 1x` (prevents `GetFontRenderParams()` from capping/disabling hinting at HiDPI and turns off `use_subpixel_positioning`). Note: `ApplyToSkFont()` still force-enables `font->setSubpixel(true)` unless `hintfull` is set. | `ui/gfx/switches.cc:18-19`, `ui/gfx/font_render_params_linux.cc:85-88`, `web_font_render_style.cc:117-120` |
| `--disable-lcd-text` / `--enable-lcd-text` | **Active** | Disables or forces LCD subpixel AA (`kLCD16_Format` vs `kA8_Format`) in compositor tile `SkSurfaceProps`. | `content/public/common/content_switches.cc:171,281` |
| `--text-contrast=<0..1>` & `--text-gamma=<0..4>` | **Partially wired on Linux!** | Read on ALL platforms inside `skia::LegacyDisplayGlobals::GetSkSurfaceProps()` & `ComputeSurfaceProps()` (`skia/ext/legacy_display_globals.cc:30-45,72,87`). **HOWEVER**, `RenderProcessHostImpl` only forwards `switches::kTextContrast` / `switches::kTextGamma` to renderer processes under `#if BUILDFLAG(IS_WIN)` (`content/browser/renderer_host/render_process_host_impl.cc:4172-4178`), and `GpuProcessHost` does not forward them either! Thus on Linux, passing them to the main `chromium` binary only affects the **browser process UI** (unless passed to renderers via `--renderer-cmd-prefix` or `--single-process`). | `skia/ext/switches.cc:9-10`, `skia/ext/legacy_display_globals.cc:30-91`, `render_process_host_impl.cc:4172-4178` |
| `FREETYPE_PROPERTIES=...` (env var) | **Obsolete for Blink/Skia** | No effect on web or system font rendering in Chromium on Linux because FreeType is no longer invoked by `SkTypeface_Fontations`. | `skia/ext/font_utils.cc:88-93` |
| `FC_FONTATIONS=1` (env var) | **Set automatically** | Set by `ContentMainRunnerImpl::Initialize()` on Linux/ChromeOS so libfontconfig indexes fonts via Fontations instead of FreeType. | `content/app/content_main_runner_impl.cc:1113-1118` |

---

## 8. Tricky Fonts (`FT_IS_TRICKY` / `is_hint_reliant`) Handling

Certain legacy CJK TrueType fonts store decomposed stroke components that collapse into unreadable overlapping blobs unless their TrueType bytecode instructions are executed.

1. **Detection (`read-fonts/src/tables/glyf/hint_reliant.rs:21-250+`):**
   - `read_fonts::tables::glyf::is_hint_reliant()` checks TrueType fonts (`glyf` / `GLYF`) using both methods ported directly from FreeType's `src/truetype/ttobjs.c`:
     1. **Family-name substring match (`HINT_RELIANT_NAMES`, lines 149-185):** 20 exact entries (`cpop`, `DFGirl-W6-WIN-BF`, `DFGothic-EB`, `DFGyoSho-Lt`, `DFHei`, `DFHSGothic-W5`, `DFHSMincho-W3`, `DFHSMincho-W7`, `DFKaiSho-SB`, `DFKaiShu`, `DFKai-SB`, `DFMing`, `DLC`, `HuaTianKaiTi?`, `HuaTianSongTi?`, `Ming(for ISO10646)`, `MingLiU`, `MingMedium`, `PMingLiU`, `MingLi43`), decoding name records with FreeType's exact platform/language priority and stripping 6-uppercase + `+` PDF subset prefixes.
     2. **Table checksum + length match (`matches_hint_reliant_id_list`):** Computes FreeType-identical checksums and lengths of `cvt`, `fpgm`, and `prep` tables to catch renamed/subsetted tricky fonts.
2. **Skrifa exposure:** `OutlineGlyphCollection::require_interpreter()` (`skrifa/src/outline/mod.rs:734-738`) wraps `is_hint_reliant()`. (In Skrifa 0.50's newer `ScalerFont` API, `skrifa/src/scaler/mod.rs:143-148` and `glyf/hint/cleartype.rs:124` also automatically enforce interpreter hinting and disable enhanced ClearType suppression on hint-reliant fonts.)
3. **Skia enforcement (`SkTypeface_fontations.cpp:331-335`, landed via Skia CL `936416` / `skia:388445690`):**
   ```cpp
   if (fontations_ffi::hinting_reliant(*fOutlines)) {
       fHintingInstance = fontations_ffi::make_mono_hinting_instance(
               *fOutlines, fScale.y(), *fBridgeNormalizedCoords);
       fDoLinearMetrics = false;
   }
   ```
   Regardless of whether Fontconfig/Blink requested `kNone`, `kSlight`, `kNormal`, or `kFull`, Skia forces `make_mono_hinting_instance()` (`HintingMode::Strong` → `Target::Mono`, `Engine::AutoFallback` → resolves to `Engine::Interpreter` because `fpgm`/`prep` are present) and `fDoLinearMetrics = false`.

---

## 9. Known Rendering Regressions, Upstream Issues & Ongoing Work

| Issue / Bug ID | Repo / Tracker | Status | Technical Root Cause & Impact |
| :--- | :--- | :--- | :--- |
| **`googlefonts/fontations#1407`** | GitHub (`fontations`) | **Open** | No stem darkening in Skrifa for CFF/CFF2 or autohinting (leaving `darken_y = Fixed::ZERO` in `cff/hint.rs`). Causes thinner strokes when gamma-correct blending is used. |
| **`googlefonts/fontations#1493`** | GitHub (`fontations`) | **Open** | Linux users lost `FREETYPE_PROPERTIES="autofitter:no-stem-darkening=0"` stem darkening after Chromium switched to Fontations; no configuration mechanism exists yet in Skrifa or Chromium. |
| **`googlefonts/fontations#2112`** | GitHub (`fontations`) | **Open** (Sep 2026) | Porting recent FreeType ClearType TrueType interpreter enhancements (honoring ClearType `gasp` smoothing/grid-fitting and glyph-level `INSTCTRL` selector 3). `dfrg` noted interest in adding a runtime switch to avoid Chrome snapshot test churn. |
| **`googlefonts/fontations#905`** | GitHub (`fontations`) | **Open** | `OutlineGlyph::draw` returns `adjusted_advance = 0` for contourless glyphs (e.g., space); worked around in `SkTypeface_fontations.cpp:544-548` (`if (hinted_advance != x_advance && hinted_advance != 0)`). |
| **`crbug.com/472679086`** | Chromium | **Fixed** | `SkFontHinting::kFull` was downgraded to `kNormal` during `MakeCanonicalized()` shaping (which uses `kUnknown_SkPixelGeometry`) and on non-opaque composited layers, while opaque LCD surfaces kept `kFull` (`SmoothMode::Lcd`). Fixed in `web_font_render_style.cc:95-105` by mapping `kFull -> kNormal` on `SkFont` while preserving integer positioning at 1x scale. |
| **`issues.skia.org/issues/396360753`** | Skia | **Fixed** | Fontations produced noticeably blurrier text than FreeType on surfaces with `kUnknown_SkPixelGeometry` (e.g., transparent layers) because `kGenA8FromLCD_Flag` triggered 4xH LCD downsampling to A8. Fixed in `SkTypeface_fontations.cpp:262-266` by clearing `kGenA8FromLCD_Flag` in `onFilterRec()`. |
| **`googlefonts/fontations#1544`** | GitHub (`fontations`) | **Closed / Fixed** | Hinting at fractional ppem sizes caused disfigured/overlapping contours in hinted fonts (Tinos, Cousine, MS web fonts). Fixed in `skrifa/src/outline/hint.rs:360-367` by matching FreeType's fixed-point ppem rounding. |
| **`skia:388445690`** (Skia CL `936416`) | Skia | **Fixed** | Tricky CJK fonts (DFKai-SB, MingLiU, etc.) rendered with corrupted contours when hinting was off; fixed by wiring `hinting_reliant()` → `make_mono_hinting_instance()`. |
| **`issues.skia.org/345178242`** | Skia | **Known limitation** | `SkTypeface_Fontations` skips `PathOps::Simplify` for overlapping glyph contours (`has_overlaps`) because `PathOps::Simplify` can fail or corrupt contours; relies on `kWinding` fill rule. |
| **`chromium:404881585`** | Chromium | **Tracked** | Parity gaps between Fontations and FreeType for monochrome (`kBW_Format`) / hinted scan-conversion, dropout control, and pixel alignment (Skia's `SkScan` vs FreeType's `ftgrays` / `ftraster`). |
| **`chromium:416896194`** | Chromium | **Tracked** | Linux system-font visual regressions reported during the `FontationsLinuxSystemFonts` transition (weight/sharpness/strike differences, including `SkStrokeRec` fake bold vs `FT_Outline_Embolden`, `pack4xHToMask` 12-tap FIR vs FreeType 5-tap 3x LCD filter, and `SkMaskGamma` applying to A8 masks). |
| **Uninvestigated A8 Gamma Discrepancy** | Observed in source | **Active in HEAD** | `SkTypeface_Fontations::onFilterRec()` lacks `SkTypeface_FreeType`'s `#ifndef SK_GAMMA_APPLY_TO_A8 rec->ignorePreBlend();` guard, making Linux A8 grayscale glyphs run through `SkMaskGamma(1.2, 0.2)` (unlike historical FreeType on Linux) while A8 GPU SDF text still omits gamma correction. |
