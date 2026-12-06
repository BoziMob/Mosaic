#include "sessionController.h"
#include <QtTest>

class FakeBackend : public AuthenticationBackend
{
public:
        quint64 id = 0;
        int calls = 0;
        QString input;
        void authenticate(quint64 request, QString password) override
        {
                id = request;
                input = password;
                ++calls;
        }
        void finish(quint64 request, Result result)
        {
                emit authenticationFinished(request, result);
        }
};

class SessionTest : public QObject
{
        Q_OBJECT
private slots:
        void unlockConfirmation()
        {
                FakeBackend backend;
                SessionController session(backend);
                session.setUnlockConfirmationRequired(true);
                session.requestUnlock("password");
                backend.finish(backend.id, AuthenticationBackend::Result::SUCCESS);
                QCOMPARE(session.state(), SessionController::State::UNLOCKING);
                QVERIFY(session.isLocked());
                session.confirmUnlock();
                QVERIFY(!session.isLocked());
                session.lock();
                session.confirmUnlock();
                QVERIFY(session.isLocked());
        }

        void transitions()
        {
                FakeBackend backend;
                SessionController session(backend);
                QVERIFY(session.isLocked());
                session.requestUnlock("");
                QCOMPARE(backend.calls, 0);
                QVERIFY(!session.getErrorMsg().isEmpty());
                session.requestUnlock("wrong");
                QCOMPARE(session.state(), SessionController::State::AUTHENTICATING);
                session.requestUnlock("duplicate");
                QCOMPARE(backend.calls, 1);
                backend.finish(backend.id, AuthenticationBackend::Result::REJECTED);
                QCOMPARE(session.state(), SessionController::State::LOCKED);
                QCOMPARE(session.getErrorMsg(), QString("Authentication rejected"));
                session.requestUnlock("password");
                const auto stale = backend.id;
                session.lock();
                session.requestUnlock("new password");
                backend.finish(stale, AuthenticationBackend::Result::SUCCESS);
                QCOMPARE(session.state(), SessionController::State::AUTHENTICATING);
                backend.finish(backend.id, AuthenticationBackend::Result::BACKENDFAILURE);
                QCOMPARE(session.getErrorMsg(), QString("Authentication unavailable"));
                session.requestUnlock("password");
                backend.finish(backend.id, AuthenticationBackend::Result::SUCCESS);
                QVERIFY(!session.isLocked());
                QVERIFY(session.getErrorMsg().isEmpty());
        }
};
QTEST_GUILESS_MAIN(SessionTest)
#include "sessionTest.moc"
