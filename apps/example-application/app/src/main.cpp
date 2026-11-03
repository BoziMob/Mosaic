#include "frameview.h"
#include "frameworker.h"

#include <QApplication>
#include <QDebug>
#include <QGridLayout>
#include <QLabel>
#include <QThread>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>

class ImageInspectionWindow final : public QWidget
{
public:
    explicit ImageInspectionWindow(PreviewMailbox *mailbox)
        : m_mailbox(mailbox)
    {
        setWindowTitle(QStringLiteral("Example Application"));
        resize(900, 700);
        setMinimumSize(480, 360);

        auto *layout = new QVBoxLayout(this);
        auto *title = new QLabel(QStringLiteral("Example application"), this);
        QFont titleFont = title->font();
        titleFont.setPointSize(18);
        titleFont.setBold(true);
        title->setFont(titleFont);
        layout->addWidget(title);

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
    void refresh()
    {
        PreviewSnapshot snapshot;
        if (!m_mailbox->take(&snapshot))
            return;

        m_frameView->setImage(snapshot.frame.image);
        m_frameValue->setText(QString::number(snapshot.frame.number));
        m_defectValue->setText(QString::number(snapshot.frame.defectPixels));
        m_durationValue->setText(QStringLiteral("%1 ms").arg(snapshot.processingMicroseconds / 1000.0, 0, 'f', 2));
        if (!m_hasFrame) {
            qInfo().noquote() << QStringLiteral("first-frame-ready frame=%1 defects=%2 processing_us=%3")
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
    QTimer m_refreshTimer;
    bool m_hasFrame = false;
};

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);

    PreviewMailbox mailbox;
    QThread workerThread;
    auto *worker = new FrameWorker(&mailbox);
    worker->moveToThread(&workerThread);
    QObject::connect(&workerThread, &QThread::started, worker, &FrameWorker::start);
    QObject::connect(&workerThread, &QThread::finished, worker, &QObject::deleteLater);
    workerThread.start();

    ImageInspectionWindow window(&mailbox);
    window.show();
    const int result = app.exec();
    workerThread.quit();
    workerThread.wait();
    return result;
}
