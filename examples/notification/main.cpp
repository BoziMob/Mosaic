#include <mosaic/NotificationClient.h>

#include <QCoreApplication>
#include <QDBusError>
#include <QDBusPendingCallWatcher>
#include <QDebug>

int main(int argc, char *argv[])
{
        QCoreApplication app(argc, argv);
        const auto arguments = app.arguments();
        if (arguments.size() != 2 || arguments.at(1).trimmed().isEmpty()) {
                qCritical().noquote() << "Usage:" << arguments.at(0) << "<application-id>";
                return 2;
        }

        const Mosaic::NotificationClient client(arguments.at(1));
        auto *watcher = new QDBusPendingCallWatcher(
                client.post(QStringLiteral("Inspection required"),
                            QStringLiteral("Review the latest reading."), Mosaic::Priority::Critical),
                &app);
        QObject::connect(watcher, &QDBusPendingCallWatcher::finished, &app,
                         [&app](QDBusPendingCallWatcher *watcher) {
                const QDBusPendingReply<> reply = *watcher;
                if (reply.isError()) {
                        qCritical().noquote() << "Notification rejected:" << reply.error().message();
                        app.exit(1);
                        return;
                }
                qInfo() << "Notification accepted.";
                app.quit();
        });
        return app.exec();
}
