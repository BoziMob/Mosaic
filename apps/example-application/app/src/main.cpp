#include "frameworker.h"
#include "imageinspectionwindow.h"

#include <QApplication>
#include <QCommandLineOption>
#include <QCommandLineParser>
#include <QThread>

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
        QApplication::setDesktopFileName(QStringLiteral("example-application"));
        QCommandLineParser parser;
        parser.addHelpOption();
        const QCommandLineOption telemetryFileOption(
                QStringList{QStringLiteral("telemetry-file")},
                QStringLiteral("Read telemetry snapshots from this file."),
                QStringLiteral("path"),
                QStringLiteral("/run/example-application/telemetry.json"));
        parser.addOption(telemetryFileOption);
        parser.process(app);

        PreviewMailbox mailbox;
        QThread workerThread;
        auto *worker = new FrameWorker(&mailbox);
        worker->moveToThread(&workerThread);
        QObject::connect(&workerThread, &QThread::started, worker, &FrameWorker::start);
        QObject::connect(&workerThread, &QThread::finished, worker, &QObject::deleteLater);
        workerThread.start();

        ImageInspectionWindow window(&mailbox, parser.value(telemetryFileOption));
        window.show();
        const int result = app.exec();
        workerThread.quit();
        workerThread.wait();
        return result;
}
