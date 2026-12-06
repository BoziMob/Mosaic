#include "WindowController.h"
#include "sessionController.h"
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
        quint32 setLocked(quint32 nextGeneration, bool nextLocked) override
        {
                generation = nextGeneration;
                locked = nextLocked;
                return ++serial;
        }
        void acknowledge()
        {
                emit lockStateChanged(generation, locked ? LockState::Locked : LockState::Unlocked);
                emit lockApplied(serial, generation, locked);
        }
        void beginLock(quint32 generation)
        {
                emit lockStateChanged(generation, LockState::AwaitingLockScreen);
        }
};

class WindowControllerTest : public QObject
{
        Q_OBJECT
private slots:
        void startupAndAuthentication()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                WindowController controller(session, client);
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

        void lockCancelsPendingUnlock()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                WindowController controller(session, client);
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
                WindowController controller(session, client);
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
                QVERIFY(!controller.canUnlock());
                QVERIFY(!controller.canLaunchApplications());
                QVERIFY(!session.getErrorMsg().isEmpty());
                emit client.modeChanged(Client::Mode::Desktop);
                QVERIFY(!controller.canUnlock());
        }

        void sessionLockSupersedesUnlock()
        {
                Authentication backend;
                SessionController session(backend);
                Client client;
                WindowController controller(session, client);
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
};

QTEST_GUILESS_MAIN(WindowControllerTest)
#include "windowControllerTest.moc"
