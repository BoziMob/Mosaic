#pragma once

#include "frameprocessor.h"

#include <QMutex>
#include <QObject>
#include <QTimer>

struct PreviewSnapshot
{
        ProcessedFrame frame;
        qint64 processingMicroseconds = 0;
        bool available = false;
};

class PreviewMailbox
{
public:
        void replace(PreviewSnapshot snapshot);
        bool take(PreviewSnapshot *snapshot);

private:
        QMutex m_mutex;
        PreviewSnapshot m_latest;
};

class FrameWorker final : public QObject
{
        Q_OBJECT

public:
        explicit FrameWorker(PreviewMailbox *mailbox);

public slots:
        void start();

private slots:
        void processNext();

private:
        PreviewMailbox *m_mailbox;
        RawFrameHistory m_history{20};
        QTimer *m_timer = nullptr;
        int m_nextFrame = 0;
};
