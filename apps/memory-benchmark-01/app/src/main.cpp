#include <QApplication>
#include <QByteArray>
#include <QByteArrayView>
#include <QCommandLineParser>
#include <QLabel>
#include <QTimer>

#include <cstdlib>
#include <new>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    const auto id = QStringLiteral(MOSAIC_APP_ID);
    QApplication::setDesktopFileName(id);

    constexpr int maxMemoryMiB = 32;
    constexpr qsizetype bytesPerMiB = 1024 * 1024;
    const QCommandLineOption memoryOption(
            QStringLiteral("memory-mib"),
            QStringLiteral("Private memory to retain, from 1 to %1 MiB").arg(maxMemoryMiB),
            QStringLiteral("MiB"),
            QStringLiteral("24"));
    QCommandLineParser parser;
    parser.addHelpOption();
    parser.addOption(memoryOption);
    parser.process(app);

    bool parsed = false;
    const int memoryMiB = parser.value(memoryOption).toInt(&parsed);
    if (!parsed || memoryMiB < 1 || memoryMiB > maxMemoryMiB) {
        qCritical("--memory-mib must be an integer from 1 to %d", maxMemoryMiB);
        return EXIT_FAILURE;
    }

    QByteArray payload;
    try {
        payload = QByteArray(memoryMiB * bytesPerMiB, 'M');
    } catch (const std::bad_alloc &) {
        qCritical("Could not allocate %d MiB of benchmark memory", memoryMiB);
        return EXIT_FAILURE;
    }

    QLabel window(QStringLiteral("%1\n%2 MiB private memory").arg(id).arg(memoryMiB));
    window.setWindowTitle(id);
    window.setAlignment(Qt::AlignCenter);
    window.resize(320, 120);
    window.show();

    const QByteArrayView workload(payload);
    qsizetype nextOffset = 0;
    volatile quint16 lastChecksum = 0;
    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, &app, [workload, &nextOffset, &lastChecksum] {
        // Make each checksum result observable to the compiler
        lastChecksum = qChecksum(workload.sliced(nextOffset, bytesPerMiB));
        nextOffset += bytesPerMiB;
        if (nextOffset == workload.size())
            nextOffset = 0;
    });
    timer.start(1000);

    return app.exec();
}
