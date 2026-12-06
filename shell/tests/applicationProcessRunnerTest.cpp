#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include <QCoreApplication>
#include <QElapsedTimer>
#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSignalSpy>
#include <QPointer>
#include <QProcess>
#include <QScopeGuard>
#include <QTemporaryDir>
#include <QTest>

#include <cerrno>
#include <csignal>

class ApplicationProcessRunnerTest : public QObject
{
        Q_OBJECT

private:
        QTemporaryDir directory;
        QString childPath;

        bool addApplication(const QString &id, const QString &mode,
                               const QString &readyFile, int exitCode = 0,
                               const QStringList &extra = {}, const QString &executable = {})
        {
                const auto path = directory.filePath(id);
                if (!QDir().mkpath(path))
                        return false;
                QJsonArray arguments{readyFile, mode, QString::number(exitCode)};
                for (const auto &argument : extra)
                        arguments.append(argument);
                const QJsonObject launch{{"id", id}, {"runtime", "native"},
                                         {"code", executable.isEmpty() ? childPath : executable},
                                         {"runtimeParameters", QJsonObject{{"arguments", arguments}}}};
                const QJsonObject metadata{{"id", id}, {"name", QJsonObject{{"en", id}}},
                                           {"version", "1"},
                                           {"applications", QJsonArray{launch}}};
                QFile file(path + "/info.json");
                if (!file.open(QIODevice::WriteOnly))
                        return false;
                file.write(QJsonDocument(metadata).toJson());
                return file.error() == QFileDevice::NoError;
        }

        bool waitForFile(const QString &path, int timeout = 3000)
        {
                QElapsedTimer timer;
                timer.start();
                while (!QFile::exists(path) && timer.elapsed() < timeout)
                        QTest::qWait(10);
                return QFile::exists(path);
        }

private slots:
        void initTestCase()
        {
                QVERIFY(directory.isValid());
                childPath = QCoreApplication::applicationDirPath() + "/process-runner-child";
                QVERIFY(QFile::exists(childPath));
        }

        void terminateWaitsBeforeStartingNext()
        {
                const auto readyA = directory.filePath("a.ready");
                const auto readyB = directory.filePath("b.ready");
                QVERIFY(addApplication("a", "ignore-term", readyA));
                QVERIFY(addApplication("b", "run", readyB));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog);
                ApplicationProcessRunner runner(controller);
                QSignalSpy started(&runner, &ApplicationProcessRunner::processStarted);
                QPointer<QProcess> processA;
                bool exitedBeforeB = false;
                connect(&controller, &ApplicationController::startRequested, this,
                        [&runner, &processA, &exitedBeforeB](const ApplicationInfo &application,
                                                             quint64) {
                                if (application.id == "a")
                                        processA = runner.findChild<QProcess *>();
                                if (application.id == "b")
                                        exitedBeforeB = !processA
                                                        || processA->state() == QProcess::NotRunning;
                        });
                QVERIFY(controller.requestApplication("a"));
                QVERIFY(waitForFile(readyA));
                QTRY_VERIFY_WITH_TIMEOUT(processA && processA->state() == QProcess::Running, 3000);
                QCOMPARE(started.count(), 1);
                QCOMPARE(started.first().at(0).toULongLong(), controller.applicationState("a")->runId);
                QCOMPARE(started.first().at(1).toLongLong(), processA->processId());
                QVERIFY(controller.requestApplication("b"));
                QVERIFY(waitForFile(readyB, 5000));
                QCOMPARE(controller.applicationState("a")->state, ApplicationController::State::Idle);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state,
                                          ApplicationController::State::Running, 3000);
                QVERIFY(exitedBeforeB);
                controller.requestClose();
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state,
                                          ApplicationController::State::Idle, 3000);
        }

        void terminateWaitsForHelperAfterMainExits()
        {
                const auto readyA = directory.filePath("group-a.ready");
                const auto readyB = directory.filePath("group-b.ready");
                QVERIFY(addApplication("a", "run-with-helper", readyA));
                QVERIFY(addApplication("b", "run", readyB));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog);
                ApplicationProcessRunner runner(controller);
                QVERIFY(controller.requestApplication("a"));
                QVERIFY(waitForFile(readyA));
                QFile helperReady(readyA + ".helper");
                QVERIFY(waitForFile(helperReady.fileName()));
                QVERIFY(helperReady.open(QIODevice::ReadOnly));
                const auto helperPid = helperReady.readAll().toInt();
                QVERIFY(helperPid > 0);
                bool helperExitedBeforeB = false;
                const auto cleanup = qScopeGuard([&] {
                        if (!helperExitedBeforeB)
                                ::kill(helperPid, SIGKILL);
                });
                QCOMPARE(::kill(helperPid, 0), 0);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state,
                                          ApplicationController::State::Running, 3000);
                connect(&controller, &ApplicationController::startRequested, this,
                        [&](const ApplicationInfo &application, quint64) {
                                if (application.id == "b")
                                        helperExitedBeforeB = ::kill(helperPid, 0) == -1
                                                               && errno == ESRCH;
                        });

                QVERIFY(controller.requestApplication("b"));
                QCOMPARE(controller.applicationState("a")->state, ApplicationController::State::Stopping);
                QVERIFY(waitForFile(readyB, 5000));
                QVERIFY(helperExitedBeforeB);
                QCOMPARE(controller.applicationState("a")->state, ApplicationController::State::Idle);
                controller.requestClose();
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state,
                                          ApplicationController::State::Idle, 3000);
        }

        void backgroundRunsAndCanStopIndependently()
        {
                QVERIFY(addApplication("a", "run", directory.filePath("bg-a.ready")));
                QVERIFY(addApplication("b", "run", directory.filePath("bg-b.ready")));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog, ApplicationController::Policy::Background);
                ApplicationProcessRunner runner(controller);
                controller.requestApplication("a");
                QVERIFY(waitForFile(directory.filePath("bg-a.ready")));
                controller.requestApplication("b");
                QVERIFY(waitForFile(directory.filePath("bg-b.ready")));
                QCOMPARE(controller.applicationState("a")->state, ApplicationController::State::Running);
                QVERIFY(controller.requestStop("a"));
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state,
                                          ApplicationController::State::Idle, 3000);
                QCOMPARE(controller.applicationState("b")->state, ApplicationController::State::Running);
                controller.requestStop("b");
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state,
                                          ApplicationController::State::Idle, 3000);
        }

        void backgroundCloseAndReselectSameRun()
        {
                const auto ready = directory.filePath("reselect.ready");
                QVERIFY(addApplication("reselect", "run", ready));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog, ApplicationController::Policy::Background);
                ApplicationProcessRunner runner(controller);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                controller.requestApplication("reselect");
                QVERIFY(waitForFile(ready));
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("reselect")->state,
                                          ApplicationController::State::Running, 3000);
                const auto runId = controller.applicationState("reselect")->runId;
                controller.requestClose();
                QCOMPARE(controller.applicationState("reselect")->state,
                         ApplicationController::State::Running);
                controller.requestApplication("reselect");
                QCOMPARE(controller.applicationState("reselect")->runId, runId);
                QCOMPARE(starts.count(), 1);
                controller.requestStop("reselect");
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("reselect")->state,
                                          ApplicationController::State::Idle, 3000);
        }

        void crashIsReportedAndOtherRunSurvives()
        {
                QVERIFY(addApplication("crash", "crash", directory.filePath("crash.ready")));
                QVERIFY(addApplication("healthy", "run", directory.filePath("healthy.ready")));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog, ApplicationController::Policy::Background);
                ApplicationProcessRunner runner(controller);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                controller.requestApplication("healthy");
                QVERIFY(waitForFile(directory.filePath("healthy.ready")));
                controller.requestApplication("crash");
                QVERIFY(waitForFile(directory.filePath("crash.ready")));
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("crash")->state,
                                          ApplicationController::State::Idle, 3000);
                QCOMPARE(errors.count(), 1);
                QCOMPARE(controller.applicationState("healthy")->state,
                         ApplicationController::State::Running);
                controller.requestStop("healthy");
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("healthy")->state,
                                          ApplicationController::State::Idle, 3000);
        }

        void failedLaunchReportsOnceAndCanRetry()
        {
                const auto privateChild = directory.filePath("retry-child");
                QVERIFY(QFile::copy(childPath, privateChild));
                QVERIFY(addApplication("a", "run", directory.filePath("retry.ready"), 0, {}, privateChild));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog);
                ApplicationProcessRunner runner(controller);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                const auto hiddenChild = privateChild + ".hidden";
                QVERIFY(QFile::rename(privateChild, hiddenChild));
                QVERIFY(controller.requestApplication("a"));
                QTRY_COMPARE_WITH_TIMEOUT(errors.count(), 1, 3000);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state,
                                          ApplicationController::State::Idle, 3000);
                QVERIFY(QFile::rename(hiddenChild, privateChild));
                QVERIFY(controller.requestApplication("a"));
                QVERIFY(waitForFile(directory.filePath("retry.ready")));
                QCOMPARE(errors.count(), 1);
                controller.requestClose();
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state,
                                          ApplicationController::State::Idle, 3000);
        }

        void normalExitAndArguments()
        {
                const auto ready = directory.filePath("args.ready");
                QVERIFY(addApplication("a", "exit", ready, 0, {"two words", ""}));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(catalog);
                ApplicationProcessRunner runner(controller);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                controller.requestApplication("a");
                QVERIFY(waitForFile(ready));
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state,
                                          ApplicationController::State::Idle, 3000);
                QFile file(ready);
                QVERIFY(file.open(QIODevice::ReadOnly));
                QCOMPARE(file.readAll(), QByteArray("two words\n\n"));
                QCOMPARE(errors.count(), 0);
        }
};

QTEST_GUILESS_MAIN(ApplicationProcessRunnerTest)
#include "applicationProcessRunnerTest.moc"
