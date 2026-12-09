#include <QApplication>
#include <QLabel>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    const auto id = QStringLiteral(MOSAIC_APP_ID);
    QApplication::setDesktopFileName(id);

    QLabel window(id);
    window.setWindowTitle(id);
    window.setAlignment(Qt::AlignCenter);
    window.resize(320, 120);
    window.show();
    return app.exec();
}
