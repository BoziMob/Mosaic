#include "ShellWindow.h"
#include <QLabel>
#include <QLineEdit>
#include <QStackedWidget>
#include <QtTest>

class ShellWindowTest : public QObject
{
        Q_OBJECT
private slots:
        void submission()
        {
                ShellWindow window;
                QSignalSpy requests(&window, &ShellWindow::unlockRequested);
                window.show();
                auto *field = window.findChild<QLineEdit *>("password");
                auto *pages = window.findChild<QStackedWidget *>();
                QCOMPARE(field->echoMode(), QLineEdit::Password);
                QCOMPARE(pages->currentIndex(), 0);

                QTest::keyClick(field, Qt::Key_Return);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString());

                window.resize(480, 640);
                field->setText("secret");
                QTest::keyClick(field, Qt::Key_Return);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString("secret"));
                QVERIFY(field->text().isEmpty());

                window.setUnlockEnabled(false);
                QVERIFY(!field->isEnabled());
                QCOMPARE(pages->currentIndex(), 0);
                window.setErrorMessage("Authentication rejected");
                window.setUnlockEnabled(true);
                QVERIFY(field->isEnabled());
                QTRY_VERIFY(field->hasFocus());
                QCOMPARE(
                        window.findChild<QLabel *>("authenticationError")->text(),
                        QString("Authentication rejected"));

                window.setErrorMessage("");
                window.setLocked(false);
                QCOMPARE(pages->currentIndex(), 1);
                QVERIFY(window.findChild<QLabel *>("authenticationError")->text().isEmpty());
                field->setText("discard");
                window.setLocked(true);
                QCOMPARE(pages->currentIndex(), 0);
                QVERIFY(field->text().isEmpty());
                QTRY_VERIFY(field->hasFocus());
        }
};
QTEST_MAIN(ShellWindowTest)
#include "shellWindowTest.moc"
