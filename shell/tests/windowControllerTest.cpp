#include "WindowController.h"
#include "ApplicationCatalog.h"
#include "NotificationController.h"
#include "sessionController.h"
#include <QDir>
#include <QFile>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QtTest>

class Authentication : public AuthenticationBackend
{
public:
        quint64 request = 0;
        void authenticate(quint64 id, QString) override { request = id; }
        void finish(Result result) { emit authenticationFinished(request, result); }
};

class Client : public WindowControlClient
{
public:
        quint32 serial = 0;
        quint32 generation = 0;
        bool locked = false;
        quint32 lockSerial = 0;
        enum class Action { Register, Unregister, Activate, Shell };
        struct Call
        {
                Action action;
                quint32 serial;
                quint64 run;
                qint64 processId = 0;
        };
        QList<Call> calls;
        int releases = 0;
        quint32 registerApplication(const QString &, quint64 run, qint64 processId) override
        {
                calls.append({Action::Register, ++serial, run, processId});
                return serial;
        }
        quint32 unregisterApplication(quint64 run) override
        {
                calls.append({Action::Unregister, ++serial, run});
                return serial;
        }
        quint32 activateApplication(quint64 run) override
        {
                calls.append({Action::Activate, ++serial, run});
                return serial;
        }
        quint32 activateShell() override
        {
                calls.append({Action::Shell, ++serial, 0});
                return serial;
        }
        void complete(Result result = Result::Success)
        {
                emit requestFinished(calls.last().serial, result);
        }
        void releaseControl() override { ++releases; }

        quint32 setLocked(quint32 nextGeneration, bool nextLocked) override
        {
                generation = nextGeneration;
                locked = nextLocked;
                lockSerial = ++serial;
                return lockSerial;
        }
        void acknowledge()
        {
                emit lockStateChanged(generation, locked ? LockState::Locked : LockState::Unlocked);
                emit lockApplied(lockSerial, generation, locked);
        }
        void beginLock(quint32 generation)
        {
                emit lockStateChanged(generation, LockState::AwaitingLockScreen);
        }
};

class WindowControllerTest : public QObject
{
        Q_OBJECT
private:
        QTemporaryDir directory;

private slots:
        void initTestCase()
        {
                QVERIFY(directory.isValid());
                QVERIFY(QDir().mkpath(directory.filePath("a")));
                QFile file(directory.filePath("a/info.json"));
                QVERIFY(file.open(QIODevice::WriteOnly));
                const auto executable = QStandardPaths::findExecutable("true", {"/usr/bin", "/bin"});
                QVERIFY(!executable.isEmpty());
                QByteArray metadata = R"({
                    "id":"a", "name":{"en":"A"}, "version":"1",
                    "applications":[{"id":"a", "runtime":"native", "code":"@executable@",
                                     "runtimeParameters":{"arguments":[]}}]
                })";
                metadata.replace("@executable@", executable.toUtf8());
                QCOMPARE(file.write(metadata), metadata.size());
                file.close();
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 1);
        }

        void startupAndAuthentication()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                ApplicationCatalog catalog(directory.path());
                ApplicationController applications(catalog);
                WindowController controller(session, applications, client);
                QSignalSpy lockScreen(&controller, &WindowController::lockScreenRequested);
                QVERIFY(!controller.canUnlock());
                controller.requestUnlock("password");
                QCOMPARE(backend.request, 0);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                QCOMPARE(lockScreen.count(), 1);
                QVERIFY(client.locked);
                QVERIFY(!controller.canUnlock());
                client.acknowledge();
                QVERIFY(controller.canUnlock());
                controller.requestUnlock("wrong");
                backend.finish(Authentication::Result::REJECTED);
                QVERIFY(controller.canUnlock());
                QVERIFY(!session.getErrorMsg().isEmpty());
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                QCOMPARE(session.state(), SessionController::State::UNLOCKING);
                QVERIFY(!client.locked);
                QVERIFY(!controller.canLaunchApplications());
                emit client.lockApplied(client.serial - 1, 1, false);
                emit client.lockApplied(client.serial, 2, false);
                QVERIFY(session.isLocked());
                client.acknowledge();
                QVERIFY(!session.isLocked());
                QVERIFY(controller.canLaunchApplications());
                controller.requestLock();
                QVERIFY(session.isLocked());
                QVERIFY(client.locked);
                QVERIFY(!controller.canUnlock());
                client.acknowledge();
                QVERIFY(controller.canUnlock());
        }

        void handledAlertWaitsForConfirmedUnlock()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                ApplicationCatalog catalog(directory.path());
                ApplicationController applications(catalog);
                WindowController windows(session, applications, client);
                NotificationController alerts;
                connect(&session, &SessionController::stateChanged, &alerts,
                        [&] { alerts.setLocked(session.isLocked()); });
                connect(&alerts, &NotificationController::applicationRequested,
                        &windows, &WindowController::requestApplication);
                QSignalSpy launches(&alerts, &NotificationController::applicationRequested);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();

                QVERIFY(alerts.post({"a", "Alarm", "Check", NotificationController::Priority::Critical}));
                alerts.handle();
                QVERIFY(!alerts.current());
                QCOMPARE(backend.request, 0);
                windows.requestUnlock("wrong");
                backend.finish(Authentication::Result::REJECTED);
                QVERIFY(session.isLocked());
                QVERIFY(launches.isEmpty());
                windows.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                QVERIFY(session.isLocked());
                QVERIFY(launches.isEmpty());
                client.acknowledge();
                QCOMPARE(launches.count(), 1);
                QCOMPARE(launches.first().first().toString(), QStringLiteral("a"));
                QCOMPARE(applications.applicationState("a")->state, ApplicationController::State::Starting);
        }

        void lockCancelsPendingUnlock()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                ApplicationCatalog catalog(directory.path());
                ApplicationController applications(catalog);
                WindowController controller(session, applications, client);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                const auto staleSerial = client.serial;
                client.beginLock(2);
                emit client.lockApplied(staleSerial, 1, false);
                QCOMPARE(session.state(), SessionController::State::LOCKED);
                QVERIFY(!controller.canUnlock());
                client.acknowledge();
                QVERIFY(controller.canUnlock());
                controller.requestUnlock("password");
                client.beginLock(3);
                backend.finish(Authentication::Result::SUCCESS);
                QCOMPARE(session.state(), SessionController::State::LOCKED);
                client.acknowledge();
                QVERIFY(controller.canUnlock());
        }

        void desktopAndConnectionFailure()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                ApplicationCatalog catalog(directory.path());
                ApplicationController applications(catalog);
                WindowController controller(session, applications, client);
                QSignalSpy recovery(&controller, &WindowController::recoveryRequested);
                emit client.modeChanged(Client::Mode::Desktop);
                QVERIFY(controller.canUnlock());
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                QVERIFY(controller.canLaunchApplications());
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();
                QVERIFY(session.isLocked());
                emit client.modeChanged(Client::Mode::Failed);
                QCOMPARE(recovery.count(), 1);
                QCOMPARE(client.releases, 1);
                QVERIFY(!controller.canUnlock());
                QVERIFY(!controller.canLaunchApplications());
                QVERIFY(!session.getErrorMsg().isEmpty());
                emit client.modeChanged(Client::Mode::Desktop);
                QCOMPARE(recovery.count(), 1);
                QVERIFY(!controller.canUnlock());
        }

        void sessionLockSupersedesUnlock()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                ApplicationCatalog catalog(directory.path());
                ApplicationController applications(catalog);
                WindowController controller(session, applications, client);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                const auto staleSerial = client.serial;
                controller.requestLock();
                QVERIFY(client.locked);
                emit client.lockApplied(staleSerial, 1, false);
                QVERIFY(session.isLocked());
                emit client.lockStateChanged(1, Client::LockState::Unlocked);
                emit client.lockStateChanged(2, Client::LockState::Locked);
                emit client.lockApplied(client.serial, 2, true);
                QVERIFY(controller.canUnlock());
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                emit client.requestFailed(client.serial, 2, QStringLiteral("Connection lost"));
                QVERIFY(session.isLocked());
                QVERIFY(!controller.canUnlock());
        }

        void windowFailure_data()
        {
                QTest::addColumn<bool>("loseWindow");
                QTest::newRow("no-window") << false;
                QTest::newRow("last-window-lost") << true;
        }

        void windowFailure()
        {
                QFETCH(bool, loseWindow);
                Authentication backend;
                SessionController session(backend);
                ApplicationCatalog catalog(directory.path());
                ApplicationController
                        applications(catalog, ApplicationController::Policy::Background);
                Client client;
                WindowController controller(session, applications, client, 20);
                QSignalSpy stops(&applications, &ApplicationController::stopRequested);
                QSignalSpy errors(&controller, &WindowController::applicationError);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                client.acknowledge();
                QVERIFY(controller.requestApplication("a"));
                const auto run = applications.applicationState("a")->runId;
                applications.reportStarted(run);
                controller.reportProcessStarted(run, 101);
                client.complete();
                if (loseWindow) {
                        emit client.applicationWindowChanged(run, Client::WindowState::Ready);
                        client.complete();
                        QVERIFY(controller.isApplicationVisible());
                        QTest::qWait(40);
                        QCOMPARE(stops.count(), 0);
                        emit client.applicationWindowChanged(run, Client::WindowState::Unavailable);
                        QVERIFY(!controller.isApplicationVisible());
                        QCOMPARE(client.calls.last().action, Client::Action::Shell);
                }
                QTRY_COMPARE(stops.count(), 1);
                QCOMPARE(errors.count(), 1);
                QCOMPARE(
                        applications.applicationState("a")->state,
                        ApplicationController::State::Stopping);
                const auto count = client.calls.size();
                emit client.applicationWindowChanged(run, Client::WindowState::Ready);
                QCOMPARE(client.calls.size(), count);
                QCOMPARE(stops.count(), 1);
                QVERIFY(!controller.isApplicationVisible());
        }

        void presentationFailures_data()
        {
                QTest::addColumn<bool>("rejected");
                QTest::newRow("activation-rejected") << true;
                QTest::newRow("late-activation-reply") << false;
        }

        void presentationFailures()
        {
                QFETCH(bool, rejected);
                Authentication backend;
                SessionController session(backend);
                ApplicationCatalog catalog(directory.path());
                ApplicationController
                        applications(catalog, ApplicationController::Policy::Background);
                Client client;
                WindowController controller(session, applications, client);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                client.acknowledge();
                QVERIFY(controller.requestApplication("a"));
                const auto run = applications.applicationState("a")->runId;
                applications.reportStarted(run);
                controller.reportProcessStarted(run, 101);
                client.complete();
                emit client.applicationWindowChanged(run, Client::WindowState::Ready);
                const auto activation = client.calls.last().serial;
                QVERIFY(!controller.isApplicationVisible());
                if (rejected)
                        client.complete(Client::Result::Rejected);
                else
                        controller.requestHome();
                QCOMPARE(client.calls.last().action, Client::Action::Shell);
                QVERIFY(!controller.isApplicationVisible());
                client.complete();
                emit client.requestFinished(activation, Client::Result::Success);
                QVERIFY(!controller.isApplicationVisible());
                if (!rejected) {
                        QVERIFY(controller.requestApplication("a"));
                        const auto beforeLock = client.calls.last().serial;
                        controller.requestLock();
                        client.acknowledge();
                        controller.requestUnlock("password");
                        backend.finish(Authentication::Result::SUCCESS);
                        client.acknowledge();
                        emit client.requestFinished(beforeLock, Client::Result::Success);
                        QVERIFY(!controller.isApplicationVisible());
                }
        }

        void applicationLifecycle_data()
        {
                QTest::addColumn<bool>("background");
                QTest::newRow("terminate") << false;
                QTest::newRow("background") << true;
        }

        void applicationLifecycle()
        {
                QFETCH(bool, background);
                Authentication backend;
                SessionController session(backend);
                ApplicationCatalog catalog(directory.path());
                ApplicationController applications(
                        catalog,
                        background ? ApplicationController::Policy::Background
                                   : ApplicationController::Policy::Terminate);
                Client client;
                WindowController controller(session, applications, client);
                QSignalSpy starts(&applications, &ApplicationController::startRequested);
                QSignalSpy stops(&applications, &ApplicationController::stopRequested);
                QSignalSpy changes(&controller, &WindowController::stateChanged);
                emit client.modeChanged(Client::Mode::Managed);
                client.beginLock(1);
                client.acknowledge();
                controller.requestUnlock("password");
                backend.finish(Authentication::Result::SUCCESS);
                client.acknowledge();
                QVERIFY(controller.requestApplication("a"));
                auto run = applications.applicationState("a")->runId;
                applications.reportStarted(run);
                controller.reportProcessStarted(run, 101);
                QCOMPARE(client.calls.size(), 1);
                QCOMPARE(client.calls.last().action, Client::Action::Register);
                QCOMPARE(client.calls.last().processId, 101);
                client.complete();
                emit client.applicationWindowChanged(run, Client::WindowState::Ready);
                QCOMPARE(client.calls.last().action, Client::Action::Activate);
                QVERIFY(!controller.isApplicationVisible());
                changes.clear();
                client.complete();
                QVERIFY(controller.isApplicationVisible());
                QVERIFY(!changes.isEmpty());
                const auto count = client.calls.size();
                QVERIFY(controller.requestApplication("a"));
                QCOMPARE(client.calls.size(), count);
                emit client.homeRequested();
                QCOMPARE(client.calls.last().action, Client::Action::Shell);
                QCOMPARE(stops.count(), background ? 0 : 1);
                QVERIFY(controller.isApplicationVisible());
                client.complete();
                QVERIFY(!controller.isApplicationVisible());
                if (!background) {
                        applications.reportFinished(run);
                        QCOMPARE(client.calls.last().action, Client::Action::Unregister);
                        client.complete();
                }
                QVERIFY(controller.requestApplication("a"));
                QCOMPARE(starts.count(), background ? 1 : 2);
                if (background) {
                        QCOMPARE(applications.applicationState("a")->runId, run);
                } else {
                        const auto next = applications.applicationState("a")->runId;
                        QVERIFY(next != run);
                        run = next;
                        applications.reportStarted(run);
                        controller.reportProcessStarted(run, 102);
                        client.complete();
                        emit client.applicationWindowChanged(run, Client::WindowState::Ready);
                }
                QCOMPARE(client.calls.last().action, Client::Action::Activate);
                QVERIFY(!controller.isApplicationVisible());
                client.complete();
                QVERIFY(controller.isApplicationVisible());
                QVERIFY(controller.requestStop("a"));
                QCOMPARE(
                        applications.applicationState("a")->state,
                        ApplicationController::State::Stopping);
                QCOMPARE(client.calls.last().action, Client::Action::Shell);
                client.complete();
                QVERIFY(!controller.isApplicationVisible());
                applications.reportFinished(run);
                QCOMPARE(client.calls.last().action, Client::Action::Unregister);
                client.complete();
                const auto finishedCount = client.calls.size();
                emit client.applicationWindowChanged(run, Client::WindowState::Ready);
                QCOMPARE(client.calls.size(), finishedCount);
        }
};

QTEST_GUILESS_MAIN(WindowControllerTest)
#include "windowControllerTest.moc"
