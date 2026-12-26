#include <QApplication>
#include <QColor>
#include <QCommandLineParser>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QImage>
#include <QPainter>
#include <QRawFont>
#include <QStyleHints>
#include <QTextStream>

#include <private/qcolortrclut_p.h>
#include <private/qfontengine_ft_p.h>
#include <private/qfontengine_p.h>
#include <private/qguiapplication_p.h>
#include <private/qrawfont_p.h>
#include <qpa/qplatformintegration.h>

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_FONT_FORMATS_H
#include FT_MODULE_H

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <iostream>
#include <vector>

struct FontSpec {
    const char *id;
    const char *format_label;
    const char *path;
};

struct ColorPair {
    const char *id;
    QRgb fg;
    QRgb bg;
};

struct HintSpec {
    const char *id;
    QFont::HintingPreference pref;
};

static double srgbToLinear(double c)
{
    if (c <= 0.04045)
        return c / 12.92;
    return std::pow((c + 0.055) / 1.055, 2.4);
}

static double rgbLumSrgb(QRgb px)
{
    double r = qRed(px) / 255.0;
    double g = qGreen(px) / 255.0;
    double b = qBlue(px) / 255.0;
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

static double rgbLumLinear(QRgb px)
{
    double r = srgbToLinear(qRed(px) / 255.0);
    double g = srgbToLinear(qGreen(px) / 255.0);
    double b = srgbToLinear(qBlue(px) / 255.0);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

struct ImageMetrics {
    double srgbInk = 0.0;
    double physInk = 0.0;
    double contrastEnergy = 0.0;
    int nonBgPixels = 0;
    int chromaDiffPixels = 0;
};

static ImageMetrics measureImage(const QImage &img, QRgb fg, QRgb bg)
{
    ImageMetrics m;
    const int w = img.width();
    const int h = img.height();

    const double fgLumSrgb = rgbLumSrgb(fg);
    const double bgLumSrgb = rgbLumSrgb(bg);
    const double fgLumLin = rgbLumLinear(fg);
    const double bgLumLin = rgbLumLinear(bg);

    const double denomSrgb = std::abs(fgLumSrgb - bgLumSrgb);
    const double denomLin = std::abs(fgLumLin - bgLumLin);

    std::vector<double> lumGrid(static_cast<size_t>(w) * static_cast<size_t>(h), 0.0);

    for (int y = 0; y < h; ++y) {
        const QRgb *line = reinterpret_cast<const QRgb *>(img.constScanLine(y));
        for (int x = 0; x < w; ++x) {
            QRgb px = line[x];
            double ls = rgbLumSrgb(px);
            double ll = rgbLumLinear(px);
            lumGrid[static_cast<size_t>(y) * w + x] = ll;

            if ((px & 0x00ffffffu) != (bg & 0x00ffffffu)) {
                m.nonBgPixels++;
            }
            if (qRed(px) != qGreen(px) || qGreen(px) != qBlue(px)) {
                m.chromaDiffPixels++;
            }

            if (denomSrgb > 1e-6) {
                double frac = (ls - bgLumSrgb) / (fgLumSrgb - bgLumSrgb);
                m.srgbInk += std::clamp(frac, 0.0, 1.0);
            }
            if (denomLin > 1e-6) {
                double fracLin = (ll - bgLumLin) / (fgLumLin - bgLumLin);
                m.physInk += std::clamp(fracLin, 0.0, 1.0);
            }
        }
    }

    for (int y = 0; y + 1 < h; ++y) {
        for (int x = 0; x + 1 < w; ++x) {
            double c = lumGrid[static_cast<size_t>(y) * w + x];
            double rx = lumGrid[static_cast<size_t>(y) * w + (x + 1)];
            double dy = lumGrid[static_cast<size_t>(y + 1) * w + x];
            m.contrastEnergy += std::abs(rx - c) + std::abs(dy - c);
        }
    }

    return m;
}

// Compute exact Qt QColorTrcLut gamma-blended A8 image from a raw A8 coverage map
// (matching qdrawhelper.cpp:grayBlendPixel with colorProfileForA8Text()).
static QImage simulateGammaBlendedA8(const QImage &naiveWoB, QRgb fg, QRgb bg, float gamma)
{
    auto lut = QColorTrcLut::fromGamma(gamma);
    const QRgba64 fgLin = lut->toLinear64(fg);
    const QRgba64 bgLin = lut->toLinear64(bg);

    QImage out(naiveWoB.size(), QImage::Format_ARGB32_Premultiplied);
    const int w = naiveWoB.width();
    const int h = naiveWoB.height();

    auto interp255 = [](quint16 a, int alpha, quint16 b, int invAlpha) -> quint16 {
        return static_cast<quint16>((static_cast<quint32>(a) * alpha + static_cast<quint32>(b) * invAlpha + 127) / 255);
    };

    for (int y = 0; y < h; ++y) {
        const QRgb *covLine = reinterpret_cast<const QRgb *>(naiveWoB.constScanLine(y));
        QRgb *dstLine = reinterpret_cast<QRgb *>(out.scanLine(y));
        for (int x = 0; x < w; ++x) {
            // In naive WoB (#FFF on #000, gamma=1.0), pixel red == exact A8 coverage byte!
            int cov = qRed(covLine[x]);
            if (cov == 0) {
                dstLine[x] = bg;
            } else if (cov == 255) {
                dstLine[x] = fg;
            } else {
                QRgba64 blend = QRgba64::fromRgba64(
                    interp255(fgLin.red(), cov, bgLin.red(), 255 - cov),
                    interp255(fgLin.green(), cov, bgLin.green(), 255 - cov),
                    interp255(fgLin.blue(), cov, bgLin.blue(), 255 - cov),
                    65535);
                dstLine[x] = lut->fromLinear64(blend);
            }
        }
    }
    return out;
}

// Helper to inspect QFontEngineFT's internal glyph coverage sum directly
static double measureRawGlyphCoverageSum(QFontEngine *fe, const QString &text, QFontEngine::GlyphFormat fmt)
{
    if (!fe)
        return -1.0;
    double sum = 0.0;
    for (QChar ch : text) {
        glyph_t gid = fe->glyphIndex(ch.unicode());
        if (!gid)
            continue;
        QImage alpha = (fmt == QFontEngine::Format_A32)
                           ? fe->alphaRGBMapForGlyph(gid, QFixedPoint(), QTransform())
                           : fe->alphaMapForGlyph(gid, QFixedPoint(), QTransform());
        if (alpha.isNull())
            continue;
        if (alpha.format() == QImage::Format_Indexed8 || alpha.format() == QImage::Format_Grayscale8 || alpha.format() == QImage::Format_Alpha8) {
            for (int y = 0; y < alpha.height(); ++y) {
                const uchar *row = alpha.constScanLine(y);
                for (int x = 0; x < alpha.width(); ++x)
                    sum += row[x] / 255.0;
            }
        } else {
            for (int y = 0; y < alpha.height(); ++y) {
                const QRgb *row = reinterpret_cast<const QRgb *>(alpha.constScanLine(y));
                for (int x = 0; x < alpha.width(); ++x)
                    sum += (qRed(row[x]) + qGreen(row[x]) + qBlue(row[x])) / (3.0 * 255.0);
            }
        }
    }
    return sum;
}

static int runQueryPlatform(bool printHeader)
{
    const auto *pi = QGuiApplicationPrivate::platformIntegration();
    double piGamma = pi ? pi->styleHint(QPlatformIntegration::FontSmoothingGamma).toReal() : -1.0;
    double shGamma = QGuiApplication::styleHints() ? QGuiApplication::styleHints()->fontSmoothingGamma() : -1.0;

    FT_Library ftLib = qt_getFreetype();
    FT_Bool cffNsd = 2, ttNsd = 2, afNsd = 2;
    FT_Error cffErr = FT_Property_Get(ftLib, "cff", "no-stem-darkening", &cffNsd);
    FT_Error ttErr = FT_Property_Get(ftLib, "truetype", "no-stem-darkening", &ttNsd);
    FT_Error afErr = FT_Property_Get(ftLib, "autofitter", "no-stem-darkening", &afNsd);

    QByteArray ftPropsEnv = qgetenv("FREETYPE_PROPERTIES");
    QByteArray platformName = QGuiApplication::platformName().toUtf8();

    if (printHeader) {
        std::cout << "platform,pi_font_smoothing_gamma,stylehints_gamma,"
                     "ft_cff_err,ft_cff_nsd,ft_tt_err,ft_tt_nsd,ft_af_err,ft_af_nsd,"
                     "freetype_properties_env\n";
    }
    std::cout << platformName.constData() << ","
              << piGamma << ","
              << shGamma << ","
              << cffErr << "," << static_cast<int>(cffNsd) << ","
              << ttErr << "," << static_cast<int>(ttNsd) << ","
              << afErr << "," << static_cast<int>(afNsd) << ","
              << "\"" << ftPropsEnv.constData() << "\"\n";
    return 0;
}

int main(int argc, char *argv[])
{
    bool queryPlatformOnly = false;
    bool printHeader = false;
    QString ftMode = QStringLiteral("stock");
    QString maskMode = QStringLiteral("A8");
    QString dumpDir;

    for (int i = 1; i < argc; ++i) {
        QString arg = QString::fromLocal8Bit(argv[i]);
        if (arg == QLatin1String("--query-platform"))
            queryPlatformOnly = true;
        else if (arg == QLatin1String("--header"))
            printHeader = true;
        else if (arg.startsWith(QLatin1String("--ft-mode=")))
            ftMode = arg.mid(10);
        else if (arg.startsWith(QLatin1String("--mask-mode=")))
            maskMode = arg.mid(12);
        else if (arg.startsWith(QLatin1String("--dump-dir=")))
            dumpDir = arg.mid(11);
    }

    QApplication app(argc, argv);

    if (queryPlatformOnly)
        return runQueryPlatform(printHeader);

    if (!dumpDir.isEmpty())
        QDir().mkpath(dumpDir);

    const std::vector<FontSpec> fonts = {
        {"InterVariable", "TrueType", "/usr/share/fonts/inter/InterVariable.ttf"},
        {"IBMPlexSans", "TrueType", "/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem/research/ibm-plex/.fonts/IBMPlexSans-Regular-1.3.6.ttf"},
        {"SourceSerif4", "CFF", "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf"},
        {"GeistMono", "CFF", "/usr/share/fonts/OTF/GeistMonoNerdFont-Regular.otf"},
    };

    const std::vector<int> sizes = {13, 15, 18, 24};
    const std::vector<HintSpec> hints = {
        {"HintNone", QFont::PreferNoHinting},
        {"HintLight", QFont::PreferVerticalHinting},
        {"HintFull", QFont::PreferFullHinting},
    };
    const std::vector<ColorPair> colors = {
        {"BoW", qRgb(0, 0, 0), qRgb(255, 255, 255)},
        {"WoB", qRgb(255, 255, 255), qRgb(0, 0, 0)},
        {"DarkUI", qRgb(0xCD, 0xD6, 0xF4), qRgb(0x1E, 0x1E, 0x2E)},
        {"BlueOnWhite", qRgb(0x00, 0x7A, 0xFF), qRgb(255, 255, 255)},
    };

    const QString sampleText = QStringLiteral("Hamburgefonstiv 0123456789 The quick brown fox");

    // Load application fonts
    std::vector<QString> loadedFamilies;
    loadedFamilies.reserve(fonts.size());
    for (const auto &f : fonts) {
        int id = QFontDatabase::addApplicationFont(QString::fromUtf8(f.path));
        if (id < 0) {
            std::cerr << "ERROR: Failed to load font: " << f.path << "\n";
            return 1;
        }
        QStringList fams = QFontDatabase::applicationFontFamilies(id);
        if (fams.isEmpty()) {
            std::cerr << "ERROR: No families for font: " << f.path << "\n";
            return 1;
        }
        loadedFamilies.push_back(fams.first());
    }

    const double gammaVal = QGuiApplicationPrivate::platformIntegration()
                                ->styleHint(QPlatformIntegration::FontSmoothingGamma)
                                .toReal();

    if (printHeader) {
        std::cout << "ft_mode,mask_mode,font_id,ft_format,family,px_size,hint_mode,color_pair,"
                     "platform_gamma,expects_gamma_a8,expects_gamma_a32,fe_glyph_format,"
                     "raw_cov_sum,srgb_ink,phys_ink,contrast_energy,non_bg_px,chroma_diff_px,"
                     "sim_g17_srgb_ink,sim_g17_phys_ink,sim_g17_contrast\n";
    }

    for (size_t fi = 0; fi < fonts.size(); ++fi) {
        const auto &f = fonts[fi];
        const QString &family = loadedFamilies[fi];

        for (int px : sizes) {
            for (const auto &hs : hints) {
                QFont font(family);
                font.setPixelSize(px);
                font.setHintingPreference(hs.pref);
                font.setWeight(QFont::Normal);
                font.setStyle(QFont::StyleNormal);

                if (maskMode == QLatin1String("A8")) {
                    font.setStyleStrategy(QFont::StyleStrategy(QFont::PreferAntialias | QFont::NoSubpixelAntialias));
                } else {
                    font.setStyleStrategy(QFont::PreferAntialias);
                }

                QRawFont rawFont = QRawFont::fromFont(font);
                QFontEngine *fe = QRawFontPrivate::get(rawFont)->fontEngine;
                bool expA8 = fe ? fe->expectsGammaCorrectedBlending(QFontEngine::Format_A8) : false;
                bool expA32 = fe ? fe->expectsGammaCorrectedBlending(QFontEngine::Format_A32) : false;
                int feFmt = fe ? static_cast<int>(fe->glyphFormat) : -1;

                // Inspect actual FreeType format via QFontEngineFT
                QString actualFtFmt = QString::fromUtf8(f.format_label);
                if (fe && fe->type() == QFontEngine::Freetype) {
                    auto *ftFe = static_cast<QFontEngineFT *>(fe);
                    FT_Face ftFace = ftFe->non_locked_face();
                    if (ftFace) {
                        const char *fmtStr = FT_Get_Font_Format(ftFace);
                        if (fmtStr)
                            actualFtFmt = QString::fromLatin1(fmtStr);
                    }
                }

                QFontEngine::GlyphFormat rawFmt = (maskMode == QLatin1String("A32"))
                                                      ? QFontEngine::Format_A32
                                                      : QFontEngine::Format_A8;
                double rawCovSum = measureRawGlyphCoverageSum(fe, sampleText, rawFmt);

                // First render WoB so we can extract exact A8 coverage when expectsGammaCorrectedBlending==false
                const int imgW = 720;
                const int imgH = std::max(48, px * 3);
                const int baselineY = imgH / 2 + px / 3;

                QImage wobImg(imgW, imgH, QImage::Format_ARGB32_Premultiplied);
                wobImg.fill(qRgb(0, 0, 0));
                {
                    QPainter p(&wobImg);
                    p.setFont(font);
                    p.setPen(QColor(255, 255, 255));
                    p.drawText(16, baselineY, sampleText);
                }

                for (const auto &cp : colors) {
                    QImage img(imgW, imgH, QImage::Format_ARGB32_Premultiplied);
                    img.fill(cp.bg);
                    {
                        QPainter p(&img);
                        p.setFont(font);
                        p.setPen(QColor(cp.fg));
                        p.drawText(16, baselineY, sampleText);
                    }

                    if (!dumpDir.isEmpty()) {
                        QString fname = QStringLiteral("%1/%2_%3_%4_%5px_%6_%7.png")
                                            .arg(dumpDir, ftMode, maskMode, QString::fromUtf8(f.id))
                                            .arg(px)
                                            .arg(QString::fromUtf8(hs.id), QString::fromUtf8(cp.id));
                        img.save(fname);
                    }

                    ImageMetrics im = measureImage(img, cp.fg, cp.bg);

                    // For A8 when expectsGammaCorrectedBlending == false, simulate Qt's exact gamma 1.7 LUT!
                    // (For CFF where expA8 == true, wobImg is already gamma-blended, so invert gamma to recover coverage first,
                    //  or simply report actual metrics as the reference.)
                    double simSrgb = -1.0, simPhys = -1.0, simContrast = -1.0;
                    if (maskMode == QLatin1String("A8") && !expA8) {
                        QImage simImg = simulateGammaBlendedA8(wobImg, cp.fg, cp.bg, static_cast<float>(gammaVal));
                        ImageMetrics simM = measureImage(simImg, cp.fg, cp.bg);
                        simSrgb = simM.srgbInk;
                        simPhys = simM.physInk;
                        simContrast = simM.contrastEnergy;
                        if (!dumpDir.isEmpty()) {
                            QString fname = QStringLiteral("%1/%2_simG17_%3_%4_%5px_%6_%7.png")
                                                .arg(dumpDir, ftMode, maskMode, QString::fromUtf8(f.id))
                                                .arg(px)
                                                .arg(QString::fromUtf8(hs.id), QString::fromUtf8(cp.id));
                            simImg.save(fname);
                        }
                    }

                    printf("%s,%s,%s,%s,\"%s\",%d,%s,%s,%.3f,%d,%d,%d,%.4f,%.4f,%.4f,%.4f,%d,%d,%.4f,%.4f,%.4f\n",
                           ftMode.toUtf8().constData(),
                           maskMode.toUtf8().constData(),
                           f.id,
                           actualFtFmt.toUtf8().constData(),
                           family.toUtf8().constData(),
                           px,
                           hs.id,
                           cp.id,
                           gammaVal,
                           expA8 ? 1 : 0,
                           expA32 ? 1 : 0,
                           feFmt,
                           rawCovSum,
                           im.srgbInk,
                           im.physInk,
                           im.contrastEnergy,
                           im.nonBgPixels,
                           im.chromaDiffPixels,
                           simSrgb,
                           simPhys,
                           simContrast);
                }
            }
        }
    }

    return 0;
}
