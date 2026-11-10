#pragma once

#include <QTimer>
#include <QWidget>

class FrameView;
class QLabel;
class PreviewMailbox;

class ImageInspectionWindow final : public QWidget
{
public:
        ImageInspectionWindow(PreviewMailbox *mailbox, QString telemetryFile);

private:
        void refreshTelemetry();
        void refresh();

        PreviewMailbox *m_mailbox;
        FrameView *m_frameView = nullptr;
        QLabel *m_stats = nullptr;
        QLabel *m_telemetryStatus = nullptr;
        QLabel *m_telemetryValue = nullptr;
        QString m_telemetryFile;
        QTimer m_refreshTimer;
        QTimer m_telemetryTimer;
        bool m_hasFrame = false;
};
