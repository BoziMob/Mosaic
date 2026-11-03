#include "frameprocessor.h"
#include "frameworker.h"

#include <QTest>
#include <QThread>
#include <QElapsedTimer>

class ThreadStopper
{
public:
    explicit ThreadStopper(QThread &thread) : m_thread(thread) {}
    ~ThreadStopper()
    {
        if (m_thread.isRunning()) {
            m_thread.quit();
            m_thread.wait();
        }
    }

private:
    QThread &m_thread;
};

class ExampleApplicationTests final : public QObject
{
    Q_OBJECT

private slots:
    void generatedFramesAreDeterministicAndMoveDefect()
    {
        const RawFrame first = generateRawFrame(4, 64, 48);
        const RawFrame repeated = generateRawFrame(4, 64, 48);
        const RawFrame next = generateRawFrame(5, 64, 48);
        QCOMPARE(first.pixels, repeated.pixels);
        QVERIFY(first.pixels != next.pixels);
        QCOMPARE(first.pixels.size(), 64 * 48);
        QCOMPARE(static_cast<uchar>(first.pixels.at(39 * 64 + 15)), uchar(255));
        QCOMPARE(static_cast<uchar>(next.pixels.at(2 * 64 + 24)), uchar(255));
    }

    void smoothingAndThresholdHighlightExpectedPixels()
    {
        RawFrame frame;
        frame.number = 12;
        frame.pixels = QByteArray(25, char(0));
        frame.pixels[2 * 5 + 2] = char(255);

        const ProcessedFrame detected = processRawFrame(frame, 5, 5, 28);
        QCOMPARE(detected.number, 12);
        QCOMPARE(detected.image.pixelColor(2, 2), QColor(255, 32, 32));
        QCOMPARE(detected.defectPixels, 9);

        const ProcessedFrame belowThreshold = processRawFrame(frame, 5, 5, 29);
        QCOMPARE(belowThreshold.defectPixels, 0);
        QCOMPARE(belowThreshold.image.pixelColor(2, 2), QColor(28, 28, 28));
    }

    void rawFrameHistoryEvictsOldestFrame()
    {
        RawFrameHistory history(3);
        for (int number = 0; number < 5; ++number)
            history.append(generateRawFrame(number, 8, 8));

        QCOMPARE(history.size(), 3);
        QCOMPARE(history.capacity(), 3);
        QCOMPARE(history.at(0).number, 2);
        QCOMPARE(history.at(1).number, 3);
        QCOMPARE(history.at(2).number, 4);
    }

    void previewMailboxReplacesOlderSnapshots()
    {
        PreviewMailbox mailbox;
        PreviewSnapshot first;
        first.frame.number = 21;
        first.available = true;
        mailbox.replace(first);
        PreviewSnapshot second;
        second.frame.number = 22;
        second.available = true;
        mailbox.replace(second);

        PreviewSnapshot latest;
        QVERIFY(mailbox.take(&latest));
        QCOMPARE(latest.frame.number, 22);
        QVERIFY(!mailbox.take(&latest));
    }

    void workerKeepsOnlyLatestPreviewAndStops()
    {
        PreviewMailbox mailbox;
        QThread workerThread;
        auto *worker = new FrameWorker(&mailbox);
        worker->moveToThread(&workerThread);
        connect(&workerThread, &QThread::started, worker, &FrameWorker::start);
        connect(&workerThread, &QThread::finished, worker, &QObject::deleteLater);
        workerThread.start();
        ThreadStopper stopOnExit(workerThread);

        const auto waitForNewerFrame = [&mailbox](int previousNumber, PreviewSnapshot *result) {
            QElapsedTimer timeout;
            timeout.start();
            while (timeout.elapsed() < 5000) {
                PreviewSnapshot candidate;
                if (mailbox.take(&candidate) && candidate.frame.number > previousNumber) {
                    *result = std::move(candidate);
                    return true;
                }
                QTest::qWait(10);
            }
            return false;
        };

        PreviewSnapshot first;
        QVERIFY(waitForNewerFrame(-1, &first));
        PreviewSnapshot later;
        QVERIFY(waitForNewerFrame(first.frame.number, &later));

        workerThread.quit();
        QVERIFY(workerThread.wait(3000));
        QCOMPARE(later.frame.image.size(), QSize(640, 480));
        QVERIFY(later.processingMicroseconds >= 0);
    }
};

QTEST_GUILESS_MAIN(ExampleApplicationTests)
#include "test_example_application.moc"
