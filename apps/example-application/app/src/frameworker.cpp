#include "frameworker.h"

#include <QElapsedTimer>
#include <QMutexLocker>

void PreviewMailbox::replace(PreviewSnapshot snapshot)
{
        QMutexLocker lock(&m_mutex);
        m_latest = std::move(snapshot);
}

bool PreviewMailbox::take(PreviewSnapshot *snapshot)
{
        QMutexLocker lock(&m_mutex);
        if (!m_latest.available)
                return false;
        *snapshot = std::move(m_latest);
        m_latest = {};
        return true;
}

FrameWorker::FrameWorker(PreviewMailbox *mailbox)
        : m_mailbox(mailbox)
{}

void FrameWorker::start()
{
        for (int i = 0; i < m_history.capacity(); ++i)
                m_history.append(generateRawFrame(i));
        m_nextFrame = m_history.capacity();

        m_timer = new QTimer(this);
        m_timer->setInterval(200);
        connect(m_timer, &QTimer::timeout, this, &FrameWorker::processNext);
        m_timer->start();
        processNext();
}

void FrameWorker::processNext()
{
        RawFrame raw = generateRawFrame(m_nextFrame++);
        m_history.append(raw);

        QElapsedTimer timer;
        timer.start();
        ProcessedFrame processed = processRawFrame(raw);
        PreviewSnapshot snapshot;
        snapshot.frame = std::move(processed);
        snapshot.processingMicroseconds = timer.nsecsElapsed() / 1000;
        snapshot.available = true;
        m_mailbox->replace(std::move(snapshot));
}
