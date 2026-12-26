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

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <iostream>
#include <memory>
#include <vector>

struct FontSpec {
    const char *id;
    const char *path;
    const char *sampleUtf8;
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
    return 0.2126 * (qRed(px) / 255.0)
           + 0.7152 * (qGreen(px) / 255.0)
           + 0.0722 * (qBlue(px) / 255.0);
}

static double rgbLumLinear(QRgb px)
{
    return 0.2126 * srgbToLinear(qRed(px) / 255.0)
           + 0.7152 * srgbToLinear(qGreen(px) / 255.0)
           + 0.0722 * srgbToLinear(qBlue(px) / 255.0);
}

struct Metrics {
    double srgbInk = 0.0;
    double physInk = 0.0;
    double horizSharpness = 0.0;
    double vertSharpness = 0.0;
    int nonBgPx = 0;
    int chromaPx = 0;
    double maxChroma = 0.0;
    uint64_t hash = 14695981039346656037ULL;
};

static Metrics measureImage(const QImage &img, QRgb fg, QRgb bg)
{
    Metrics m;
    const int w = img.width();
    const int h = img.height();

    const double fgS = rgbLumSrgb(fg);
    const double bgS = rgbLumSrgb(bg);
    const double fgL = rgbLumLinear(fg);
    const double bgL = rgbLumLinear(bg);
    const double denomS = std::abs(fgS - bgS);
    const double denomL = std::abs(fgL - bgL);

    std::vector<double> cov(static_cast<size_t>(w) * h, 0.0);

    for (int y = 0; y < h; ++y) {
        const QRgb *line = reinterpret_cast<const QRgb *>(img.constScanLine(y));
        for (int x = 0; x < w; ++x) {
            QRgb px = line[x];
            uint32_t rgb = px & 0x00ffffffu;
            m.hash ^= (rgb & 0xffu); m.hash *= 1099511628211ULL;
            m.hash ^= ((rgb >> 8) & 0xffu); m.hash *= 1099511628211ULL;
            m.hash ^= ((rgb >> 16) & 0xffu); m.hash *= 1099511628211ULL;

            if (rgb != (bg & 0x00ffffffu)) {
                m.nonBgPx++;
                int r = qRed(px), g = qGreen(px), b = qBlue(px);
                int cdiff = std::max({std::abs(r - g), std::abs(g - b), std::abs(r - b)});
                if (cdiff > 2) {
                    m.chromaPx++;
                    if (cdiff / 255.0 > m.maxChroma)
                        m.maxChroma = cdiff / 255.0;
                }
            }

            double cs = denomS > 1e-9 ? std::abs(rgbLumSrgb(px) - bgS) / denomS : 0.0;
            double cl = denomL > 1e-9 ? std::abs(rgbLumLinear(px) - bgL) / denomL : 0.0;
            m.srgbInk += cs;
            m.physInk += cl;
            cov[static_cast<size_t>(y) * w + x] = cl;
        }
    }

    double vySum = 0.0, vySq = 0.0, vxSum = 0.0, vxSq = 0.0;
    for (int y = 1; y < h; ++y) {
        for (int x = 1; x < w; ++x) {
            double c = cov[static_cast<size_t>(y) * w + x];
            double dy = std::abs(c - cov[static_cast<size_t>(y - 1) * w + x]);
            double dx = std::abs(c - cov[static_cast<size_t>(y) * w + (x - 1)]);
            vySum += dy; vySq += dy * dy;
            vxSum += dx; vxSq += dx * dx;
        }
    }
    m.horizSharpness = vySum > 1e-9 ? (vySq / vySum) : 0.0;
    m.vertSharpness = vxSum > 1e-9 ? (vxSq / vxSum) : 0.0;
    return m;
}

int main(int argc, char **argv)
{
    QGuiApplication::setHighDpiScaleFactorRoundingPolicy(
        Qt::HighDpiScaleFactorRoundingPolicy::PassThrough);
    QGuiApplication app(argc, argv);

    QString cfgLabel = "default";
    bool printHeader = false;
    QString dumpDir;
    for (int i = 1; i < argc; ++i) {
        QString a = QString::fromLocal8Bit(argv[i]);
        if (a == "--label" && i + 1 < argc) cfgLabel = QString::fromLocal8Bit(argv[++i]);
        else if (a == "--header") printHeader = true;
        else if (a == "--dump" && i + 1 < argc) dumpDir = QString::fromLocal8Bit(argv[++i]);
    }
    if (!dumpDir.isEmpty())
        QDir().mkpath(dumpDir);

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
        std::cerr << "ERROR: Failed to initialize OpenGL QRhi\n";
        return 2;
    }

    const int imgW = 640;
    const int imgH = 64;
    const QSize texSize(imgW, imgH);

    std::unique_ptr<QRhiTexture> colorTex(
        rhi->newTexture(QRhiTexture::RGBA8, texSize, 1,
                        QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
    if (!colorTex->create()) return 3;

    std::unique_ptr<QRhiRenderBuffer> dsBuf(
        rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, texSize, 1));
    if (!dsBuf->create()) return 4;

    QRhiTextureRenderTargetDescription rtDesc;
    rtDesc.setColorAttachments({colorTex.get()});
    rtDesc.setDepthStencilBuffer(dsBuf.get());
    std::unique_ptr<QRhiTextureRenderTarget> rt(rhi->newTextureRenderTarget(rtDesc));
    std::unique_ptr<QRhiRenderPassDescriptor> rpDesc(rt->newCompatibleRenderPassDescriptor());
    rt->setRenderPassDescriptor(rpDesc.get());
    if (!rt->create()) return 5;

    QQuickRenderControl renderControl;
    QQuickWindow quickWindow(&renderControl);
    quickWindow.setGeometry(0, 0, imgW, imgH);
    quickWindow.setGraphicsDevice(QQuickGraphicsDevice::fromRhi(rhi.get()));
    if (!renderControl.initialize()) return 6;
    quickWindow.setRenderTarget(QQuickRenderTarget::fromRhiRenderTarget(rt.get()));

    const std::vector<FontSpec> fonts = {
        {"AdwaitaSans", "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
         "Hamburgefonstiv aeog08 Niri Noctalia 125%"},
        {"NotoSerif", "/usr/share/fonts/noto/NotoSerif-Regular.ttf",
         "Hamburgefonstiv aeog08 Typography 142 PPI"},
        {"JetBrainsMono", "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
         "fn main() { let x = 0x8a; /* != >= */ }"},
        {"NotoSansArabic", "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
         "\xd8\xa7\xd9\x84\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85 \xd8\xb9\xd9\x84\xd9\x8a\xd9\x83\xd9\x85 \xd8\xa7\xd9\x84\xd8\xb9\xd8\xb1\xd8\xa8\xd9\x8a\xd8\xa9"},
    };

    std::vector<QString> families;
    for (const auto &f : fonts) {
        int id = QFontDatabase::addApplicationFont(QString::fromUtf8(f.path));
        if (id < 0) {
            std::cerr << "ERROR: cannot load " << f.path << "\n";
            return 1;
        }
        families.push_back(QFontDatabase::applicationFontFamilies(id).first());
    }

    const std::vector<RenderTypeSpec> rtypes = {
        {"NativeRendering", "Text.NativeRendering"},
        {"DistanceField",   "Text.QtRendering"},
        {"CurveRendering",  "Text.CurveRendering"},
    };

    const std::vector<ColorPair> colors = {
        {"BoW", "#000000", "#FFFFFF", qRgb(0, 0, 0), qRgb(255, 255, 255)},
        {"WoB", "#FFFFFF", "#000000", qRgb(255, 255, 255), qRgb(0, 0, 0)},
    };

    // Physical pixel sizes matching 9pt, 10pt, 12pt at 125% scaling (120 DPI): 15, 17, 20 px
    const std::vector<int> sizes = {15, 17, 20};

    QQmlEngine engine;
    if (printHeader) {
        std::cout << "config,render_type,font,px_size,polarity,implicit_width,"
                     "srgb_ink,phys_ink,horiz_sharpness,vert_sharpness,"
                     "non_bg_px,chroma_px,max_chroma,pixel_hash\n";
    }

    for (size_t fi = 0; fi < fonts.size(); ++fi) {
        for (const auto &rtSpec : rtypes) {
            for (int px : sizes) {
                for (const auto &cp : colors) {
                    QString qml = QStringLiteral(
                        "import QtQuick\n"
                        "Rectangle {\n"
                        "    width: %1; height: %2\n"
                        "    color: \"%3\"\n"
                        "    Text {\n"
                        "        id: lbl\n"
                        "        x: 16; anchors.verticalCenter: parent.verticalCenter\n"
                        "        text: \"%4\"\n"
                        "        color: \"%5\"\n"
                        "        font.family: \"%6\"\n"
                        "        font.pixelSize: %7\n"
                        "        renderType: %8\n"
                        "    }\n"
                        "    property real measuredWidth: lbl.implicitWidth\n"
                        "}\n")
                        .arg(imgW).arg(imgH)
                        .arg(cp.bgHex)
                        .arg(QString::fromUtf8(fonts[fi].sampleUtf8))
                        .arg(cp.fgHex)
                        .arg(families[fi])
                        .arg(px)
                        .arg(rtSpec.qmlEnum);

                    QQmlComponent comp(&engine);
                    comp.setData(qml.toUtf8(), QUrl());
                    if (comp.isError()) {
                        std::cerr << "QML error: " << comp.errorString().toStdString() << "\n";
                        return 7;
                    }
                    std::unique_ptr<QObject> obj(comp.create());
                    QQuickItem *rootItem = qobject_cast<QQuickItem *>(obj.get());
                    rootItem->setParentItem(quickWindow.contentItem());
                    double impW = rootItem->property("measuredWidth").toDouble();

                    renderControl.polishItems();
                    renderControl.beginFrame();
                    renderControl.sync();
                    renderControl.render();
                    renderControl.endFrame();

                    QRhiCommandBuffer *cb = nullptr;
                    QRhiReadbackResult rbResult;
                    bool rbDone = false;
                    rbResult.completed = [&rbDone]() { rbDone = true; };

                    rhi->beginOffscreenFrame(&cb);
                    QRhiResourceUpdateBatch *u = rhi->nextResourceUpdateBatch();
                    u->readBackTexture(QRhiReadbackDescription(colorTex.get()), &rbResult);
                    cb->resourceUpdate(u);
                    rhi->endOffscreenFrame();

                    QImage img(reinterpret_cast<const uchar *>(rbResult.data.constData()),
                               rbResult.pixelSize.width(), rbResult.pixelSize.height(),
                               QImage::Format_RGBA8888);
                    img = img.convertToFormat(QImage::Format_ARGB32);
                    if (rhi->isYUpInFramebuffer())
                        img = img.flipped(Qt::Vertical);

                    Metrics m = measureImage(img, cp.fg, cp.bg);
                    std::printf("%s,%s,%s,%d,%s,%.3f,%.2f,%.2f,%.4f,%.4f,%d,%d,%.4f,%016llx\n",
                                cfgLabel.toUtf8().constData(),
                                rtSpec.id, fonts[fi].id, px, cp.id, impW,
                                m.srgbInk, m.physInk, m.horizSharpness, m.vertSharpness,
                                m.nonBgPx, m.chromaPx, m.maxChroma,
                                static_cast<unsigned long long>(m.hash));

                    if (!dumpDir.isEmpty() && px == 17) {
                        QString fn = QStringLiteral("%1/%2_%3_%4_%5.png")
                                         .arg(dumpDir, cfgLabel, rtSpec.id, fonts[fi].id, cp.id);
                        img.save(fn);
                    }
                    rootItem->setParentItem(nullptr);
                }
            }
        }
    }
    return 0;
}
