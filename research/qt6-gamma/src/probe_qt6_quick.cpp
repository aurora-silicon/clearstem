#include <QColor>
#include <QDir>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QImage>
#include <QOffscreenSurface>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickGraphicsDevice>
#include <QQuickItem>
#include <QQuickRenderControl>
#include <QQuickRenderTarget>
#include <QQuickWindow>
#include <QSurfaceFormat>
#include <rhi/qrhi.h>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <iostream>
#include <memory>
#include <vector>

struct FontSpec {
    const char *id;
    const char *format_label;
    const char *path;
};

struct ColorPair {
    const char *id;
    const char *fgHex;
    const char *bgHex;
    QRgb fg;
    QRgb bg;
};

struct RenderTypeSpec {
    const char *id;
    const char *qmlEnum;
};

static double srgbToLinear(double c)
{
    if (c <= 0.04045)
        return c / 12.92;
    return std::pow((c + 0.055) / 1.055, 2.4);
}

static double rgbLumSrgb(QRgb px)
{
    return 0.2126 * (qRed(px) / 255.0) + 0.7152 * (qGreen(px) / 255.0) + 0.0722 * (qBlue(px) / 255.0);
}

static double rgbLumLinear(QRgb px)
{
    return 0.2126 * srgbToLinear(qRed(px) / 255.0)
           + 0.7152 * srgbToLinear(qGreen(px) / 255.0)
           + 0.0722 * srgbToLinear(qBlue(px) / 255.0);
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

            if ((px & 0x00ffffffu) != (bg & 0x00ffffffu))
                m.nonBgPixels++;
            if (qRed(px) != qGreen(px) || qGreen(px) != qBlue(px))
                m.chromaDiffPixels++;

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

int main(int argc, char *argv[])
{
    bool printHeader = false;
    QString ftMode = QStringLiteral("stock");
    QString dumpDir;

    for (int i = 1; i < argc; ++i) {
        QString arg = QString::fromLocal8Bit(argv[i]);
        if (arg == QLatin1String("--header"))
            printHeader = true;
        else if (arg.startsWith(QLatin1String("--ft-mode=")))
            ftMode = arg.mid(10);
        else if (arg.startsWith(QLatin1String("--dump-dir=")))
            dumpDir = arg.mid(11);
    }

    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
    QGuiApplication app(argc, argv);

    if (!dumpDir.isEmpty())
        QDir().mkpath(dumpDir);

    // Initialize offscreen GL RHI (no visible window ever created)
    QSurfaceFormat fmt;
    fmt.setDepthBufferSize(24);
    fmt.setStencilBufferSize(8);
    fmt.setRenderableType(QSurfaceFormat::OpenGL);
    std::unique_ptr<QOffscreenSurface> fallbackSurface(QRhiGles2InitParams::newFallbackSurface(fmt));
    QRhiGles2InitParams rhiParams;
    rhiParams.format = fmt;
    rhiParams.fallbackSurface = fallbackSurface.get();

    std::unique_ptr<QRhi> rhi(QRhi::create(QRhi::OpenGLES2, &rhiParams));
    if (!rhi) {
        std::cerr << "ERROR: Failed to initialize offscreen OpenGL QRhi\n";
        return 2;
    }

    const int imgW = 720;
    const int imgH = 72;
    const QSize texSize(imgW, imgH);

    std::unique_ptr<QRhiTexture> colorTex(
        rhi->newTexture(QRhiTexture::RGBA8, texSize, 1,
                        QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
    if (!colorTex->create()) {
        std::cerr << "ERROR: Failed to create QRhiTexture\n";
        return 3;
    }

    std::unique_ptr<QRhiRenderBuffer> dsBuf(
        rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, texSize, 1));
    if (!dsBuf->create()) {
        std::cerr << "ERROR: Failed to create depth-stencil buffer\n";
        return 4;
    }

    QRhiTextureRenderTargetDescription rtDesc;
    rtDesc.setColorAttachments({colorTex.get()});
    rtDesc.setDepthStencilBuffer(dsBuf.get());
    std::unique_ptr<QRhiTextureRenderTarget> rt(rhi->newTextureRenderTarget(rtDesc));
    std::unique_ptr<QRhiRenderPassDescriptor> rpDesc(rt->newCompatibleRenderPassDescriptor());
    rt->setRenderPassDescriptor(rpDesc.get());
    if (!rt->create()) {
        std::cerr << "ERROR: Failed to create QRhiTextureRenderTarget\n";
        return 5;
    }

    QQuickRenderControl renderControl;
    QQuickWindow quickWindow(&renderControl);
    quickWindow.setGeometry(0, 0, imgW, imgH);
    quickWindow.setGraphicsDevice(QQuickGraphicsDevice::fromRhi(rhi.get()));

    if (!renderControl.initialize()) {
        std::cerr << "ERROR: QQuickRenderControl::initialize() failed\n";
        return 6;
    }

    quickWindow.setRenderTarget(QQuickRenderTarget::fromRhiRenderTarget(rt.get()));

    const std::vector<FontSpec> fonts = {
        {"InterVariable", "TrueType", "/usr/share/fonts/inter/InterVariable.ttf"},
        {"IBMPlexSans", "TrueType", "/home/dj/.t3/scratch/2026-12-25-hm-i-want-a-safari-4dc47dd4/clearstem/research/ibm-plex/.fonts/IBMPlexSans-Regular-1.3.6.ttf"},
        {"SourceSerif4", "CFF", "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf"},
        {"GeistMono", "CFF", "/usr/share/fonts/OTF/GeistMonoNerdFont-Regular.otf"},
    };

    std::vector<QString> loadedFamilies;
    for (const auto &f : fonts) {
        int id = QFontDatabase::addApplicationFont(QString::fromUtf8(f.path));
        if (id < 0) {
            std::cerr << "ERROR: Failed to load font: " << f.path << "\n";
            return 1;
        }
        loadedFamilies.push_back(QFontDatabase::applicationFontFamilies(id).first());
    }

    const std::vector<int> sizes = {13, 15, 18, 24};
    const std::vector<RenderTypeSpec> renderTypes = {
        {"QtRendering", "Text.QtRendering"},
        {"NativeRendering", "Text.NativeRendering"},
    };
    const std::vector<ColorPair> colors = {
        {"BoW", "#000000", "#FFFFFF", qRgb(0, 0, 0), qRgb(255, 255, 255)},
        {"WoB", "#FFFFFF", "#000000", qRgb(255, 255, 255), qRgb(0, 0, 0)},
        {"DarkUI", "#CDD6F4", "#1E1E2E", qRgb(0xCD, 0xD6, 0xF4), qRgb(0x1E, 0x1E, 0x2E)},
    };

    QQmlEngine engine;
    const QString sampleText = QStringLiteral("Hamburgefonstiv 0123456789 The quick brown fox");

    if (printHeader) {
        std::cout << "ft_mode,render_type,font_id,ft_format,family,px_size,color_pair,"
                     "srgb_ink,phys_ink,contrast_energy,non_bg_px,chroma_diff_px\n";
    }

    for (size_t fi = 0; fi < fonts.size(); ++fi) {
        const auto &f = fonts[fi];
        const QString &family = loadedFamilies[fi];

        for (const auto &rtSpec : renderTypes) {
            for (int px : sizes) {
                for (const auto &cp : colors) {
                    QString qmlCode = QStringLiteral(
                        "import QtQuick\n"
                        "Rectangle {\n"
                        "    width: %1; height: %2\n"
                        "    color: \"%3\"\n"
                        "    Text {\n"
                        "        x: 16; anchors.verticalCenter: parent.verticalCenter\n"
                        "        text: \"%4\"\n"
                        "        color: \"%5\"\n"
                        "        font.family: \"%6\"\n"
                        "        font.pixelSize: %7\n"
                        "        font.hintingPreference: Font.PreferNoHinting\n"
                        "        renderType: %8\n"
                        "    }\n"
                        "}\n")
                                          .arg(imgW)
                                          .arg(imgH)
                                          .arg(QString::fromLatin1(cp.bgHex))
                                          .arg(sampleText)
                                          .arg(QString::fromLatin1(cp.fgHex))
                                          .arg(family)
                                          .arg(px)
                                          .arg(QString::fromLatin1(rtSpec.qmlEnum));

                    QQmlComponent comp(&engine);
                    comp.setData(qmlCode.toUtf8(), QUrl(QStringLiteral("probe.qml")));
                    if (comp.status() != QQmlComponent::Ready) {
                        std::cerr << "QML status=" << comp.status() << " error: "
                                  << comp.errorString().toStdString() << "\n";
                        return 7;
                    }

                    std::unique_ptr<QQuickItem> rootItem(qobject_cast<QQuickItem *>(comp.create()));
                    if (!rootItem) {
                        std::cerr << "ERROR: Failed to instantiate QQuickItem\n";
                        return 8;
                    }
                    rootItem->setParentItem(quickWindow.contentItem());
                    rootItem->setSize(QSizeF(imgW, imgH));
                    quickWindow.setColor(QColor(QString::fromLatin1(cp.bgHex)));

                    renderControl.polishItems();
                    renderControl.beginFrame();
                    renderControl.sync();
                    renderControl.render();

                    bool readbackCompleted = false;
                    QRhiReadbackResult rbResult;
                    rbResult.completed = [&]() { readbackCompleted = true; };

                    QRhiCommandBuffer *cb = renderControl.commandBuffer();
                    QRhiResourceUpdateBatch *u = rhi->nextResourceUpdateBatch();
                    u->readBackTexture(QRhiReadbackDescription(colorTex.get()), &rbResult);
                    cb->resourceUpdate(u);

                    renderControl.endFrame();
                    rhi->finish();

                    if (!readbackCompleted || rbResult.data.isEmpty()) {
                        std::cerr << "ERROR: Texture readback failed\n";
                        return 9;
                    }

                    QImage rawImg(reinterpret_cast<const uchar *>(rbResult.data.constData()),
                                  rbResult.pixelSize.width(),
                                  rbResult.pixelSize.height(),
                                  QImage::Format_RGBA8888);
                    QImage img = rawImg.convertToFormat(QImage::Format_ARGB32);
                    if (rhi->isYUpInFramebuffer())
                        img = img.flipped(Qt::Vertical);

                    if (!dumpDir.isEmpty()) {
                        QString fname = QStringLiteral("%1/%2_%3_%4_%5px_%6.png")
                                            .arg(dumpDir, ftMode, QString::fromUtf8(rtSpec.id),
                                                 QString::fromUtf8(f.id))
                                            .arg(px)
                                            .arg(QString::fromUtf8(cp.id));
                        img.save(fname);
                    }

                    ImageMetrics im = measureImage(img, cp.fg, cp.bg);
                    printf("%s,%s,%s,%s,\"%s\",%d,%s,%.4f,%.4f,%.4f,%d,%d\n",
                           ftMode.toUtf8().constData(),
                           rtSpec.id,
                           f.id,
                           f.format_label,
                           family.toUtf8().constData(),
                           px,
                           cp.id,
                           im.srgbInk,
                           im.physInk,
                           im.contrastEnergy,
                           im.nonBgPixels,
                           im.chromaDiffPixels);

                    rootItem->setParentItem(nullptr);
                }
            }
        }
    }

    return 0;
}
