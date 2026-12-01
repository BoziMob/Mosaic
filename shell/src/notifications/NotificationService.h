#pragma once

#include <QDBusContext>
#include <QObject>

class ApplicationCatalog;
class NotificationController;
class QDBusConnection;

class NotificationService : public QObject, protected QDBusContext
{
        Q_OBJECT
        Q_CLASSINFO("D-Bus Interface", "org.mosaic.Notifications1")

public:
        NotificationService(const ApplicationCatalog &catalog, NotificationController &notifications);

        [[nodiscard]] bool registerOnBus(QDBusConnection bus);

public slots:
        Q_SCRIPTABLE void PostNotification(const QString &appId, const QString &title,
                                           const QString &description, const QString &priority);

private:
        const ApplicationCatalog &catalog;
        NotificationController &notifications;
};
