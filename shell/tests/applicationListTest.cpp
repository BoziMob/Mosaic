#include "ApplicationListWidget.h"

#include <QListView>
#include <QScrollBar>
#include <QScroller>
#include <QStandardItemModel>
#include <QtTest>

class ApplicationListTest : public QObject
{
        Q_OBJECT

        static void populate(QStandardItemModel &model, int rows)
        {
                model.setItemRoleNames({{Qt::UserRole, "id"}});
                for (int row = 0; row < rows; ++row) {
                        auto *item = new QStandardItem("Same display name");
                        item->setData(QString("app-%1").arg(row), Qt::UserRole);
                        model.appendRow(item);
                }
        }

private slots:
        void activation_data()
        {
                QTest::addColumn<bool>("touch");
                QTest::newRow("mouse") << false;
                QTest::newRow("touch") << true;
        }

        void activation()
        {
                QFETCH(bool, touch);
                QStandardItemModel model;
                populate(model, 2);
                ApplicationListWidget widget(model);
                widget.resize(480, 272);
                widget.show();
                QVERIFY(QTest::qWaitForWindowActive(&widget));
                auto *list = widget.findChild<QListView *>();
                QSignalSpy requests(&widget, &ApplicationListWidget::applicationRequested);
                const QPoint position = list->visualRect(model.index(1, 0)).center();
                if (touch) {
                        auto *device = QTest::createTouchDevice();
                        QTest::touchEvent(list->viewport(), device).press(0, position);
                        QTest::touchEvent(list->viewport(), device).release(0, position);
                } else {
                        QTest::mouseClick(list->viewport(), Qt::LeftButton, Qt::NoModifier, position);
                }
                QTRY_COMPARE(requests.count(), 1);
                QCOMPARE(requests.first().first().toString(), QString("app-1"));
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 2);
                QTest::mouseClick(
                        list->viewport(),
                        Qt::LeftButton,
                        Qt::NoModifier,
                        list->viewport()->rect().bottomLeft() + QPoint(5, -5));
                QCOMPARE(requests.count(), 2);
        }

        void swipeScrollsWithoutLaunching()
        {
                QStandardItemModel model;
                populate(model, 30);
                ApplicationListWidget widget(model);
                widget.resize(320, 200);
                widget.show();
                QVERIFY(QTest::qWaitForWindowActive(&widget));
                auto *list = widget.findChild<QListView *>();
                QSignalSpy requests(&widget, &ApplicationListWidget::applicationRequested);
                auto *device = QTest::createTouchDevice();
                QTest::touchEvent(list->viewport(), device).press(0, QPoint(100, 150));
                QTest::qWait(50);
                QTest::touchEvent(list->viewport(), device).move(0, QPoint(100, 100));
                QTest::qWait(50);
                QTest::touchEvent(list->viewport(), device).move(0, QPoint(100, 50));
                QTest::touchEvent(list->viewport(), device).release(0, QPoint(100, 30));
                QTRY_VERIFY(list->verticalScrollBar()->value() > 0);
                QCOMPARE(requests.count(), 0);
                QScroller::scroller(list->viewport())->stop();
                QTest::mouseClick(list->viewport(), Qt::LeftButton, Qt::NoModifier, QPoint(100, 50));
                QCOMPARE(requests.count(), 1);
        }
};

QTEST_MAIN(ApplicationListTest)
#include "applicationListTest.moc"
