#include "ShellWindow.h"
#include "sessionController.h"
#include <QLineEdit>
#include <QLabel>
#include <QStackedWidget>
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
        void finish(quint64 request, Result result) { emit authenticationFinished(request, result); }
};

class SessionTest : public QObject
{
        Q_OBJECT
private slots:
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
        void submission()
        {
                FakeBackend backend;
                SessionController session(backend);
                ShellWindow window(session);
                window.show();
                auto *field = window.findChild<QLineEdit *>("password");
                QCOMPARE(field->echoMode(), QLineEdit::Password);
                QTest::keyClick(field, Qt::Key_Return);
                QCOMPARE(backend.calls, 0);
                window.resize(480, 640);
                field->setText("secret");
                QTest::keyClick(field, Qt::Key_Return);
                QCOMPARE(backend.input, QString("secret"));
                QVERIFY(field->text().isEmpty());
                QVERIFY(!field->isEnabled());
                backend.finish(backend.id, AuthenticationBackend::Result::REJECTED);
                QVERIFY(field->isEnabled());
                QTRY_VERIFY(field->hasFocus());
                QCOMPARE(window.findChild<QLabel *>("authenticationError")->text(), QString("Authentication rejected"));
                backend.finish(backend.id, AuthenticationBackend::Result::SUCCESS);
                QVERIFY(session.isLocked());
                field->setText("correct");
                QTest::keyClick(field, Qt::Key_Return);
                backend.finish(backend.id, AuthenticationBackend::Result::SUCCESS);
                QCOMPARE(window.findChild<QStackedWidget *>()->currentIndex(), 1);
                session.lock();
                QCOMPARE(window.findChild<QStackedWidget *>()->currentIndex(), 0);
                QVERIFY(field->text().isEmpty());
                QTRY_VERIFY(field->hasFocus());
        }
};
QTEST_MAIN(SessionTest)
#include "sessionTest.moc"
