#include "TopBar.h"

#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QTime>
#include <QtTest>

class TopBarTest : public QObject
{
        Q_OBJECT

private slots:
        void wifiPresentation()
        {
                TopBar bar;
                auto *wifi = bar.findChild<QLabel *>("topBarWifi");
                QVERIFY(wifi);
                const auto disconnected = wifi->pixmap().toImage();
                QVERIFY(!disconnected.isNull());
                QCOMPARE(wifi->accessibleName(), QString("Wi-Fi disconnected or unavailable"));
                bar.setWifiConnected(true);
                QCOMPARE(wifi->accessibleName(), QString("Wi-Fi connected"));
                QVERIFY(wifi->pixmap().toImage() != disconnected);
                bar.setWifiConnected(false);
                QCOMPARE(wifi->pixmap().toImage(), disconnected);
        }

        void presentationAndActions_data()
        {
                QTest::addColumn<bool>("touch");
                QTest::newRow("mouse") << false;
                QTest::newRow("touch") << true;
        }

        void presentationAndActions()
        {
                QFETCH(bool, touch);
                TopBar bar;
                QVERIFY(!bar.isVisible());
                auto *clock = bar.findChild<QLabel *>("topBarClock");
                auto *logout = bar.findChild<QPushButton *>("topBarLogoutButton");
                auto *close = bar.findChild<QPushButton *>("topBarCloseButton");
                QVERIFY(clock && logout && close);
                QSignalSpy logouts(&bar, &TopBar::logoutRequested);
                QSignalSpy homes(&bar, &TopBar::homeRequested);
                bar.show();
                QVERIFY(QTest::qWaitForWindowExposed(&bar));
                QTRY_COMPARE(clock->text(), QTime::currentTime().toString("hh:mm"));
                QCOMPARE(bar.height(), 48);
                QVERIFY(logout->isVisible());
                QVERIFY(!close->isVisible());
                bar.setApplicationVisible(true);
                QCoreApplication::processEvents();
                QVERIFY(close->isVisible());
                for (auto *button : {close, logout}) {
                        QVERIFY(button->height() >= 44);
                        QVERIFY(bar.rect().contains(button->geometry()));
                        if (touch) {
                                auto *device = QTest::createTouchDevice();
                                QTest::touchEvent(button, device).press(0, button->rect().center());
                                QTest::touchEvent(button, device).release(0, button->rect().center());
                        } else {
                                QTest::mouseClick(button, Qt::LeftButton);
                        }
                }
                QCOMPARE(homes.count(), 1);
                QCOMPARE(logouts.count(), 1);
                bar.setApplicationVisible(false);
                QVERIFY(!close->isVisible());
        }

        void clickingTheBarPreservesKeyboardFocus()
        {
                TopBar bar;
                bar.show();
                QVERIFY(QTest::qWaitForWindowExposed(&bar));
                QWidget application;
                QLineEdit input(&application);
                application.show();
                QVERIFY(QTest::qWaitForWindowActive(&application));
                input.setFocus();
                QVERIFY(input.hasFocus());
                auto *logout = bar.findChild<QPushButton *>("topBarLogoutButton");
                QTest::mouseClick(logout, Qt::LeftButton);
                QVERIFY(input.hasFocus());
        }
};

QTEST_MAIN(TopBarTest)
#include "topBarTest.moc"
