#include "NotificationController.h"

#include <QSignalSpy>
#include <QtTest>

using Priority = NotificationController::Priority;

namespace {
NotificationController::Alert alert(const QString &id, const Priority priority)
{
        return {id, QStringLiteral("Title"), QStringLiteral("Description"), priority};
}
}

class NotificationControllerTest : public QObject
{
        Q_OBJECT

private slots:
        void criticalPreemptsAndRestoresAlerts()
        {
                NotificationController controller;
                QSignalSpy requested(&controller, &NotificationController::applicationRequested);
                controller.setLocked(false);
                QVERIFY(controller.post(alert("normal-first", Priority::Normal)));
                QVERIFY(controller.post(alert("normal-second", Priority::Normal)));
                QCOMPARE(controller.current()->appId, QStringLiteral("normal-first"));
                QVERIFY(controller.post(alert("critical-first", Priority::Critical)));
                QCOMPARE(controller.current()->appId, QStringLiteral("critical-first"));
                QVERIFY(controller.post(alert("critical-second", Priority::Critical)));
                QCOMPARE(controller.current()->appId, QStringLiteral("critical-second"));
                controller.close();
                QCOMPARE(controller.current()->appId, QStringLiteral("critical-first"));
                controller.close();
                QCOMPARE(controller.current()->appId, QStringLiteral("normal-first"));
                controller.close();
                QCOMPARE(controller.current()->appId, QStringLiteral("normal-second"));
                QVERIFY(requested.isEmpty());
                controller.handle();
                QCOMPARE(requested.count(), 1);
                QCOMPARE(requested.takeFirst().constFirst().toString(), QStringLiteral("normal-second"));
                QVERIFY(!controller.current());
        }

        void remembersExactAlertWhileLocked()
        {
                NotificationController controller;
                QSignalSpy authentication(&controller, &NotificationController::passwordFocusRequested);
                QSignalSpy requested(&controller, &NotificationController::applicationRequested);
                QVERIFY(controller.post(alert("normal", Priority::Normal)));
                QVERIFY(!controller.current());
                QVERIFY(controller.post(alert("chosen", Priority::Critical)));
                controller.handle();
                QCOMPARE(authentication.count(), 1);
                QVERIFY(!controller.current());
                QVERIFY(controller.post(alert("newer", Priority::Critical)));
                controller.setLocked(true);
                QVERIFY(requested.isEmpty());
                QCOMPARE(controller.current()->appId, QStringLiteral("newer"));
                controller.setLocked(false);
                QCOMPARE(requested.count(), 1);
                QCOMPARE(requested.takeFirst().constFirst().toString(), QStringLiteral("chosen"));
                QCOMPARE(controller.current()->appId, QStringLiteral("newer"));
                controller.close();
                QCOMPARE(controller.current()->appId, QStringLiteral("normal"));
        }

        void latestHandledApplicationSurvivesClosingAnotherAlert()
        {
                NotificationController controller;
                QSignalSpy requested(&controller, &NotificationController::applicationRequested);
                QVERIFY(controller.post(alert("third", Priority::Critical)));
                QVERIFY(controller.post(alert("second", Priority::Critical)));
                QVERIFY(controller.post(alert("first", Priority::Critical)));
                controller.handle();
                QCOMPARE(controller.current()->appId, QStringLiteral("second"));
                controller.handle();
                QCOMPARE(controller.current()->appId, QStringLiteral("third"));
                controller.close();
                QVERIFY(!controller.current());
                QVERIFY(requested.isEmpty());
                controller.setLocked(false);
                controller.setLocked(true);
                controller.setLocked(false);
                QCOMPARE(requested.count(), 1);
                QCOMPARE(requested.first().first().toString(), QStringLiteral("second"));
        }

        void queuesAreBoundedIndependently()
        {
                NotificationController controller;
                for (int i = 0; i < 17; ++i)
                        QVERIFY(controller.post(alert("normal", Priority::Normal)));
                QVERIFY(!controller.post(alert("extra", Priority::Normal)));
                for (int i = 0; i < 17; ++i)
                        QVERIFY(controller.post(alert("critical", Priority::Critical)));
                QVERIFY(!controller.post(alert("extra", Priority::Critical)));
                QCOMPARE(controller.current()->appId, QStringLiteral("critical"));
                controller.close();
                QVERIFY(controller.post(alert("next", Priority::Critical)));
                QCOMPARE(controller.current()->appId, QStringLiteral("next"));
        }
};

QTEST_GUILESS_MAIN(NotificationControllerTest)
#include "notificationControllerTest.moc"
