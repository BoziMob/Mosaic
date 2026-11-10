#include "imageinspectionwindow.h"

#include "frameview.h"
#include "frameworker.h"
#include "telemetryreader.h"

#include <QDateTime>
#include <QDebug>
#include <QFile>
#include <QLabel>
#include <QScreen>
#include <QVBoxLayout>

#include <utility>

ImageInspectionWindow::ImageInspectionWindow(PreviewMailbox *mailbox, QString telemetryFile)
        : m_mailbox(mailbox)
        , m_telemetryFile(std::move(telemetryFile))
{
        setWindowTitle(QStringLiteral("Example Application"));

        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(6, 6, 6, 6);
        layout->setSpacing(4);
        auto *title = new QLabel(QStringLiteral("Example Application"), this);
        QFont titleFont = title->font();
        titleFont.setPointSize(16);
        titleFont.setBold(true);
        title->setFont(titleFont);
        title->setWordWrap(true);
        layout->addWidget(title);

        QFile aboutResource(QStringLiteral(":/example/about.txt"));
        title->setToolTip(
                aboutResource.open(QIODevice::ReadOnly)
                        ? QString::fromUtf8(aboutResource.readAll())
                        : QStringLiteral(
                                  "Generated image frames are processed locally. Telemetry is "
                                  "read from an independent background service."));

        m_telemetryStatus = new QLabel(this);
        m_telemetryValue = new QLabel(this);
        m_telemetryStatus->setObjectName(QStringLiteral("telemetryStatus"));
        m_telemetryValue->setObjectName(QStringLiteral("telemetryValue"));
        m_telemetryValue->setToolTip(m_telemetryFile);
        m_telemetryStatus->setWordWrap(true);
        m_telemetryValue->setWordWrap(true);
        layout->addWidget(m_telemetryStatus);
        layout->addWidget(m_telemetryValue);
        refreshTelemetry();
        m_telemetryTimer.setInterval(1000);
        connect(&m_telemetryTimer, &QTimer::timeout, this, [this] { refreshTelemetry(); });
        m_telemetryTimer.start();

        m_frameView = new FrameView(this);
        m_frameView->setObjectName(QStringLiteral("preview"));
        m_frameView->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
        layout->addWidget(m_frameView, 1);

        m_stats = new QLabel(QStringLiteral("Frame: —  ·  Defect pixels: —  ·  Processing: —"), this);
        m_stats->setObjectName(QStringLiteral("frameStats"));
        m_stats->setWordWrap(true);
        layout->addWidget(m_stats);

        resize(QSize(900, 700).boundedTo(screen()->availableGeometry().size()));

        m_refreshTimer.setInterval(33);
        connect(&m_refreshTimer, &QTimer::timeout, this, [this] { refresh(); });
        m_refreshTimer.start();
}

void ImageInspectionWindow::refreshTelemetry()
{
        const TelemetrySnapshot telemetry
                = readTelemetryFile(m_telemetryFile, QDateTime::currentMSecsSinceEpoch());
        switch (telemetry.status) {
        case TelemetrySnapshot::Status::Available:
                m_telemetryStatus->setText(QStringLiteral("Telemetry available"));
                m_telemetryValue->setText(QStringLiteral("Temperature: %1 °C  ·  Sequence: %2")
                                                  .arg(telemetry.temperatureC, 0, 'f', 1)
                                                  .arg(telemetry.sequence));
                break;
        case TelemetrySnapshot::Status::Stale:
                m_telemetryStatus->setText(QStringLiteral("Telemetry stale"));
                m_telemetryValue->setText(QStringLiteral("Last temperature: %1 °C  ·  Sequence: %2")
                                                  .arg(telemetry.temperatureC, 0, 'f', 1)
                                                  .arg(telemetry.sequence));
                break;
        case TelemetrySnapshot::Status::Unavailable:
                m_telemetryStatus->setText(QStringLiteral("Telemetry unavailable"));
                m_telemetryValue->setText(QStringLiteral("Waiting for a valid snapshot"));
                break;
        }
}

void ImageInspectionWindow::refresh()
{
        PreviewSnapshot snapshot;
        if (!m_mailbox->take(&snapshot))
                return;

        m_frameView->setImage(snapshot.frame.image);
        m_stats->setText(QStringLiteral("Frame: %1  ·  Defect pixels: %2  ·  Processing: %3 ms")
                                 .arg(snapshot.frame.number)
                                 .arg(snapshot.frame.defectPixels)
                                 .arg(snapshot.processingMicroseconds / 1000.0, 0, 'f', 2));
        if (!m_hasFrame) {
                qInfo().noquote()
                        << QStringLiteral("first-frame-ready frame=%1 defects=%2 processing_us=%3")
                                   .arg(snapshot.frame.number)
                                   .arg(snapshot.frame.defectPixels)
                                   .arg(snapshot.processingMicroseconds);
                m_hasFrame = true;
        }
}
