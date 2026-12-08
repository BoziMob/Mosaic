#include "NotificationCard.h"

#include <QPushButton>
#include <QtTest>

class NotificationCardTest : public QObject
{
        Q_OBJECT

private slots:
        void mousePressFromPreviousAlertDoesNotActivateReplacement()
        {
                NotificationCard card;
                card.setContent("Same title", "Same description", true);
                card.resize(360, 220);
                card.show();
                auto *close = card.findChild<QPushButton *>("notificationCloseButton");
                QVERIFY(close);
                auto *handleButton = card.findChild<QPushButton *>("notificationHandleButton");
                QVERIFY(handleButton);
                QSignalSpy closed(&card, &NotificationCard::closeRequested);
                QSignalSpy handled(&card, &NotificationCard::handleRequested);

                QTest::mousePress(close, Qt::LeftButton);
                card.setContent("Same title", "Same description", true);
                QTest::mouseRelease(close, Qt::LeftButton);
                QCOMPARE(closed.count(), 0);

                QTest::mousePress(handleButton, Qt::LeftButton);
                card.setContent("Same title", "Same description", true);
                QTest::mouseRelease(handleButton, Qt::LeftButton);
                QCOMPARE(handled.count(), 0);

                QTest::mouseClick(close, Qt::LeftButton);
                QTest::mouseClick(handleButton, Qt::LeftButton);
                QCOMPARE(closed.count(), 1);
                QCOMPARE(handled.count(), 1);
        }

        void mouseDragOutAndBackDoesNotRearmOldAction()
        {
                NotificationCard card;
                card.setContent("Repeated", "Repeated", true);
                card.resize(360, 220);
                card.show();
                auto *close = card.findChild<QPushButton *>("notificationCloseButton");
                QVERIFY(close);
                QSignalSpy closed(&card, &NotificationCard::closeRequested);
                const QPoint inside = close->rect().center();

                QTest::mousePress(close, Qt::LeftButton, Qt::NoModifier, inside);
                QVERIFY(close->isDown());
                QTest::mouseMove(close, QPoint(-10, -10));
                QVERIFY(!close->isDown());
                card.setContent("Repeated", "Repeated", true);
                QTest::mouseMove(close, inside);
                QTest::mouseRelease(close, Qt::LeftButton, Qt::NoModifier, inside);
                QCOMPARE(closed.count(), 0);
        }

        void keyboardPressFromPreviousAlertDoesNotActivateReplacement()
        {
                NotificationCard card;
                card.setContent("Same title", "Same description", true);
                card.resize(360, 220);
                card.show();
                auto *close = card.findChild<QPushButton *>("notificationCloseButton");
                QVERIFY(close);
                QSignalSpy closed(&card, &NotificationCard::closeRequested);
                close->setFocus();

                QTest::keyPress(close, Qt::Key_Space);
                card.setContent("Same title", "Same description", true);
                QTest::keyRelease(close, Qt::Key_Space);
                QCOMPARE(closed.count(), 0);

                QTest::keyClick(close, Qt::Key_Space);
                QCOMPARE(closed.count(), 1);
        }
};

QTEST_MAIN(NotificationCardTest)
#include "notificationCardTest.moc"
