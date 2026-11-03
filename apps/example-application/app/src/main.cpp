#include "frameview.h"
#include "frameworker.h"
#include "telemetryreader.h"

#include <QApplication>
#include <QCommandLineOption>
#include <QCommandLineParser>
#include <QDateTime>
#include <QDebug>
#include <QFile>
#include <QGridLayout>
#include <QLabel>
#include <QThread>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>

#include <utility>

class ImageInspectionWindow final : public QWidget
{
public:
        ImageInspectionWindow(PreviewMailbox *mailbox, QString telemetryFile)
                : m_mailbox(mailbox)
                , m_telemetryFile(std::move(telemetryFile))
        {
                setWindowTitle(QStringLiteral("Example Application"));
                resize(900, 700);
                setMinimumSize(480, 360);

                auto *layout = new QVBoxLayout(this);
                auto *title = new QLabel(QStringLiteral("Example Application"), this);
                QFont titleFont = title->font();
                titleFont.setPointSize(18);
                titleFont.setBold(true);
                title->setFont(titleFont);
                layout->addWidget(title);

                QFile aboutResource(QStringLiteral(":/example/about.txt"));
                auto *about = new QLabel(
                        aboutResource.open(QIODevice::ReadOnly)
                                ? QString::fromUtf8(aboutResource.readAll())
                                : QStringLiteral(
                                          "Generated image frames are processed locally. Telemetry "
                                          "is "
                                          "read from an independent background service."),
                        this);
                about->setWordWrap(true);
                layout->addWidget(about);

                m_telemetryStatus = new QLabel(this);
                m_telemetryValue = new QLabel(this);
                m_telemetryStatus->setObjectName(QStringLiteral("telemetryStatus"));
                m_telemetryValue->setObjectName(QStringLiteral("telemetryValue"));
                m_telemetryStatus->setWordWrap(true);
                m_telemetryValue->setWordWrap(true);
                layout->addWidget(m_telemetryStatus);
                layout->addWidget(m_telemetryValue);
                refreshTelemetry();
                m_telemetryTimer.setInterval(1000);
                connect(&m_telemetryTimer, &QTimer::timeout, this, [this] { refreshTelemetry(); });
                m_telemetryTimer.start();

                m_frameView = new FrameView(this);
                m_frameView->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
                layout->addWidget(m_frameView, 1);

                auto *stats = new QGridLayout;
                m_frameValue = new QLabel(QStringLiteral("—"), this);
                m_defectValue = new QLabel(QStringLiteral("—"), this);
                m_durationValue = new QLabel(QStringLiteral("—"), this);
                stats->addWidget(new QLabel(QStringLiteral("Frame"), this), 0, 0);
                stats->addWidget(m_frameValue, 0, 1);
                stats->addWidget(new QLabel(QStringLiteral("Defect pixels"), this), 0, 2);
                stats->addWidget(m_defectValue, 0, 3);
                stats->addWidget(new QLabel(QStringLiteral("Processing"), this), 1, 0);
                stats->addWidget(m_durationValue, 1, 1, 1, 3);
                stats->setColumnStretch(1, 1);
                stats->setColumnStretch(3, 1);
                layout->addLayout(stats);

                m_refreshTimer.setInterval(33);
                connect(&m_refreshTimer, &QTimer::timeout, this, [this] { refresh(); });
                m_refreshTimer.start();
        }

private:
        void refreshTelemetry()
        {
                const TelemetrySnapshot telemetry
                        = readTelemetryFile(m_telemetryFile, QDateTime::currentMSecsSinceEpoch());
                switch (telemetry.status) {
                case TelemetrySnapshot::Status::Available:
                        m_telemetryStatus->setText(QStringLiteral("Telemetry available"));
                        m_telemetryValue->setText(
                                QStringLiteral("Temperature: %1 °C  ·  Sequence: %2")
                                        .arg(telemetry.temperatureC, 0, 'f', 1)
                                        .arg(telemetry.sequence));
                        break;
                case TelemetrySnapshot::Status::Stale:
                        m_telemetryStatus->setText(QStringLiteral("Telemetry stale"));
                        m_telemetryValue->setText(
                                QStringLiteral("Last temperature: %1 °C  ·  Sequence: %2")
                                        .arg(telemetry.temperatureC, 0, 'f', 1)
                                        .arg(telemetry.sequence));
                        break;
                case TelemetrySnapshot::Status::Unavailable:
                        m_telemetryStatus->setText(QStringLiteral("Telemetry unavailable"));
                        m_telemetryValue->setText(
                                QStringLiteral("Waiting for a valid snapshot from %1")
                                        .arg(m_telemetryFile));
                        break;
                }
        }

        void refresh()
        {
                PreviewSnapshot snapshot;
                if (!m_mailbox->take(&snapshot))
                        return;

                m_frameView->setImage(snapshot.frame.image);
                m_frameValue->setText(QString::number(snapshot.frame.number));
                m_defectValue->setText(QString::number(snapshot.frame.defectPixels));
                m_durationValue->setText(
                        QStringLiteral("%1 ms")
                                .arg(snapshot.processingMicroseconds / 1000.0, 0, 'f', 2));
                if (!m_hasFrame) {
                        qInfo().noquote()
                                << QStringLiteral(
                                           "first-frame-ready frame=%1 defects=%2 processing_us=%3")
                                           .arg(snapshot.frame.number)
                                           .arg(snapshot.frame.defectPixels)
                                           .arg(snapshot.processingMicroseconds);
                        m_hasFrame = true;
                }
        }

        PreviewMailbox *m_mailbox;
        FrameView *m_frameView = nullptr;
        QLabel *m_frameValue = nullptr;
        QLabel *m_defectValue = nullptr;
        QLabel *m_durationValue = nullptr;
        QLabel *m_telemetryStatus = nullptr;
        QLabel *m_telemetryValue = nullptr;
        QString m_telemetryFile;
        QTimer m_refreshTimer;
        QTimer m_telemetryTimer;
        bool m_hasFrame = false;
};

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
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
