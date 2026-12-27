// QPainter raster path, same point size, DPI and scale in every subprocess.
#include <QGuiApplication>
#include <QFontInfo>
#include <QImage>
#include <QPainter>
#include <cstdio>

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    if (argc != 5) return 2;
    QFont font(argv[1], 10, atoi(argv[2]));
    font.setHintingPreference(QFont::PreferNoHinting);
    QImage im(700,112,QImage::Format_ARGB32_Premultiplied);
    im.setDevicePixelRatio(1.75);
    im.setDotsPerMeterX(3780);
    im.setDotsPerMeterY(3780);
    im.fill(Qt::white);
    QPainter painter(&im);
    painter.setFont(font);
    painter.fillRect(0,32,400,32,Qt::black);
    QString sample="System Settings    Display and Monitor    175%";
    for (int i=0; i<2; ++i) {
        painter.setPen(i ? Qt::white : Qt::black);
        painter.drawText(QPointF(10,21+32*i),sample);
    }
    auto info=painter.fontInfo();
    auto width=QFontMetricsF(font,&im).horizontalAdvance(sample);
    painter.end();
    printf("%s,%s,%d,%.4f",argv[3],qPrintable(info.family()),info.weight(),width);
    for (int i=0;i<2;i++) {
        double ink=0;
        for(int y=i*56;y<(i+1)*56;y++)
            for(int x=0;x<im.width();x++) {
                int value=qGray(im.pixel(x,y));
                ink+=(i ? value : 255-value)/255.;
            }
        printf(",%.3f",ink);
    }
    puts("");
    return im.save(argv[4]) ? 0 : 1;
}
