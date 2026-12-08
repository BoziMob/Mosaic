#include "ApplicationCatalog.h"
#include "NotificationController.h"
#include "NotificationService.h"

#include <mosaic/NotificationClient.h>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusPendingReply>
#include <QDir>
#include <QFile>
#include <QProcess>
#include <QScopeGuard>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest>

#include <grp.h>
#include <pwd.h>
#include <unistd.h>

class NotificationServiceTest : public QObject
{
        Q_OBJECT

private:
        QTemporaryDir busDirectory{QStringLiteral("/tmp/mosaic-bus-XXXXXX")};

private slots:
        void postsViaBus_data()
        {
                QTest::addColumn<bool>("authorized");
                QTest::newRow("permitted") << true;
                QTest::newRow("denied") << false;
        }

        void postsViaBus()
        {
                QFETCH(bool, authorized);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                QVERIFY(QDir(directory.path()).mkdir("example"));
                QFile metadata(directory.filePath("example/info.json"));
                QVERIFY(metadata.open(QIODevice::WriteOnly));
                const QByteArray source = R"({
                        "id":"example", "name":{"en":"Example"}, "version":"1",
                        "applications":[{"id":"example","runtime":"native","code":"/bin/sh",
                                         "runtimeParameters":{"arguments":[]}}]
                })";
                QCOMPARE(metadata.write(source), source.size());
                metadata.close();
                ApplicationCatalog catalog(directory.path());
                QVERIFY(catalog.findById("example"));

                QFile policy(QStringLiteral(NOTIFICATION_POLICY_PATH));
                QVERIFY(policy.open(QIODevice::ReadOnly));
                QByteArray rules = policy.readAll();
                const auto *user = getpwuid(geteuid());
                QVERIFY(user);
                rules.replace("user=\"mosaic\"", QByteArray("user=\"") + user->pw_name + "\"");
                const auto *group = getgrgid(getegid());
                QVERIFY(group);
                if (authorized)
                        rules.replace("group=\"mosaic-notifications\"",
                                      QByteArray("group=\"") + group->gr_name + "\"");
                QVERIFY(busDirectory.isValid());
                const QString busAddress = QStringLiteral("unix:path=")
                        + busDirectory.filePath(QStringLiteral("system-bus.sock"));
                rules.replace("<busconfig>", R"(<busconfig>
                        <type>session</type>
                        <listen>unix:tmpdir=/tmp</listen>
                        <auth>EXTERNAL</auth>
                        <policy context="default">
                          <allow send_destination="*"/>
                          <allow receive_sender="*"/>
                        </policy>
                )");
                rules.replace("unix:tmpdir=/tmp", busAddress.toUtf8());
                QFile config(directory.filePath("bus.conf"));
                QVERIFY(config.open(QIODevice::WriteOnly));
                QCOMPARE(config.write(rules), rules.size());
                config.close();

                const bool hadBusAddress = qEnvironmentVariableIsSet("DBUS_SYSTEM_BUS_ADDRESS");
                const QByteArray previousBusAddress = qgetenv("DBUS_SYSTEM_BUS_ADDRESS");
                qputenv("DBUS_SYSTEM_BUS_ADDRESS", busAddress.toUtf8());
                const auto restoreBusAddress = qScopeGuard([&] {
                        if (hadBusAddress)
                                qputenv("DBUS_SYSTEM_BUS_ADDRESS", previousBusAddress);
                        else
                                qunsetenv("DBUS_SYSTEM_BUS_ADDRESS");
                });

                NotificationController notifications;
                NotificationService service(catalog, notifications);

                QProcess daemon;
                daemon.start(QStringLiteral(DBUS_DAEMON_EXECUTABLE),
                             {"--nofork", "--print-address=1", "--config-file=" + config.fileName()});
                QVERIFY(daemon.waitForStarted());
                const auto stopDaemon = qScopeGuard([&] {
                        daemon.terminate();
                        if (!daemon.waitForFinished()) {
                                daemon.kill();
                                daemon.waitForFinished();
                        }
                });
                QTRY_VERIFY_WITH_TIMEOUT(daemon.canReadLine() || daemon.state() == QProcess::NotRunning,
                                         3000);
                auto address = QString::fromUtf8(daemon.readLine().trimmed());
                QVERIFY2(!address.isEmpty(), daemon.readAllStandardError().constData());
                auto client = QDBusConnection::connectToBus(address, "notification-client");
                const auto disconnect = qScopeGuard([] {
                        QDBusConnection::disconnectFromBus("notification-client");
                });
                QVERIFY(client.isConnected());
                QTRY_VERIFY_WITH_TIMEOUT(
                        client.interface()->isServiceRegistered(QStringLiteral("org.mosaic.Notifications")).value(),
                        5000);
                Mosaic::NotificationClient proxy("example", client);
                const auto errorName = [](const QDBusPendingReply<> &reply) {
                        if (!QTest::qWaitFor([&] { return reply.isFinished(); }, 1500))
                                return QStringLiteral("D-Bus call timed out");
                        return reply.error().name();
                };

                auto message = QDBusMessage::createMethodCall(
                        "org.mosaic.Notifications", "/org/mosaic/Notifications",
                        "org.mosaic.Notifications1", "PostNotification");
                const auto post = [&](const QString &appId, const QString &title,
                                      const QString &description, const QString &priority) {
                        message.setArguments({appId, title, description, priority});
                        return errorName(client.asyncCall(message, 1000));
                };

                if (!authorized) {
                        const QString denied = QStringLiteral("org.freedesktop.DBus.Error.AccessDenied");
                        QCOMPARE(errorName(proxy.post("Title", "Description", Mosaic::Priority::Critical)),
                                 denied);
                        const auto owner = client.interface()->serviceOwner("org.mosaic.Notifications");
                        QVERIFY(owner.isValid());
                        message = QDBusMessage::createMethodCall(
                                owner.value(), "/org/mosaic/Notifications",
                                "org.mosaic.Notifications1", "PostNotification");
                        QCOMPARE(post("example", "Title", "Description", "critical"), denied);
                        QVERIFY(!notifications.current());
                        return;
                }

                const QString invalid = QStringLiteral("org.freedesktop.DBus.Error.InvalidArgs");
                QCOMPARE(post("missing", "Title", "Description", "critical"), invalid);
                QCOMPARE(post("example", "   ", "Description", "critical"), invalid);
                QCOMPARE(post("example", QString(81, 'x'), "Description", "critical"), invalid);
                QCOMPARE(post("example", "Title", QString(241, 'x'), "critical"), invalid);
                QCOMPARE(post("example", "Title\n", "Description", "critical"), invalid);
                QCOMPARE(post("example", "Title", "Description", "Critical"), invalid);
                QVERIFY(!notifications.current());

                notifications.setLocked(false);
                QCOMPARE(errorName(proxy.post("Title", "Description", Mosaic::Priority::Normal)), QString());
                QVERIFY(notifications.current());
                QCOMPARE(notifications.current()->appId, QStringLiteral("example"));
                QCOMPARE(notifications.current()->title, QStringLiteral("Title"));
                QCOMPARE(notifications.current()->priority, NotificationController::Priority::Normal);

                daemon.terminate();
                QVERIFY(daemon.waitForFinished());
                QTRY_VERIFY(!client.isConnected());
                QDBusConnection::disconnectFromBus("notification-client");
                daemon.start();
                QVERIFY(daemon.waitForStarted());
                QTRY_VERIFY_WITH_TIMEOUT(daemon.canReadLine() || daemon.state() == QProcess::NotRunning,
                                         3000);
                address = QString::fromUtf8(daemon.readLine().trimmed());
                QVERIFY2(!address.isEmpty(), daemon.readAllStandardError().constData());
                client = QDBusConnection::connectToBus(address, "notification-client");
                QVERIFY(client.isConnected());
                QTRY_VERIFY_WITH_TIMEOUT(
                        client.interface()->isServiceRegistered(QStringLiteral("org.mosaic.Notifications")).value(),
                        5000);
                proxy = Mosaic::NotificationClient("example", client);
                QCOMPARE(errorName(proxy.post("Recovered", "After restart", Mosaic::Priority::Critical)),
                         QString());
                QCOMPARE(notifications.current()->title, QStringLiteral("Recovered"));
                notifications.close();
                QCOMPARE(notifications.current()->title, QStringLiteral("Title"));
                notifications.close();

                for (int i = 0; i < 17; ++i)
                        QCOMPARE(errorName(proxy.post("Title", "Two\nlines", Mosaic::Priority::Critical)),
                                 QString());
                QVERIFY(notifications.current());
                QCOMPARE(notifications.current()->description, QStringLiteral("Two\nlines"));
                QCOMPARE(notifications.current()->priority, NotificationController::Priority::Critical);
                QCOMPARE(errorName(proxy.post("Extra", "Blocked", Mosaic::Priority::Critical)),
                         QStringLiteral("org.mosaic.Notifications1.QueueFull"));
        }
};

QTEST_GUILESS_MAIN(NotificationServiceTest)
#include "notificationServiceTest.moc"
