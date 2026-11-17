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

        State state(const QString &id) const
        {
                return controller->applicationState(id)->state;
        }

        quint64 run(const QString &id) const
        {
                return controller->applicationState(id)->runId;
        }

        void selection(const QString &desired, const QString &foreground)
        {
                QCOMPARE(controller->desiredApplicationId(), desired);
                QCOMPARE(controller->foregroundApplicationId(), foreground);
        }

        void useBackgroundPolicy()
        {
                controller = std::make_unique<ApplicationController>(
                        *catalog, ApplicationController::Policy::Background);
                connectActions();
        }

        void connectActions()
        {
                connect(controller.get(), &ApplicationController::startRequested, this,
                        [this](const ApplicationInfo &application, quint64 id) {
                                QCOMPARE(state(application.id), State::Starting);
                                QCOMPARE(run(application.id), id);
                                QCOMPARE(application.arguments, QStringList{"--test"});
                                actions.append("start " + application.id);
                        });
                connect(controller.get(), &ApplicationController::stopRequested, this,
                        [this](quint64 id) {
                                QString applicationId;
                                for (const QString &candidate : {"a", "b", "c"}) {
                                        if (run(candidate) == id) {
                                                applicationId = candidate;
                                        }
                                }
                                QVERIFY(!applicationId.isEmpty());
                                QCOMPARE(state(applicationId), State::Stopping);
                                actions.append("stop " + applicationId);
                        });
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
                connectActions();
        }

        void initialAndInvalidRequests()
        {
                QCOMPARE(controller->catalog(), catalog.get());
                QCOMPARE(controller->policy(), ApplicationController::Policy::Terminate);
                selection("", "");
                QCOMPARE(state("a"), State::Idle);
                QCOMPARE(run("a"), quint64(0));
                QVERIFY(!controller->applicationState("missing"));
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                controller->requestClose();
                QVERIFY(controller->requestStop("a"));
                controller->reportStarted(0);
                controller->reportFinished(0);
                for (const QString &id : {"", "missing", " a "}) {
                        QVERIFY(!controller->requestApplication(id));
                        QVERIFY(!controller->requestStop(id));
                        QCOMPARE(errors.last().at(0).toString(), id);
                        QVERIFY(!errors.last().at(1).toString().isEmpty());
                }
                QCOMPARE(errors.size(), 6);
                QCOMPARE(changes.size(), 0);
                QVERIFY(actions.isEmpty());
                QVERIFY(controller->requestApplication("a"));
                QVERIFY(!controller->requestApplication("missing"));
                selection("a", "");
                QCOMPARE(state("a"), State::Starting);
        }

        void normalTerminateLifecycle()
        {
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                controller->requestApplication("a");
                const auto id = run("a");
                QVERIFY(id != 0);
                controller->requestApplication("a");
                QCOMPARE(changes.size(), 1);
                controller->reportStarted(id);
                selection("a", "a");
                QCOMPARE(state("a"), State::Running);
                controller->reportStarted(id);
                controller->requestApplication("a");
                QCOMPARE(changes.size(), 2);
                controller->requestClose();
                selection("", "");
                QCOMPARE(state("a"), State::Stopping);
                controller->requestClose();
                QCOMPARE(changes.size(), 3);
                controller->reportFinished(id);
                QCOMPARE(state("a"), State::Idle);
                QCOMPARE(run("a"), quint64(0));
                QCOMPARE(changes.size(), 4);
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
        }

        void terminateSwitchUsesLatestSelection()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->reportStarted(a);
                controller->requestApplication("b");
                selection("b", "");
                QCOMPARE(state("a"), State::Stopping);
                QCOMPARE(state("b"), State::Idle);
                controller->requestApplication("c");
                controller->requestApplication("c");
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
                controller->reportFinished(a);
                selection("c", "");
                QCOMPARE(state("c"), State::Starting);
                QVERIFY(run("c") > a);
                QCOMPARE(actions, QStringList({"start a", "stop a", "start c"}));
        }

        void startupSelectionIsReversibleUntilStopCommitted()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                controller->requestApplication("c");
                QCOMPARE(state("a"), State::Starting);
                QCOMPARE(state("c"), State::Idle);
                controller->requestApplication("a");
                controller->reportStarted(a);
                selection("a", "a");
                QCOMPARE(actions, QStringList{"start a"});
        }

        void startupSwitchWaitsAndCloseCancelsPending()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                controller->reportStarted(a);
                QCOMPARE(state("a"), State::Stopping);
                QCOMPARE(state("b"), State::Idle);
                controller->requestClose();
                controller->reportFinished(a);
                selection("", "");
                QCOMPARE(state("b"), State::Idle);
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
        }

        void explicitStopCancelsIdlePendingSelection()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                QVERIFY(controller->requestStop("b"));
                selection("", "");
                QCOMPARE(state("a"), State::Starting);
                controller->reportStarted(a);
                QCOMPARE(state("a"), State::Stopping);
                controller->reportFinished(a);
                QCOMPARE(state("b"), State::Idle);
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
        }

        void closeDuringStartup()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestClose();
                selection("", "");
                QCOMPARE(state("a"), State::Starting);
                QCOMPARE(actions, QStringList{"start a"});
                controller->reportStarted(a);
                QCOMPARE(state("a"), State::Stopping);
                controller->reportFinished(a);
                QCOMPARE(state("a"), State::Idle);
        }

        void reselectCommittedStop_data()
        {
                QTest::addColumn<bool>("background");
                QTest::addColumn<bool>("started");
                for (bool background : {false, true}) {
                        QTest::newRow(background ? "background-starting" : "terminate-starting")
                                << background << false;
                        QTest::newRow(background ? "background-running" : "terminate-running")
                                << background << true;
                }
        }

        void reselectCommittedStop()
        {
                QFETCH(bool, background);
                QFETCH(bool, started);
                if (background) {
                        useBackgroundPolicy();
                }
                controller->requestApplication("a");
                const auto a = run("a");
                if (started) {
                        controller->reportStarted(a);
                }
                controller->requestStop("a");
                controller->requestApplication("a");
                selection("a", "");
                controller->reportStarted(a);
                QCOMPARE(state("a"), State::Stopping);
                controller->reportFinished(a);
                QCOMPARE(state("a"), State::Starting);
                QVERIFY(run("a") > a);
                QCOMPARE(actions, QStringList({"start a", "stop a", "start a"}));
        }

        void failureAndManualRetry_data()
        {
                reselectCommittedStop_data();
        }

        void failureAndManualRetry()
        {
                QFETCH(bool, background);
                QFETCH(bool, started);
                if (background) {
                        useBackgroundPolicy();
                }
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                controller->requestApplication("a");
                const auto a = run("a");
                if (started) {
                        controller->reportStarted(a);
                }
                controller->reportFinished(a, "failure");
                selection("", "");
                QCOMPARE(state("a"), State::Idle);
                QCOMPARE(errors.size(), 1);
                QCOMPARE(errors.first().at(0).toString(), QString("a"));
                QCOMPARE(errors.first().at(1).toString(), QString("failure"));
                QCOMPARE(actions, QStringList{"start a"});
                controller->requestApplication("a");
                QVERIFY(run("a") > a);
        }

        void failedStartPreservesDifferentPendingSelection()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                controller->reportFinished(a, "failed start");
                selection("b", "");
                QCOMPARE(state("b"), State::Starting);
                QCOMPARE(actions, QStringList({"start a", "start b"}));
        }

        void normalExitAndStaleReports()
        {
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                controller->requestApplication("a");
                const auto old = run("a");
                controller->reportStarted(old);
                controller->reportFinished(old);
                selection("", "");
                QVERIFY(errors.isEmpty());
                controller->requestApplication("a");
                const auto a = run("a");
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                for (quint64 stale : {quint64(0), old, a + 1}) {
                        controller->reportStarted(stale);
                        controller->reportFinished(stale, "stale");
                }
                QCOMPARE(state("a"), State::Starting);
                QCOMPARE(changes.size(), 0);
                controller->reportStarted(a);
                controller->reportStarted(a);
                QCOMPARE(changes.size(), 1);
                controller->reportFinished(a);
                controller->reportFinished(a, "duplicate");
                QCOMPARE(changes.size(), 2);
                QVERIFY(errors.isEmpty());
        }

        void backgroundCloseAndReopenRetainsRun()
        {
                useBackgroundPolicy();
                QCOMPARE(controller->policy(), ApplicationController::Policy::Background);
                controller->requestApplication("a");
                const auto a = run("a");
                controller->reportStarted(a);
                controller->requestClose();
                selection("", "");
                QCOMPARE(state("a"), State::Running);
                controller->requestApplication("a");
                selection("a", "a");
                QCOMPARE(run("a"), a);
                QCOMPARE(actions, QStringList{"start a"});
        }

        void backgroundConcurrentStartsAndLatestForeground()
        {
                useBackgroundPolicy();
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                const auto b = run("b");
                QVERIFY(b > a);
                controller->requestApplication("c");
                const auto c = run("c");
                QVERIFY(c > b);
                selection("c", "");
                controller->reportStarted(b);
                selection("c", "");
                controller->reportStarted(c);
                selection("c", "c");
                controller->reportStarted(a);
                selection("c", "c");
                QCOMPARE(state("a"), State::Running);
                QCOMPARE(state("b"), State::Running);
                controller->requestApplication("a");
                selection("a", "a");
                QCOMPARE(run("a"), a);
                QCOMPARE(actions, QStringList({"start a", "start b", "start c"}));
        }

        void backgroundCloseDuringStartup()
        {
                useBackgroundPolicy();
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestClose();
                controller->reportStarted(a);
                selection("", "");
                QCOMPARE(state("a"), State::Running);
                controller->requestApplication("a");
                selection("a", "a");
                QCOMPARE(run("a"), a);
                QCOMPARE(actions, QStringList{"start a"});
        }

        void backgroundExplicitStopIsIndependent()
        {
                useBackgroundPolicy();
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                const auto b = run("b");
                controller->reportStarted(b);
                controller->requestStop("a");
                controller->requestStop("a");
                selection("b", "b");
                controller->reportStarted(a);
                QCOMPARE(state("a"), State::Stopping);
                selection("b", "b");
                controller->reportFinished(a);
                QCOMPARE(state("a"), State::Idle);
                selection("b", "b");
                QCOMPARE(run("b"), b);
                QCOMPARE(actions, QStringList({"start a", "start b", "stop a"}));
        }

        void backgroundFailureIsolationAndStaleEvents()
        {
                useBackgroundPolicy();
                controller->requestApplication("a");
                const auto a = run("a");
                controller->requestApplication("b");
                const auto b = run("b");
                controller->reportStarted(b);
                controller->reportFinished(a, "startup failure");
                selection("b", "b");
                controller->requestApplication("a");
                const auto retry = run("a");
                controller->reportStarted(retry);
                controller->requestApplication("b");
                controller->reportFinished(retry, "background crash");
                selection("b", "b");
                QSignalSpy changes(controller.get(), &ApplicationController::stateChanged);
                QSignalSpy errors(controller.get(), &ApplicationController::errorOccurred);
                controller->reportStarted(a);
                controller->reportFinished(a, "stale a");
                controller->reportStarted(retry);
                controller->reportFinished(retry, "stale retry");
                QCOMPARE(changes.size(), 0);
                QCOMPARE(errors.size(), 0);
                QCOMPARE(run("b"), b);
                controller->reportFinished(b, "foreground crash");
                selection("", "");
                QCOMPARE(state("b"), State::Idle);
        }

        void reentrantInitialCloseAndSynchronousExecutor()
        {
                connect(controller.get(), &ApplicationController::stateChanged, this, [this] {
                        if (state("a") == State::Starting
                            && controller->desiredApplicationId() == "a") {
                                controller->reportStarted(run("a"));
                                controller->reportFinished(run("a"));
                                controller->requestClose();
                        }
                });
                connect(controller.get(), &ApplicationController::startRequested, this,
                        [this](const ApplicationInfo &, quint64 id) { controller->reportStarted(id); });
                connect(controller.get(), &ApplicationController::stopRequested, this,
                        [this](quint64 id) { controller->reportFinished(id); });
                controller->requestApplication("a");
                selection("", "");
                QCOMPARE(state("a"), State::Idle);
                QCOMPARE(actions, QStringList({"start a", "stop a"}));
                controller->requestApplication("b");
                selection("b", "b");
                controller->requestApplication("c");
                selection("c", "c");
                QCOMPARE(actions, QStringList({"start a", "stop a", "start b", "stop b", "start c"}));
        }

        void reentrantFinishReplacesAttemptBeforeOldStop()
        {
                controller->requestApplication("a");
                const auto a = run("a");
                controller->reportStarted(a);
                connect(controller.get(), &ApplicationController::stateChanged, this, [this, a] {
                        if (state("a") == State::Stopping && run("a") == a) {
                                controller->reportFinished(a);
                        }
                });
                controller->requestApplication("b");
                selection("b", "");
                QCOMPARE(state("b"), State::Starting);
                QCOMPARE(actions, QStringList({"start a", "start b"}));
        }

        void backgroundReentrantSelectionAndSynchronousReports()
        {
                useBackgroundPolicy();
                connect(controller.get(), &ApplicationController::stateChanged, this, [this] {
                        if (controller->desiredApplicationId() == "a") {
                                controller->requestApplication("b");
                        }
                });
                connect(controller.get(), &ApplicationController::startRequested, this,
                        [this](const ApplicationInfo &, quint64 id) { controller->reportStarted(id); });
                connect(controller.get(), &ApplicationController::stopRequested, this,
                        [this](quint64 id) { controller->reportFinished(id); });
                controller->requestApplication("a");
                selection("b", "b");
                QCOMPARE(state("a"), State::Running);
                QCOMPARE(state("b"), State::Running);
                controller->requestStop("a");
                selection("b", "b");
                QCOMPARE(state("a"), State::Idle);
                QCOMPARE(actions, QStringList({"start a", "start b", "stop a"}));
        }
};

QTEST_GUILESS_MAIN(ApplicationControllerTest)
#include "applicationControllerTest.moc"
