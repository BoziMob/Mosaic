#include <QApplication>
#include <QLabel>
#include <QSaveFile>
#include <QTimer>
#include <QWindow>

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
        const auto arguments = app.arguments();
        if (arguments.size() != 2) {
                return 2;
        }

        QLabel window("Application launched through the Mosaic launcher");
        window.setWindowTitle("Mosaic graphical launch test");
        window.setAlignment(Qt::AlignCenter);
        window.resize(480, 160);
        window.show();

        QTimer readyTimer;
        QObject::connect(&readyTimer, &QTimer::timeout, &app, [&] {
                if (!window.windowHandle() || !window.windowHandle()->isExposed()) {
                        return;
                }
                readyTimer.stop();
                QSaveFile ready(arguments.at(1));
                const QByteArray contents = QByteArray::number(QCoreApplication::applicationPid())
                                            + '\n' + QGuiApplication::platformName().toUtf8()
                                            + '\n';
                if (!ready.open(QIODevice::WriteOnly) || ready.write(contents) != contents.size()
                    || !ready.commit()) {
                        app.exit(3);
                }
        });
        readyTimer.start(10);
        QTimer::singleShot(30000, &app, &QCoreApplication::quit);
        return app.exec();
}
