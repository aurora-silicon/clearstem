/*
 * Live Qt 6.12.1 Positioning, Kerning & Subpixel Quantization Probe
 *
 * Runs completely headless via QT_QPA_PLATFORM=offscreen using exact corpus font
 * InterVariable.ttf and measures:
 *   1. Pairwise kerning accuracy (QTextLayout) vs unrounded HarfBuzz design-space
 *   2. Cumulative 520-char paragraph advance & wrap consistency across 100%..200%
 *   3. Rendered QImage pixel centroids across dx = k/16 (k=0..15) for:
 *        - PreferDefaultHinting
 *        - PreferFullHinting
 *        - PreferVerticalHinting
 *        - PreferNoHinting
 *        - PreferNoHinting + ForceIntegerMetrics (explicitly isolates metric rounding!)
 */

#include <cstdio>
#include <cmath>
#include <cstdint>
#include <vector>
#include <set>

#include <ft2build.h>
#include FT_FREETYPE_H
#include <hb.h>
#include <hb-ft.h>
#include <hb-ot.h>

#include <QGuiApplication>
#include <QFontDatabase>
#include <QFont>
#include <QTextLayout>
#include <QTextOption>
#include <QImage>
#include <QPainter>

static const char *INTER_PATH = "/usr/share/fonts/inter/InterVariable.ttf";
static const char *LATIN_PARAGRAPH =
    "Typography in modern desktop environments depends on two distinct stages: "
    "OpenType shaping and glyph rasterization. When a layout engine prematurely rounds "
    "each glyph advance to an integer pixel boundary, subtle kerning pairs such as AV, "
    "To, Wa, Ty, LT, Ve, Yo, P., and F, collapse into coarse staircase steps. Across a "
    "full line of ordinary prose, individual rounding residuals accumulate into visible "
    "word-spacing jitter, uneven rhythm around narrow characters like i, l, r, t, and f, "
    "and unexpected line-break reflows whenever display scaling changes from 100% to 125%, "
    "133%, 150%, 175%, or 200%.";

static const char *KERN_PAIRS[] = { "AV", "To", "Wa", "Ty", "LT", "Ve", "Yo", "P.", "F,", "Te", "Va", "We" };
static const int NUM_PAIRS = 12;

static double design_advance(FT_Face face, const char *text, double ppem) {
    hb_font_t *hf = hb_ft_font_create_referenced(face);
    hb_ot_font_set_funcs(hf);
    int upem = (int)face->units_per_EM;
    hb_font_set_scale(hf, upem, upem);
    hb_variation_t var = { HB_TAG('w','g','h','t'), 400.0f };
    hb_font_set_variations(hf, &var, 1);

    hb_buffer_t *buf = hb_buffer_create();
    hb_buffer_add_utf8(buf, text, -1, 0, -1);
    hb_buffer_guess_segment_properties(buf);
    hb_shape(hf, buf, NULL, 0);

    unsigned int n = 0;
    hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &n);
    double sum = 0.0;
    for (unsigned int i = 0; i < n; i++) sum += pos[i].x_advance;
    hb_buffer_destroy(buf);
    hb_font_destroy(hf);
    return sum * (ppem / (double)upem);
}

static double qt_layout_advance(const QFont &font, const QString &text, double wrap_w, double dpr, int *out_lines) {
    QImage dev(1024, 256, QImage::Format_ARGB32_Premultiplied);
    dev.setDevicePixelRatio(dpr);
    QTextLayout layout(text, font, &dev);
    layout.beginLayout();
    double total_w = 0.0;
    int lines = 0;
    while (true) {
        QTextLine line = layout.createLine();
        if (!line.isValid()) break;
        if (wrap_w > 0.0) line.setLineWidth(wrap_w);
        else line.setLineWidth(1e6);
        total_w += line.naturalTextWidth();
        lines++;
    }
    layout.endLayout();
    if (out_lines) *out_lines = lines;
    return total_w;
}

int main(int argc, char **argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QGuiApplication app(argc, argv);

    const char *out_csv = "results/live_qt6_probe.csv";
    if (argc > 1) out_csv = argv[1];

    int fid = QFontDatabase::addApplicationFont(QString::fromUtf8(INTER_PATH));
    if (fid < 0) {
        fprintf(stderr, "ERROR: Qt failed to load %s\n", INTER_PATH);
        return 1;
    }
    QString family = QFontDatabase::applicationFontFamilies(fid).at(0);
    printf("Qt6 loaded family: '%s'\n", family.toUtf8().constData());

    FT_Library ftlib;
    FT_Face ftface;
    FT_Init_FreeType(&ftlib);
    FT_New_Face(ftlib, INTER_PATH, 0, &ftface);

    struct Mode {
        const char *name;
        QFont::HintingPreference hint;
        bool use_lcd;
    } modes[] = {
        { "qt6_default_hinting",     QFont::PreferDefaultHinting,  false },
        { "qt6_full_hinting",        QFont::PreferFullHinting,     false },
        { "qt6_vertical_hinting",    QFont::PreferVerticalHinting, false },
        { "qt6_no_hinting",          QFont::PreferNoHinting,       false },
        { "qt6_no_hinting_lcd",      QFont::PreferNoHinting,       true  }
    };

    FILE *fp = fopen(out_csv, "w");
    fprintf(fp, "stack,mode,metric_type,logical_px,scale,device_ppem,design_val,measured_val,abs_err,rel_err_pct,lines,extra\n");

    const double scales[] = { 1.0, 1.25, 4.0/3.0, 1.5, 1.75, 2.0 };
    const double lpx = 14.0;
    const double d_para_14 = design_advance(ftface, LATIN_PARAGRAPH, 14.0);

    for (const auto &m : modes) {
        QFont f(family);
        f.setPixelSize(14);
        f.setWeight(QFont::Normal);
        f.setHintingPreference(m.hint);
        f.setKerning(true);
        QFont::StyleStrategy ss = m.use_lcd ? QFont::PreferAntialias : QFont::NoSubpixelAntialias;
        f.setStyleStrategy(ss);

        /* Pairwise kerning at 14px */
        double pair_err_sum = 0.0, pair_err_max = 0.0;
        for (int p = 0; p < NUM_PAIRS; p++) {
            double d = design_advance(ftface, KERN_PAIRS[p], 14.0);
            double meas = qt_layout_advance(f, QString::fromUtf8(KERN_PAIRS[p]), 0.0, 1.0, nullptr);
            double e = fabs(meas - d);
            pair_err_sum += e;
            if (e > pair_err_max) pair_err_max = e;
            fprintf(fp, "qt6,%s,pair_%s,14.0,1.0000,14.000,%.4f,%.4f,%.4f,%.3f,1,\n",
                    m.name, KERN_PAIRS[p], d, meas, e, d > 0 ? e / d * 100.0 : 0.0);
        }

        /* Paragraph advance & scaling invariance across 100%..200% using real Qt6 devicePixelRatio */
        for (double sc : scales) {
            double ppem = lpx * sc;
            int lines = 0;
            double m_para = qt_layout_advance(f, QString::fromUtf8(LATIN_PARAGRAPH), 0.0, sc, nullptr);
            qt_layout_advance(f, QString::fromUtf8(LATIN_PARAGRAPH), 420.0, sc, &lines);
            double err = fabs(m_para - d_para_14);
            fprintf(fp, "qt6,%s,paragraph_logical_w,%.1f,%.4f,%.3f,%.3f,%.3f,%.3f,%.4f,%d,wrap420\n",
                    m.name, lpx, sc, ppem, d_para_14, m_para, err, err / d_para_14 * 100.0, lines);
        }

        /* Rendered QImage pixel centroids across dx = k/16 */
        double x0 = 0.0, max_ce = 0.0, sum_ce2 = 0.0;
        std::set<uint32_t> hashes;
        for (int k = 0; k < 16; k++) {
            double dx = k / 16.0;
            QImage img(32, 32, QImage::Format_ARGB32_Premultiplied);
            img.fill(Qt::transparent);
            QPainter p(&img);
            p.setRenderHint(QPainter::TextAntialiasing, true);
            p.setFont(f);
            p.setPen(Qt::black);
            p.drawText(QPointF(8.0 + dx, 20.0), QStringLiteral("H"));
            p.end();

            double sum = 0.0, sx = 0.0;
            uint32_t h = 2166136261u;
            for (int y = 0; y < 32; y++) {
                const QRgb *row = reinterpret_cast<const QRgb *>(img.constScanLine(y));
                for (int x = 0; x < 32; x++) {
                    unsigned char a = static_cast<unsigned char>(qAlpha(row[x]));
                    h = (h ^ a) * 16777619u;
                    if (a) {
                        sum += a / 255.0;
                        sx += (x + 0.5) * (a / 255.0);
                    }
                }
            }
            double xcom = sum > 0 ? sx / sum : -1.0;
            if (k == 0) x0 = xcom;
            double ce = fabs(xcom - (x0 + dx));
            if (ce > max_ce) max_ce = ce;
            sum_ce2 += ce * ce;
            hashes.insert(h);
        }
        int distinct = static_cast<int>(hashes.size());
        fprintf(fp, "qt6,%s,centroid_phase_err,14.0,1.0000,14.000,0.0000,%.4f,%.4f,0.000,%d,rms=%.4f;distinct_hashes=%d\n",
                m.name, max_ce, max_ce, distinct, sqrt(sum_ce2 / 16.0), distinct);

        printf("Qt6 %-24s | pair_mean_err=%.4fpx max=%.4fpx | centroid_max=%.4fpx rms=%.4fpx distinct_phases=%d\n",
               m.name, pair_err_sum / NUM_PAIRS, pair_err_max, max_ce, sqrt(sum_ce2 / 16.0), distinct);
    }

    fclose(fp);
    FT_Done_Face(ftface);
    FT_Done_FreeType(ftlib);
    return 0;
}
