# Qt 6.12.1 Gamma-Corrected Text Compositing Pipeline Trace

Complete upstream source trace of **Qt 6.12.1** (`qtbase` tag `v6.12.1`, `qtdeclarative` tag `v6.12.1`), cross-checked against Arch Linux's installed `/usr/lib/libQt6Gui.so.6` (`qt6-base 6.12.1-1`) and `/usr/include/qt6/QtGui/6.12.1/`.

---

## 1. `QFontEngineFT::expectsGammaCorrectedBlending()` and `stemDarkeningDriver` Detection

### 1.1 FreeType library initialization unconditionally re-enables CFF stem darkening

- **File**: `qtbase/src/gui/text/freetype/qfontengine_ft.cpp:147-160`

```cpp
QtFreetypeData *qt_getFreetypeData()
{
    QtFreetypeData *&freetypeData = theFreetypeData()->localData();
    if (!freetypeData)
        freetypeData = new QtFreetypeData;
    if (!freetypeData->library) {
        FT_Init_FreeType(&freetypeData->library);
#if defined(FT_FONT_FORMATS_H)
        // Freetype defaults to disabling stem-darkening on CFF, we re-enable it.
        FT_Bool no_darkening = false;
        FT_Property_Set(freetypeData->library, "cff", "no-stem-darkening", &no_darkening);
#endif
    }
    return freetypeData;
}
```

**Key observation**: `FT_Init_FreeType()` parses `FREETYPE_PROPERTIES`, and Qt immediately calls `FT_Property_Set(library, "cff", "no-stem-darkening", &no_darkening)` with `no_darkening = false`. Consequently, Qt6 forces CFF stem darkening **ON** even if `FREETYPE_PROPERTIES="cff:no-stem-darkening=1"` is set in the environment (verified empirically in `results/qt6_platform_gamma.csv`). Qt does **not** touch `truetype:no-stem-darkening` or `autofitter:no-stem-darkening`.

### 1.2 `stemDarkeningDriver` detection only checks `"CFF"`

- **Header**: `qtbase/src/gui/text/freetype/qfontengine_ft_p.h:227, 317`
  - `bool expectsGammaCorrectedBlending(QFontEngine::GlyphFormat format) const override;` (line 227)
  - `bool stemDarkeningDriver;` (line 317, protected member, initialized to `false` in constructor at `qfontengine_ft.cpp:946`)
- **Detection**: `qtbase/src/gui/text/freetype/qfontengine_ft.cpp:1080-1091`

```cpp
#if defined(FT_FONT_FORMATS_H)
    const char *fmt = FT_Get_Font_Format(face);
    if (fmt && qstrncmp(fmt, "CFF", 4) == 0) {
        FT_Bool no_stem_darkening = true;
        FT_Error err = FT_Property_Get(qt_getFreetype(), "cff", "no-stem-darkening", &no_stem_darkening);
        if (err == FT_Err_Ok)
            stemDarkeningDriver = !no_stem_darkening;
        else
            stemDarkeningDriver = false;
    }
#endif
```

- **Query**: `qtbase/src/gui/text/freetype/qfontengine_ft.cpp:1134-1138`

```cpp
bool QFontEngineFT::expectsGammaCorrectedBlending(QFontEngine::GlyphFormat format) const
{
    Q_UNUSED(format);
    return stemDarkeningDriver;
}
```

**Gaps identified**:
1. **No `"TrueType"` check**: `FT_Get_Font_Format(face)` returns `"TrueType"` for `.ttf` files. `qstrncmp(fmt, "CFF", 4)` fails immediately, so `stemDarkeningDriver` stays `false` even when Clearstem's `truetype:no-stem-darkening=0` is active and `FT_Property_Get(lib, "truetype", "no-stem-darkening", &val)` returns `0`.
2. **No `"autofitter"` check**: Upstream FreeType supports `autofitter:no-stem-darkening=0` in light-hinting mode (`FT_LOAD_TARGET_LIGHT`), yet Qt6 never queries `"autofitter"`.
3. **No per-face `FT_PARAM_TAG_STEM_DARKENING` check**: FreeType stores per-face stem-darkening overrides inside the opaque private struct `FT_Face_InternalRec::no_stem_darkening` (`freetype/internal/ftobjs.h`) and exposes no public getter. Qt itself never passes `FT_PARAM_TAG_STEM_DARKENING`, so module-level `FT_Property_Get()` is the only public FreeType query mechanism.
4. **Hinting-style × FreeType driver routing mismatch**: Look at `QFontEngineFT::loadFlags()` (`qfontengine_ft.cpp:1140-1172`):
   ```cpp
   int load_flags = FT_LOAD_DEFAULT | default_load_flags;
   int load_target = default_hint_style == HintLight
                     ? FT_LOAD_TARGET_LIGHT
                     : FT_LOAD_TARGET_NORMAL;
   ...
   if (default_hint_style == HintNone || (flags & DesignMetrics) || (set && set->outline_drawing))
       load_flags |= FT_LOAD_NO_HINTING;
   else
       load_flags |= load_target;

   if (forceAutoHint)
       load_flags |= FT_LOAD_FORCE_AUTOHINT;
   ```
   FreeType's `FT_Load_Glyph()` routes TrueType faces differently depending on `load_flags` and whether the font has native bytecode (`FT_FACE_FLAG_HINTER`):
   - `HintNone` (`FT_LOAD_NO_HINTING`): always routes to the `"truetype"` driver → Clearstem `truetype:no-stem-darkening=0` **runs** (even if `forceAutoHint` is set).
   - `HintLight` (`FT_LOAD_TARGET_LIGHT` without `FT_LOAD_NO_HINTING`): TrueType driver does not advertise light-hinting support, so FreeType routes to the `"autofitter"` in light mode → Clearstem `truetype:no-stem-darkening=0` does **not** run; upstream `autofitter:no-stem-darkening=0` **runs**.
   - `HintMedium` / `HintFull` (`FT_LOAD_TARGET_NORMAL`):
     - If `!forceAutoHint` and `(face->face_flags & FT_FACE_FLAG_HINTER)` (e.g., `IBMPlexSans-Regular-1.3.6.ttf`, which has `fpgm`/`prep`/`cvt `/`gasp` tables): routes to `"truetype"` → Clearstem `truetype:no-stem-darkening=0` **runs**.
     - If `forceAutoHint` or `!(face->face_flags & FT_FACE_FLAG_HINTER)` (e.g., `InterVariable.ttf`, which has no bytecode tables): routes to `"autofitter"` in **normal** mode, where FreeType's autofitter disables stem darkening → **neither** driver darkens.
5. **Initialization order subtlety**:
   - `QFontconfigDatabase::fontEngine(const QFontDef &, void *)` (`qfontconfigdatabase.cpp:802-804`) calls `setupFontEngine()` *before* `engine->init()`.
   - `QFontconfigDatabase::fontEngine(const QByteArray &, ...)` (`qfontconfigdatabase.cpp:814-818`) calls `engine->init()` *before* `setupFontEngine()`.
   - `QFontEngineFT::initFromFontEngine()` (`qfontengine_ft.cpp:3054-3071`) calls `init()` *before* copying `default_hint_style` — and omits copying `forceAutoHint` entirely.
   - Therefore, evaluating the active driver routing inside `expectsGammaCorrectedBlending()` from cached per-driver flags populated in `init()` (rather than baking a single boolean once in `init()`) keeps the answer accurate across all construction/cloning paths with zero FreeType calls in the hot render loop.

---

## 2. `QPlatformIntegration::FontSmoothingGamma` Across Platforms

- **Enum declaration**: `qtbase/src/gui/kernel/qplatformintegration.h:158` (`FontSmoothingGamma`)
- **Base default**: `qtbase/src/gui/kernel/qplatformintegration.cpp:425-426`:
  ```cpp
  case FontSmoothingGamma:
      return qreal(1.7);
  ```
- **Cached at startup**: `qtbase/src/gui/kernel/qguiapplication.cpp:208, 1434`:
  ```cpp
  Q_CONSTINIT static qreal fontSmoothingGamma = 1.7;
  ...
  fontSmoothingGamma = platformIntegration->styleHint(QPlatformIntegration::FontSmoothingGamma).toReal();
  ```
- **Public style hint**: `qtbase/src/gui/kernel/qstylehints.cpp:575-578` delegates directly to `QPlatformIntegration::FontSmoothingGamma`.

| Platform Plugin | File & Line | `FontSmoothingGamma` | `expectsGammaCorrectedBlending()` |
|---|---|---|---|
| **Base default** (`QPlatformIntegration`) | `src/gui/kernel/qplatformintegration.cpp:425` | `1.7` | Base `QFontEngine` (`src/gui/text/qfontengine.cpp:263`): `true` |
| **X11 / XCB** (`QXcbIntegration`) | `src/plugins/platforms/xcb/qxcbintegration.cpp:439-491` | Falls through → **`1.7`** | `QFontEngineFT`: `stemDarkeningDriver` (CFF only) |
| **Wayland** (`QWaylandIntegration`) | `src/plugins/platforms/wayland/qwaylandintegration.cpp:249-254` | Falls through → **`1.7`** | `QFontEngineFT`: `stemDarkeningDriver` (CFF only) |
| **Offscreen** (`QOffscreenIntegration`) | inherits `QPlatformIntegration` | Falls through → **`1.7`** | `QFontEngineFT`: `stemDarkeningDriver` (CFF only) |
| **macOS** (`QCocoaIntegration`) | `src/plugins/platforms/cocoa/qcocoaintegration.mm:445-446` → `src/gui/text/coretext/qfontengine_coretext.mm:760-769` | **`2.0`** | `shouldSmoothFont() && fontSmoothing() == Subpixel` (CoreText handles grayscale Mojave dilation itself; Qt only applies gamma LUT for subpixel) |
| **Windows** (`QWindowsIntegration`) | `src/plugins/platforms/windows/qwindowsintegration.cpp:526-527` → `src/gui/text/windows/qwindowsfontdatabase.cpp:100-111` | `SPI_GETFONTSMOOTHINGCONTRAST / 1000.0` (fallback **`1.4`**); **A8** hardcoded **`2.31`** in `qguiapplication.cpp:4567` | DirectWrite (`qwindowsfontenginedirectwrite.cpp:2126`): `format == Format_A32` |

**Conclusion**: There is **no** Wayland vs. XCB discrepancy in Qt 6.12.1 — both `QWaylandIntegration` and `QXcbIntegration` (and `QOffscreenIntegration`) return `1.7`.

---

## 3. `QGuiApplicationPrivate::colorProfileForA8Text()` & `QColorTrcLut`

- **File**: `qtbase/src/gui/kernel/qguiapplication.cpp:4563-4579`

```cpp
const QColorTrcLut *QGuiApplicationPrivate::colorProfileForA8Text()
{
#ifdef Q_OS_WIN
    if (!m_a8ColorProfile)
        m_a8ColorProfile = QColorTrcLut::fromGamma(2.31f); // This is a hard-coded thing for Windows text rendering
    return m_a8ColorProfile.get();
#else
    return colorProfileForA32Text();
#endif
}

const QColorTrcLut *QGuiApplicationPrivate::colorProfileForA32Text()
{
    if (!m_a32ColorProfile)
        m_a32ColorProfile = QColorTrcLut::fromGamma(float(fontSmoothingGamma));
    return m_a32ColorProfile.get();
}
```

- **LUT construction**: `qtbase/src/gui/painting/qcolortrclut.cpp:33-53` and `qcolortrclut_p.h:39-155`
  - Resolution: `Resolution = (1 << 4) * 255 = 4080` entries (`ushort` scaled to `0..65280`).
  - `m_toLinear[i] = round((i / 4080.0)^gamma * 65280)` (`gamma = 1.7` on Linux).
  - `m_fromLinear[i] = round((i / 4080.0)^(1/gamma) * 65280)`.
- **Blending symmetry**: `QColorTrcLut` implements **symmetric linear-light blending** in a `gamma = 1.7` power space (NOT a polarity-dependent dual-gamma hack):
  $$\text{out}_{\text{sRGB}} = \left(\alpha \cdot \text{src}^{\gamma} + (1 - \alpha) \cdot \text{dst}^{\gamma}\right)^{1/\gamma}$$
  - On **BoW** ($\text{src}=0, \text{dst}=1$): $\text{out} = (1 - \alpha)^{1/1.7}$ — lifts anti-aliased fringe pixels brighter (e.g. at $\alpha = 0.5$, sRGB $0.500 \to 0.665$), compensating for stem darkening's heavier mask and sRGB's darkening of dark-on-light edges.
  - On **WoB** ($\text{src}=1, \text{dst}=0$): $\text{out} = \alpha^{1/1.7}$ — lifts anti-aliased fringe pixels brighter (at $\alpha = 0.5$, sRGB $0.500 \to 0.665$), rescuing thin white-on-black strokes from physical luminance erosion.
  - On **colored text** ($\text{src}=c, \text{dst}=d$): smoothly linearizes both foreground and background per channel before blending.

---

## 4. `QRasterPaintEngine` (`QPainter`) Glyph Compositing

- **Dispatch**: `qtbase/src/gui/painting/qpaintengine_raster.cpp:2768-2896` (`QRasterPaintEngine::drawCachedGlyphs()`)
  - **Cached internal FT path** (`fontEngine->hasInternalCaching() == true`, default when `QT_NO_FT_CACHE` is unset):
    - Line 2777:
      ```cpp
      QFontEngine::GlyphFormat neededFormat =
          painter()->device()->devType() == QInternal::Widget
          ? QFontEngine::Format_None
          : QFontEngine::Format_A8;
      ```
      *(Note: painting onto `QImage`/`QPixmap` forces `Format_A8` grayscale when internal FT caching is active; real `QWidget` backing stores or `QT_NO_FT_CACHE=1` allow `Format_A32` RGB LCD masks.)*
    - Line 2816-2821: calls `alphaPenBlt(alphaMap->data, ..., fontEngine->expectsGammaCorrectedBlending(QFontEngine::GlyphFormat(alphaMap->format)))`.
  - **External `QImageTextureGlyphCache` path** (`hasInternalCaching() == false`, e.g. `QT_NO_FT_CACHE=1`):
    - Line 2825: uses `fontEngine->glyphFormat` (`Format_A8` or `Format_A32`).
    - Line 2885-2892: calls `alphaPenBlt(glyphBits, ..., fontEngine->expectsGammaCorrectedBlending(glyphFormat))`.
- **`alphaPenBlt()`**: `qtbase/src/gui/painting/qpaintengine_raster.cpp:2539-2639`
  - Line 2547: disables gamma correction if the target raster buffer already has a linear transfer function (`rb->colorSpace.transferFunction() == QColorSpace::TransferFunction::Linear`).
  - Line 2586-2639: when `s->flags.fast_text` (solid opaque/translucent pen, `CompositionMode_SourceOver` or opaque `Source`), dispatches `depth == 8` to `s->penData.alphamapBlit(..., useGammaCorrection)` and `depth == 32` to `s->penData.alphaRGBBlit(..., useGammaCorrection)`.
- **Blitters**: `qtbase/src/gui/painting/qdrawhelper.cpp`:
  - **A8 grayscale (`qt_alphamapblit_argb32`, lines 5723-5772)**:
    - Line 5734-5735: `if (useGammaCorrection) colorProfile = QGuiApplicationPrivate::instance()->colorProfileForA8Text();`
    - Line 5426-5444 (`alphamapblend_argb32`):
      - If `!colorProfile` (`useGammaCorrection == false`): naive sRGB `blend_pixel(*dst, src, coverage)`.
      - If `colorProfile` and opaque `*dst` & `src`: calls `grayBlendPixel()` (lines 5416-5424), converting `*dst` via `colorProfile->toLinear64(*dst)`, interpolating with `srcLinear` by `coverage`, and encoding via `colorProfile->fromLinear64(blend)`.
      - *(Note: if `*dst < 0xff000000` (translucent destination), falls back to naive sRGB blend per QTBUG-60571.)*
  - **A32 RGB LCD (`qt_alphargbblit_argb32`, lines 6090-6137)**:
    - Line 6100-6101: `if (useGammaCorrection) colorProfile = QGuiApplicationPrivate::instance()->colorProfileForA32Text();`
    - Line 5881-5904 (`alphargbblend_argb32`):
      - If `!colorProfile`: naive per-channel sRGB `rgbBlend(*dst, s, coverage)`.
      - If `colorProfile` and opaque `*dst`: calls `rgbBlendPixel()` (lines 5833-5841), performing linear-light per-channel RGB subpixel blending via `toLinear64` / `fromLinear64`.

---

## 5. Qt Quick (`qtdeclarative`) Scenegraph Text Rendering

Grep across the entire `qtdeclarative/src/quick/` tree returns **zero references** to `expectsGammaCorrectedBlending`, `FontSmoothingGamma`, `fontSmoothingGamma`, or `colorProfileForA*`.

### 5.1 `QQuickText::NativeRendering` (`QSGDefaultGlyphNode` / `QSGTextMaskMaterial`)

- **Files**:
  - `qtdeclarative/src/quick/scenegraph/qsgdefaultglyphnode.cpp:102-160`
  - `qtdeclarative/src/quick/scenegraph/qsgdefaultglyphnode_p.cpp:130-220, 354-445, 513-533`
  - `qtdeclarative/src/quick/scenegraph/qsgrhitextureglyphcache.cpp:100-188`
  - `qtdeclarative/src/quick/scenegraph/shaders_ng/8bittextmask.frag:1-26`
  - `qtdeclarative/src/quick/scenegraph/shaders_ng/24bittextmask.frag:1-27`
- **Rasterization**: `QSGTextMaskMaterial::populate()` calls `QSGRhiTextureGlyphCache::populate()` → `QFontEngineFT::alphaMapForGlyph()` / `alphaRGBMapForGlyph()`. Therefore, `NativeRendering` **does** run FreeType's rasterizer and **does** receive both CFF stem darkening and Clearstem's TrueType stem darkening.
- **Compositing**: `QSGRhiTextureGlyphCache::fillTexture()` uploads raw 8-bit coverage bytes into an `R8` (`RED_OR_ALPHA8`) texture (or 32-bit LCD masks into `BGRA8`/`RGBA8`) with **no gamma LUT**.
  - `8bittextmask.frag:24`: `fragColor = color * texture(_qt_texture, sampleCoord).r;` blended via standard hardware premultiplied alpha (`One, OneMinusSrcAlpha`) on a non-sRGB `UNORM` target.
  - `24bittextmask.frag:25`: `fragColor = glyph * color.a;` blended via `ConstantColor, OneMinusSrcColor` (`qsgdefaultglyphnode_p.cpp:200-208`) directly in sRGB.
- **Result**: `NativeRendering` **completely ignores `expectsGammaCorrectedBlending()` and `FontSmoothingGamma`** — even for CFF fonts!

### 5.2 `QQuickText::QtRendering` (Signed Distance Field / SDF)

- **Files**:
  - `qtdeclarative/src/quick/scenegraph/qsgdefaultcontext.cpp:53-65, 156-180`
  - `qtdeclarative/src/quick/scenegraph/qsgadaptationlayer.cpp:42-95`
  - `qtdeclarative/src/quick/scenegraph/qsgdistancefieldglyphnode_p.cpp:20-35, 108-120, 445-515`
  - `qtdeclarative/src/quick/scenegraph/shaders_ng/distancefieldtext.frag:24-26`
  - `qtdeclarative/src/quick/scenegraph/shaders_ng/hiqsubpixeldistancefieldtext.frag:32-46`
  - `qtbase/src/gui/text/qdistancefield.cpp:842-875`
  - `qtbase/src/gui/text/freetype/qfontengine_ft.cpp:2380-2398, 2946-2969`
- **Outline extraction bypasses stem darkening**:
  1. `QSGDistanceFieldGlyphCache` sets `m_referenceFont.setPixelSize(baseFontSize() * scale)` (default `64 * 16 = 1024 px`) and calls `m_referenceFont.pathForGlyph(glyph)`.
  2. `QFontEngineFT::addGlyphsToPath()` (`qfontengine_ft.cpp:2383`) calls `lockFace(Unscaled)` (`qfontengine_ft.cpp:2950-2954`), which sets `FT_Set_Char_Size(face, face->units_per_EM << 6, face->units_per_EM << 6, 0, 0)` (`ppem = 1000..2048`).
  3. At `ppem = 1000..2048`, `scaled_stem = stem_per_1000 * ppem` vastly exceeds the darkening curve cutoff `x4 = 2333`, so **both** FreeType CFF stem darkening and Clearstem TrueType stem darkening evaluate to **0**.
  4. `QDistanceField` computes the signed distance field from the raw `QPainterPath` on CPU, completely bypassing FreeType's scanline rasterizer (`FT_Render_Glyph`).
- **Shader compositing**:
  - Uses its own small-size threshold shift `thresholdFunc(glyphScale)` (`qsgdistancefieldglyphnode_p.cpp:20-27`, shifting the SDF edge from `0.5` down to `0.435` below `scale = 0.15`), blended linearly in sRGB (`smoothstep(alphaMin, alphaMax, d)`).
  - On desktop OpenGL, `QSGDefaultContext` defaults to `HighQualitySubPixelAntialiasing` (`hiqsubpixeldistancefieldtext.frag`), emitting RGB subpixel fringes even when fontconfig sets `rgba=none` (unless `QSG_DISTANCEFIELD_ANTIALIASING=gray` is set).
- **Environment override (`QML_DISABLE_DISTANCEFIELD=1`)**:
  - `qsgdefaultcontext.cpp:53, 158`: setting `QML_DISABLE_DISTANCEFIELD=1` causes `processTextRenderType(QtRendering)` to return `NativeRendering` globally, routing all QML `Text` items through FreeType (so Clearstem's stem darkening takes effect — though still without GPU gamma blending).
