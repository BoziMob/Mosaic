#include "ShellWindow.h"
#include "ApplicationListWidget.h"
#include "LauncherPage.h"
#include <QLabel>
#include <QLineEdit>
#include <QListView>
#include <QStackedWidget>
#include <QStringListModel>
#include <QtTest>

class ShellWindowTest : public QObject
{
        Q_OBJECT
private slots:
        void submission()
        {
                QStringListModel applications;
                ShellWindow window(applications);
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

        void applicationList()
        {
                QStringListModel applications({"First application", "Second application"});
                ShellWindow window(applications);
                window.show();
                auto *pages = window.findChild<QStackedWidget *>();
                auto *launcher = window.findChild<LauncherPage *>();
                QVERIFY(pages);
                QVERIFY(launcher);
                auto *widget = launcher->findChild<ApplicationListWidget *>();
                QVERIFY(widget);
                auto *list = widget->findChild<QListView *>("applicationList");
                auto *empty = widget->findChild<QLabel *>("applicationListEmptyState");
                QVERIFY(list);
                QVERIFY(empty);
                QVERIFY(!launcher->isVisible());

                window.setLocked(false);
                QCOMPARE(pages->currentWidget(), launcher);
                QVERIFY(list->isVisible());
                QVERIFY(!empty->isVisible());
                QCOMPARE(list->model(), &applications);
                QVERIFY(!applications.parent());
                QCOMPARE(list->model()->rowCount(), 2);
                QCOMPARE(
                        list->model()->data(list->model()->index(0, 0)).toString(),
                        QString("First application"));
                QCOMPARE(list->editTriggers(), QAbstractItemView::NoEditTriggers);
                QTRY_VERIFY(list->hasFocus());

                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Return);
                QTest::keyClick(list, Qt::Key_F2);
                QCOMPARE(
                        applications.stringList(),
                        QStringList({"First application", "Second application"}));
                QCOMPARE(pages->currentWidget(), launcher);

                window.setLocked(true);
                QVERIFY(!launcher->isVisible());
                QTRY_VERIFY(window.findChild<QLineEdit *>("password")->hasFocus());
                window.setLocked(false);
                QVERIFY(list->isVisible());
                QTRY_VERIFY(list->hasFocus());
        }

        void emptyApplicationList()
        {
                QStringListModel applications;
                ShellWindow window(applications);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                auto *empty = window.findChild<QLabel *>("applicationListEmptyState");
                QVERIFY(list);
                QVERIFY(empty);
                QVERIFY(!list->isVisible());
                QVERIFY(empty->isVisible());
                QCOMPARE(empty->text(), QString("No applications installed"));

                applications.setStringList({"Installed application"});
                QVERIFY(list->isVisible());
                QVERIFY(!empty->isVisible());
                applications.setStringList({});
                QVERIFY(!list->isVisible());
                QVERIFY(empty->isVisible());
        }
};
QTEST_MAIN(ShellWindowTest)
#include "shellWindowTest.moc"
