#include "frameprocessor.h"
#include "frameworker.h"
#include "imageinspectionwindow.h"
#include "telemetryreader.h"

#include <QDateTime>
#include <QElapsedTimer>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLabel>
#include <QSaveFile>
#include <QTemporaryDir>
#include <QTest>
#include <QThread>

class ThreadStopper
{
public:
        explicit ThreadStopper(QThread &thread)
                : m_thread(thread)
        {}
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
        void windowFitsDisplay_data()
        {
                QTest::addColumn<QSize>("displaySize");
                QTest::addColumn<QString>("telemetryState");
                for (const QSize size :
                     {QSize(480, 272), QSize(272, 480), QSize(640, 480), QSize(1024, 768)}) {
                        for (const QString &state :
                             {QStringLiteral("available"),
                              QStringLiteral("stale"),
                              QStringLiteral("unavailable")}) {
                                const QString name = QStringLiteral("%1x%2-%3")
                                                             .arg(size.width())
                                                             .arg(size.height())
                                                             .arg(state);
                                QTest::newRow(qPrintable(name)) << size << state;
                        }
                }
        }

        void windowFitsDisplay()
        {
                QFETCH(QSize, displaySize);
                QFETCH(QString, telemetryState);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString path = directory.filePath(QString(180, 'x') + ".json");
                if (telemetryState != QStringLiteral("unavailable")) {
                        QJsonObject telemetry;
                        telemetry.insert(QStringLiteral("schema_version"), 1);
                        telemetry.insert(QStringLiteral("sequence"), 9007199254740991LL);
                        telemetry.insert(QStringLiteral("temperature_c"), 40.0);
                        telemetry
                                .insert(QStringLiteral("timestamp_ms"),
                                        QDateTime::currentMSecsSinceEpoch()
                                                - (telemetryState == QStringLiteral("stale") ? 10000
                                                                                             : 0));
                        QFile file(path);
                        QVERIFY(file.open(QIODevice::WriteOnly));
                        const QByteArray json = QJsonDocument(telemetry).toJson();
                        QCOMPARE(file.write(json), qint64(json.size()));
                }
                PreviewMailbox mailbox;
                PreviewSnapshot snapshot;
                snapshot.available = true;
                snapshot.frame.number = 2147483647;
                snapshot.frame.defectPixels = 307200;
                snapshot.processingMicroseconds = 1234567;
                snapshot.frame.image = QImage(640, 480, QImage::Format_RGB32);
                snapshot.frame.image.fill(Qt::gray);
                mailbox.replace(std::move(snapshot));

                ImageInspectionWindow window(&mailbox, path);
                QFont font = window.font();
                font.setPixelSize(16);
                window.setFont(font);
                window.resize(displaySize);
                window.show();
                auto *stats = window.findChild<QLabel *>(QStringLiteral("frameStats"));
                QVERIFY(stats);
                QTRY_VERIFY(stats->text().contains(QStringLiteral("2147483647")));
                QCoreApplication::processEvents();
                QCOMPARE(window.size(), displaySize);
                auto *status = window.findChild<QLabel *>(QStringLiteral("telemetryStatus"));
                QVERIFY(status);
                QVERIFY(status->text().endsWith(telemetryState));

                const auto widgets
                        = window.findChildren<QWidget *>(QString(), Qt::FindDirectChildrenOnly);
                for (int i = 0; i < widgets.size(); ++i) {
                        QWidget *widget = widgets[i];
                        if (!widget->isVisible())
                                continue;
                        QVERIFY2(
                                window.rect().contains(widget->geometry()),
                                qPrintable(widget->objectName()));
                        for (int j = i + 1; j < widgets.size(); ++j) {
                                if (widgets[j]->isVisible())
                                        QVERIFY(!widget->geometry().intersects(
                                                widgets[j]->geometry()));
                        }
                        if (auto *label = qobject_cast<QLabel *>(widget)) {
                                const QRect text = label->fontMetrics().boundingRect(
                                        QRect(0, 0, label->contentsRect().width(), 10000),
                                        label->wordWrap() ? Qt::TextWordWrap : 0,
                                        label->text());
                                QVERIFY2(
                                        text.height() <= label->contentsRect().height(),
                                        qPrintable(label->text()));
                                QVERIFY2(
                                        text.width() <= label->contentsRect().width(),
                                        qPrintable(label->text()));
                        }
                }
        }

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

                const auto waitForNewerFrame =
                        [&mailbox](int previousNumber, PreviewSnapshot *result) {
                                QElapsedTimer timeout;
                                timeout.start();
                                while (timeout.elapsed() < 5000) {
                                        PreviewSnapshot candidate;
                                        if (mailbox.take(&candidate)
                                            && candidate.frame.number > previousNumber) {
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

        void telemetryParserValidatesContractAndAge()
        {
                const qint64 nowMs = 1'800'000'000'000;
                const auto encodedSnapshot = [](qint64 sequence,
                                                double temperature,
                                                qint64 timestamp) {
                        QJsonObject object;
                        object.insert(QStringLiteral("schema_version"), 1);
                        object.insert(QStringLiteral("sequence"), static_cast<double>(sequence));
                        object.insert(QStringLiteral("temperature_c"), temperature);
                        object.insert(QStringLiteral("timestamp_ms"), static_cast<double>(timestamp));
                        return QJsonDocument(object).toJson(QJsonDocument::Compact);
                };

                const TelemetrySnapshot current
                        = parseTelemetry(encodedSnapshot(0, 23.5, nowMs), nowMs);
                QCOMPARE(current.status, TelemetrySnapshot::Status::Available);
                QCOMPARE(current.sequence, qint64(0));
                QCOMPARE(current.temperatureC, 23.5);

                QCOMPARE(
                        parseTelemetry(QByteArrayLiteral("{"), nowMs).status,
                        TelemetrySnapshot::Status::Unavailable);
                QCOMPARE(
                        parseTelemetry(encodedSnapshot(1, 23.5, nowMs - 3001), nowMs).status,
                        TelemetrySnapshot::Status::Stale);
                QCOMPARE(
                        parseTelemetry(encodedSnapshot(1, 23.5, nowMs + 3001), nowMs).status,
                        TelemetrySnapshot::Status::Unavailable);
                QCOMPARE(
                        parseTelemetry(encodedSnapshot(1, 41.0, nowMs), nowMs).status,
                        TelemetrySnapshot::Status::Unavailable);
                QCOMPARE(
                        parseTelemetry(QByteArray(4097, ' '), nowMs).status,
                        TelemetrySnapshot::Status::Unavailable);
        }

        void telemetryFileRecoversAfterMissingAndMalformedSnapshots()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString path = directory.filePath(QStringLiteral("telemetry.json"));
                const qint64 nowMs = 1'800'000'000'000;
                QCOMPARE(
                        readTelemetryFile(path, nowMs).status,
                        TelemetrySnapshot::Status::Unavailable);

                {
                        QFile malformed(path);
                        QVERIFY(malformed.open(QIODevice::WriteOnly));
                        QCOMPARE(malformed.write("not-json"), qint64(8));
                }
                QCOMPARE(
                        readTelemetryFile(path, nowMs).status,
                        TelemetrySnapshot::Status::Unavailable);

                QJsonObject object;
                object.insert(QStringLiteral("schema_version"), 1);
                object.insert(QStringLiteral("sequence"), 7);
                object.insert(QStringLiteral("temperature_c"), 26.0);
                object.insert(QStringLiteral("timestamp_ms"), static_cast<double>(nowMs));
                QSaveFile valid(path);
                QVERIFY(valid.open(QIODevice::WriteOnly));
                const QByteArray encoded = QJsonDocument(object).toJson(QJsonDocument::Compact);
                QCOMPARE(valid.write(encoded), qint64(encoded.size()));
                QVERIFY(valid.commit());

                const TelemetrySnapshot recovered = readTelemetryFile(path, nowMs);
                QCOMPARE(recovered.status, TelemetrySnapshot::Status::Available);
                QCOMPARE(recovered.sequence, qint64(7));
                QCOMPARE(recovered.temperatureC, 26.0);
        }

        void bundledAboutResourceExplainsBothWorkloads()
        {
                QFile about(QStringLiteral(":/example/about.txt"));
                QVERIFY(about.open(QIODevice::ReadOnly));
                const QByteArray content = about.readAll();
                QVERIFY(content.contains("grayscale image frames"));
                QVERIFY(content.contains("background telemetry service"));
                QVERIFY(content.contains("systemd owns the service lifecycle"));
        }
};

QTEST_MAIN(ExampleApplicationTests)
#include "test_example_application.moc"
