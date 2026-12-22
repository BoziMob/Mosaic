#include "mainwindow.h"

#include <QApplication>

int main(int argc, char *argv[])
{
    QApplication a(argc, argv);
    QApplication::setDesktopFileName(QStringLiteral(MOSAIC_APP_ID));
    MainWindow w;
    w.show();
    return a.exec();
}
