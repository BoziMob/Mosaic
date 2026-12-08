#include "NotificationController.h"
#include "ShellWindow.h"

#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QStandardItemModel>
#include <QTextEdit>
#include <QtTest>

class LockNotificationTest : public QObject
{
        Q_OBJECT

private slots:
        void handleWaitsForLogin_data()
        {
                QTest::addColumn<QSize>("size");
                QTest::addColumn<QString>("input");
                for (const QSize size : {QSize(480, 272), QSize(272, 480), QSize(640, 480)}) {
                        for (const QString &input : {QString(), QStringLiteral("partial")})
                                QTest::addRow("%dx%d-%s", size.width(), size.height(),
                                              input.isEmpty() ? "empty" : "typing") << size << input;
                }
        }

        void handleWaitsForLogin()
        {
                QFETCH(QSize, size);
                QFETCH(QString, input);
                QStandardItemModel model;
                ShellWindow window(model);
                NotificationController alerts;
                connect(&alerts, &NotificationController::currentChanged, &window, [&] {
                        if (const auto alert = alerts.current())
                                window.showNotification(alert->title, alert->description, true);
                        else
                                window.clearNotification();
                });
                connect(&window, &ShellWindow::notificationHandleRequested,
                        &alerts, &NotificationController::handle);
                connect(&alerts, &NotificationController::passwordFocusRequested,
                        &window, &ShellWindow::focusPassword);
                QSignalSpy unlock(&window, &ShellWindow::unlockRequested);
                QSignalSpy launches(&alerts, &NotificationController::applicationRequested);
                window.resize(size);
                window.show();
                QVERIFY(QTest::qWaitForWindowActive(&window));
                auto *password = window.findChild<QLineEdit *>("password");
                auto *error = window.findChild<QLabel *>("authenticationError");
                auto *card = window.findChild<QWidget *>("notificationCard");
                auto *handle = window.findChild<QPushButton *>("notificationHandleButton");
                auto *close = window.findChild<QPushButton *>("notificationCloseButton");
                QVERIFY(password && error && card && handle && close);
                const auto style = password->styleSheet();
                const auto hint = password->sizeHint();
                QTest::keyClicks(password, input);
                window.setErrorMessage("Authentication rejected");
                QVERIFY(alerts.post({"chosen", "Alarm", QString(2000, 'x'),
                                     NotificationController::Priority::Critical}));
                window.setLocked(true);
                const auto bounds = [&](QWidget *widget) {
                        return QRect(widget->mapTo(&window, QPoint()), widget->size());
                };
                for (const QSize output : {size, size.transposed(), size}) {
                        window.resize(output);
                        QCoreApplication::processEvents();
                        QCOMPARE(window.size(), output);
                        QVERIFY(card->isVisible());
                        for (QWidget *widget : QList<QWidget *>{password, error, card})
                                QVERIFY(window.rect().contains(bounds(widget)));
                        QVERIFY(!bounds(card).intersects(bounds(password)));
                        QVERIFY(!bounds(card).intersects(bounds(error)));
                        QVERIFY(bounds(card).contains(bounds(handle)));
                        QVERIFY(bounds(card).contains(bounds(close)));
                        QVERIFY(card->findChild<QTextEdit *>()->viewport()->height() > 0);
                        if (output.width() > output.height())
                                QVERIFY(bounds(password).right() < bounds(card).left());
                        else
                                QVERIFY(bounds(error).bottom() < bounds(card).top());
                }
                QCOMPARE(password->styleSheet(), style);
                QCOMPARE(password->sizeHint(), hint);
                QCOMPARE(password->placeholderText(), QStringLiteral("****"));
                QCOMPARE(password->echoMode(), QLineEdit::Password);
                QTest::mouseClick(handle, Qt::LeftButton);
                QVERIFY(!card->isVisible());
                QCOMPARE(password->text(), input);
                QVERIFY(password->hasFocus());
                QVERIFY(unlock.isEmpty());
                QVERIFY(launches.isEmpty());
        }
};

QTEST_MAIN(LockNotificationTest)
#include "lockNotificationTest.moc"
