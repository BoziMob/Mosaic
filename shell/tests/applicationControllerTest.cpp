#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTemporaryDir>
#include <QtTest>
#include <memory>

class ApplicationControllerTest : public QObject
{
        Q_OBJECT
        using State = ApplicationController::State;
        QTemporaryDir directory;
        std::unique_ptr<ApplicationCatalog> catalog;
        std::unique_ptr<ApplicationController> controller;
        QStringList actions;

        void check(State state, const QString &active, const QString &desired)
        {
                QCOMPARE(controller->state(), state);
                QCOMPARE(controller->activeApplicationId(), active);
                QCOMPARE(controller->desiredApplicationId(), desired);
                QCOMPARE(controller->runId() == 0, state == State::Idle);
        }

private slots:
        void initTestCase()
        {
                QVERIFY(directory.isValid());
                QFile executable(directory.filePath("program"));
                QVERIFY(executable.open(QIODevice::WriteOnly));
                QVERIFY(executable.write("fixture, never executed\n") > 0);
                QVERIFY(executable.setPermissions(QFileDevice::ReadOwner | QFileDevice::ExeOwner));
                for (const QString &id : {"a", "b", "c"}) {
                        QVERIFY(QDir().mkpath(directory.filePath(id)));
                        QFile file(directory.filePath(id + "/info.json"));
                        QVERIFY(file.open(QIODevice::WriteOnly));
                        const QJsonObject object{
                                {"id", id}, {"name", QJsonObject{{"en", id}}}, {"version", "1"},
                                {"applications", QJsonArray{QJsonObject{
                                        {"id", id}, {"runtime", "native"},
                                        {"code", executable.fileName()},
                                        {"runtimeParameters", QJsonObject{{"arguments", QJsonArray{"--test"}}}}}}}};
                        QVERIFY(file.write(QJsonDocument(object).toJson()) > 0);
                }
        }

        void init()
        {
                catalog = std::make_unique<ApplicationCatalog>(directory.path());
                QCOMPARE(catalog->rowCount(), 3);
                controller = std::make_unique<ApplicationController>(*catalog);
                actions.clear();
                connect(controller.get(), &ApplicationController::startRequested, this,
                        [this](const ApplicationInfo &application, quint64 id) {
                                QCOMPARE(controller->state(), State::Starting);
                                QCOMPARE(controller->runId(), id);
                                QCOMPARE(controller->activeApplicationId(), application.id);
                                QCOMPARE(application.arguments, QStringList{"--test"});
                                actions.append("start " + application.id);
                        });
                connect(controller.get(), &ApplicationController::stopRequested, this,
                        [this](quint64 id) {
                                QCOMPARE(controller->state(), State::Stopping);
                                QCOMPARE(controller->runId(), id);
                                actions.append("stop " + controller->activeApplicationId());
                        });
        }

        void invalidRequestsPreserveState()
        {
                QCOMPARE(controller->catalog(), catalog.get());
                check(State::Idle, "", "");
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                for (const QString &id : {"", "missing", " a "}) {
                        QVERIFY(!controller->requestApplication(id));
                        QCOMPARE(errors.last().at(0).toString(), id);
                        QVERIFY(!errors.last().at(1).toString().isEmpty());
                }
                QCOMPARE(errors.size(), 3);
                QCOMPARE(changes.size(), 0);
                controller->requestStop();
                controller->reportStarted(0);
                controller->reportFinished(0);
                check(State::Idle, "", "");
                QVERIFY(actions.isEmpty());
                QVERIFY(controller->requestApplication("a"));
                const auto run = controller->runId();
                QVERIFY(!controller->requestApplication("missing"));
                check(State::Starting, "a", "a");
                QCOMPARE(controller->runId(), run);
        }

        void normalLifecycleAndRepeatedRequests()
        {
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                QVERIFY(controller->requestApplication("a"));
                const auto run = controller->runId();
                check(State::Starting, "a", "a");
                controller->requestApplication("a");
                QCOMPARE(changes.size(), 1);
                controller->reportStarted(run);
                check(State::Running, "a", "a");
                controller->reportStarted(run);
                controller->requestApplication("a");
                QCOMPARE(changes.size(), 2);
                controller->requestStop();
                check(State::Stopping, "a", "");
                controller->requestStop();
                QCOMPARE(changes.size(), 3);
                controller->reportFinished(run);
                check(State::Idle, "", "");
                QCOMPARE(changes.size(), 4);
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
        }

        void switchingWaitsForTerminationAndLatestSelectionWins()
        {
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->reportStarted(run);
                controller->requestApplication("b");
                check(State::Stopping, "a", "b");
                controller->requestApplication("c");
                controller->requestApplication("c");
                check(State::Stopping, "a", "c");
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
                controller->reportFinished(run);
                check(State::Starting, "c", "c");
                QVERIFY(controller->runId() > run);
                QCOMPARE(actions, QStringList({"start a", "stop a", "start c"}));
        }

        void selectionDuringStartup()
        {
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->requestApplication("b");
                controller->requestApplication("c");
                check(State::Starting, "a", "c");
                QCOMPARE(actions, QStringList{"start a"});
                controller->reportStarted(run);
                check(State::Stopping, "a", "c");
                controller->reportFinished(run);
                check(State::Starting, "c", "c");
                QCOMPARE(actions, QStringList({"start a", "stop a", "start c"}));
        }

        void selectingOriginalDuringStartupCancelsSwitch()
        {
                controller->requestApplication("a");
                controller->requestApplication("b");
                controller->requestApplication("a");
                controller->reportStarted(controller->runId());
                check(State::Running, "a", "a");
                QCOMPARE(actions, QStringList{"start a"});
        }

        void stopDuringStartup()
        {
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->requestStop();
                check(State::Starting, "a", "");
                QCOMPARE(actions, QStringList{"start a"});
                controller->reportStarted(run);
                check(State::Stopping, "a", "");
                controller->reportFinished(run);
                check(State::Idle, "", "");
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
        }

        void stopCancelsPendingSelection()
        {
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->reportStarted(run);
                controller->requestApplication("b");
                controller->requestStop();
                controller->reportFinished(run);
                check(State::Idle, "", "");
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
        }

        void reselectStoppingApplicationStartsFreshRun()
        {
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->reportStarted(run);
                controller->requestStop();
                controller->requestApplication("a");
                controller->reportStarted(run);
                check(State::Stopping, "a", "a");
                controller->reportFinished(run);
                check(State::Starting, "a", "a");
                QVERIFY(controller->runId() > run);
                QCOMPARE(actions, QStringList({"start a", "stop a", "start a"}));
        }

        void failureAndManualRetry_data()
        {
                QTest::addColumn<bool>("started");
                QTest::newRow("failed-start") << false;
                QTest::newRow("crash") << true;
        }

        void failureAndManualRetry()
        {
                QFETCH(bool, started);
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                controller->requestApplication("a");
                const auto run = controller->runId();
                if (started) {
                        controller->reportStarted(run);
                }
                controller->reportFinished(run, "failure");
                check(State::Idle, "", "");
                QCOMPARE(errors.size(), 1);
                QCOMPARE(errors.first().at(0).toString(), QString("a"));
                QCOMPARE(errors.first().at(1).toString(), QString("failure"));
                QCOMPARE(actions, QStringList{"start a"});
                controller->requestApplication("a");
                QVERIFY(controller->runId() > run);
                check(State::Starting, "a", "a");
        }

        void normalExitReturnsIdleWithoutError()
        {
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->reportStarted(run);
                controller->reportFinished(run);
                check(State::Idle, "", "");
                QVERIFY(errors.isEmpty());
                QCOMPARE(actions, QStringList{"start a"});
        }

        void failedStartPreservesDifferentPendingSelection()
        {
                controller->requestApplication("a");
                const auto run = controller->runId();
                controller->requestApplication("b");
                controller->reportFinished(run, "failed start");
                check(State::Starting, "b", "b");
                QCOMPARE(actions, QStringList({"start a", "start b"}));
        }

        void staleAndDuplicateReports()
        {
                controller->requestApplication("a");
                const auto oldRun = controller->runId();
                controller->reportFinished(oldRun);
                controller->requestApplication("a");
                const auto run = controller->runId();
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                for (quint64 stale : {quint64(0), oldRun, run + 1}) {
                        controller->reportStarted(stale);
                        controller->reportFinished(stale, "stale");
                }
                check(State::Starting, "a", "a");
                QCOMPARE(changes.size(), 0);
                QCOMPARE(errors.size(), 0);
                controller->reportStarted(run);
                controller->reportStarted(run);
                QCOMPARE(changes.size(), 1);
                controller->reportFinished(run);
                controller->reportFinished(run, "duplicate");
                QCOMPARE(changes.size(), 2);
                QCOMPARE(errors.size(), 0);
        }

        void reentrantStateChangesDispatchActionsOnce()
        {
                connect(controller.get(), &ApplicationController::stateChanged, this, [this] {
                        if (controller->state() == State::Starting
                            && controller->desiredApplicationId() == "a") {
                                // Reports before the start action are invalid
                                controller->reportStarted(controller->runId());
                                controller->reportFinished(controller->runId());
                                controller->requestStop();
                        } else if (controller->state() == State::Stopping
                                   && controller->desiredApplicationId().isEmpty()) {
                                controller->requestApplication("b");
                        }
                });
                controller->requestApplication("a");
                check(State::Starting, "a", "");
                controller->reportStarted(controller->runId());
                check(State::Stopping, "a", "b");
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
                controller->reportFinished(controller->runId());
                check(State::Starting, "b", "b");
                QCOMPARE(actions, QStringList({"start a", "stop a", "start b"}));
        }

        void reentrantFinishReplacesRunBeforeOldStopAction()
        {
                controller->requestApplication("a");
                const auto oldRun = controller->runId();
                controller->reportStarted(oldRun);
                connect(controller.get(), &ApplicationController::stateChanged, this, [this, oldRun] {
                        if (controller->state() == State::Stopping && controller->runId() == oldRun) {
                                controller->reportFinished(oldRun);
                        }
                });
                controller->requestApplication("b");
                check(State::Starting, "b", "b");
                QCOMPARE(actions, QStringList({"start a", "start b"}));
        }

        void synchronousExecutorReports()
        {
                connect(controller.get(), &ApplicationController::startRequested, this,
                        [this](const ApplicationInfo &, quint64 run) { controller->reportStarted(run); });
                connect(controller.get(), &ApplicationController::stopRequested, this,
                        [this](quint64 run) { controller->reportFinished(run); });
                controller->requestApplication("a");
                check(State::Running, "a", "a");
                controller->requestApplication("b");
                check(State::Running, "b", "b");
                controller->requestStop();
                check(State::Idle, "", "");
                QCOMPARE(actions, QStringList({"start a", "stop a", "start b", "stop b"}));
        }
};

QTEST_GUILESS_MAIN(ApplicationControllerTest)
#include "applicationControllerTest.moc"
