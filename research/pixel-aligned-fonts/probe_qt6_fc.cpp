/*
 * probe_qt6_fc.cpp
 *
 * End-to-end Qt6 (QFontconfigDatabase / QFontEngineFT / QPainter) propagation
 * probe for Fontconfig `stemdarkening=false` on Unbroken-Regular.ttf.
 *
 * Runs completely headless via QT_QPA_PLATFORM=offscreen.
 * Supports:
 *   --load=fc       : Resolve "Unbroken" via Fontconfig (FONTCONFIG_FILE)
 *   --load=appfont  : Load Unbroken-Regular.ttf via QFontDatabase::addApplicationFont
 *   --px=<N>        : Pixel size (10 or 20)
 *   --font=<path>   : Path for --load=appfont
 */

#include <QColor>
#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QImage>
#include <QPainter>
#include <QRawFont>
#include <QString>

#include <private/qfontengine_ft_p.h>
#include <private/qfontengine_p.h>
#include <private/qguiapplication_p.h>
#include <private/qrawfont_p.h>
#include <qpa/qplatformintegration.h>

#include <fontconfig/fontconfig.h>
#include <ft2build.h>
#include FT_FONT_FORMATS_H
#include FT_FREETYPE_H
#include FT_MODULE_H

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>

static constexpr int IMG_W = 48;
static constexpr int IMG_H = 48;

static void printHex(const char *tag, const uint8_t *buf, size_t n)
{
    printf("HEX %s %zu ", tag, n);
    for (size_t i = 0; i < n; ++i)
        printf("%02x", buf[i]);
    printf("\n");
}

static void extractLuma(const QImage &img, uint8_t out[IMG_W * IMG_H])
{
    for (int y = 0; y < IMG_H; ++y) {
        const QRgb *row = reinterpret_cast<const QRgb *>(img.constScanLine(y));
        for (int x = 0; x < IMG_W; ++x) {
            int r = qRed(row[x]);
            int g = qGreen(row[x]);
            int b = qBlue(row[x]);
            out[y * IMG_W + x] = static_cast<uint8_t>((2126 * r + 7152 * g + 722 * b + 5000) / 10000);
        }
    }
}

int main(int argc, char **argv)
{
    qputenv("QT_QPA_PLATFORM", "offscreen");

    const char *loadMode = "fc";
    const char *fontPath = ".fonts/UnbrokenFont/Unbroken-Regular.ttf";
    int px = 10;

    for (int i = 1; i < argc; ++i) {
        if (strncmp(argv[i], "--load=", 7) == 0)
            loadMode = argv[i] + 7;
        else if (strncmp(argv[i], "--font=", 7) == 0)
            fontPath = argv[i] + 7;
        else if (strncmp(argv[i], "--px=", 5) == 0)
            px = atoi(argv[i] + 5);
    }

    QGuiApplication app(argc, argv);

    /* Confirm Fontconfig itself sees stemdarkening=false in this exact process */
    if (FcInit()) {
        char spec[128];
        snprintf(spec, sizeof(spec), "Unbroken:pixelsize=%d:weight=regular:slant=roman", px);
        FcPattern *req = FcNameParse(reinterpret_cast<const FcChar8 *>(spec));
        FcConfigSubstitute(nullptr, req, FcMatchPattern);
        FcDefaultSubstitute(req);
        FcResult res;
        FcPattern *pat = FcFontMatch(nullptr, req, &res);
        FcPatternDestroy(req);
        if (pat) {
            FcBool sd = FcTrue;
            FcResult sr = FcPatternGetBool(pat, "stemdarkening", 0, &sd);
            FcChar8 *file = nullptr;
            FcPatternGetString(pat, FC_FILE, 0, &file);
            printf("fc_file=%s\n", file ? reinterpret_cast<const char *>(file) : "(null)");
            printf("fc_stemdarkening_present=%d\n", sr == FcResultMatch ? 1 : 0);
            printf("fc_stemdarkening_val=%d\n", sr == FcResultMatch ? (sd ? 1 : 0) : -1);
            FcPatternDestroy(pat);
        }
    }

    QString family = QStringLiteral("Unbroken");
    if (strcmp(loadMode, "appfont") == 0) {
        int fid = QFontDatabase::addApplicationFont(QString::fromUtf8(fontPath));
        if (fid < 0) {
            fprintf(stderr, "QFontDatabase::addApplicationFont failed: %s\n", fontPath);
            return 1;
        }
        family = QFontDatabase::applicationFontFamilies(fid).at(0);
    }

    const auto *pi = QGuiApplicationPrivate::platformIntegration();
    double piGamma = pi ? pi->styleHint(QPlatformIntegration::FontSmoothingGamma).toReal() : -1.0;

    FT_Library ftLib = qt_getFreetype();
    FT_Bool ttNsd = 2;
    FT_Error ttErr = FT_Property_Get(ftLib, "truetype", "no-stem-darkening", &ttNsd);

    QFont font(family);
    font.setPixelSize(px);
    font.setWeight(QFont::Normal);
    font.setStyle(QFont::StyleNormal);
    font.setHintingPreference(QFont::PreferNoHinting);
    font.setStyleStrategy(QFont::StyleStrategy(QFont::PreferAntialias | QFont::NoSubpixelAntialias));

    QRawFont rawFont = QRawFont::fromFont(font);
    QFontEngine *fe = QRawFontPrivate::get(rawFont)->fontEngine;
    bool expA8 = fe ? fe->expectsGammaCorrectedBlending(QFontEngine::Format_A8) : false;
    bool expA32 = fe ? fe->expectsGammaCorrectedBlending(QFontEngine::Format_A32) : false;

    const char *ftFamily = "(null)";
    const char *ftFormat = "(null)";
    if (fe && fe->type() == QFontEngine::Freetype) {
        auto *ftFe = static_cast<QFontEngineFT *>(fe);
        FT_Face face = ftFe->non_locked_face();
        if (face) {
            if (face->family_name) ftFamily = face->family_name;
            const char *fmt = FT_Get_Font_Format(face);
            if (fmt) ftFormat = fmt;
        }
    }

    printf("qt_load_mode=%s\n", loadMode);
    printf("qt_resolved_family=%s\n", ftFamily);
    printf("qt_ft_format=%s\n", ftFormat);
    printf("qt_platform_gamma=%.3f\n", piGamma);
    printf("qt_ft_tt_err=%d\n", static_cast<int>(ttErr));
    printf("qt_ft_tt_no_stem_darkening=%d\n", static_cast<int>(ttNsd));
    printf("qt_expects_gamma_a8=%d\n", expA8 ? 1 : 0);
    printf("qt_expects_gamma_a32=%d\n", expA32 ? 1 : 0);

    /* Direct raw A8 glyph map from QFontEngineFT (isolates FreeType output inside Qt6) */
    const char glyphs[2] = { 'H', 'o' };
    for (int g = 0; g < 2; ++g) {
        uint8_t rawCanvas[IMG_W * IMG_H];
        memset(rawCanvas, 0, sizeof(rawCanvas));
        if (fe) {
            glyph_t gid = fe->glyphIndex(static_cast<uint>(glyphs[g]));
            QImage a8 = fe->alphaMapForGlyph(gid, QFixedPoint(), QTransform());
            for (int y = 0; y < a8.height() && y + 10 < IMG_H; ++y) {
                const uchar *row = a8.constScanLine(y);
                for (int x = 0; x < a8.width() && x + 10 < IMG_W; ++x)
                    rawCanvas[(y + 10) * IMG_W + (x + 10)] = row[x];
            }
        }
        char tag[32];
        snprintf(tag, sizeof(tag), "%c_RawA8", glyphs[g]);
        printHex(tag, rawCanvas, sizeof(rawCanvas));
    }

    /* Full QPainter composited output for BoW and WoB */
    const char *pols[2] = { "BoW", "WoB" };
    for (int g = 0; g < 2; ++g) {
        QString txt(QChar::fromLatin1(glyphs[g]));
        for (int p = 0; p < 2; ++p) {
            QImage img(IMG_W, IMG_H, QImage::Format_ARGB32_Premultiplied);
            img.fill(p == 0 ? qRgb(255, 255, 255) : qRgb(0, 0, 0));
            {
                QPainter painter(&img);
                painter.setFont(font);
                painter.setPen(p == 0 ? QColor(0, 0, 0) : QColor(255, 255, 255));
                painter.drawText(10, 32, txt);
            }
            uint8_t luma[IMG_W * IMG_H];
            extractLuma(img, luma);
            char tag[32];
            snprintf(tag, sizeof(tag), "%c_%s", glyphs[g], pols[p]);
            printHex(tag, luma, sizeof(luma));
        }
    }

    return 0;
}
