#pragma once

#include <QDBusContext>
#include <QDBusConnection>
#include <QObject>
#include <QTimer>

class ApplicationCatalog;
class NotificationController;

class NotificationService : public QObject, protected QDBusContext
{
        Q_OBJECT
        Q_CLASSINFO("D-Bus Interface", "org.mosaic.Notifications1")

public:
        NotificationService(const ApplicationCatalog &catalog, NotificationController &notifications);
        ~NotificationService() override;

public slots:
        Q_SCRIPTABLE void PostNotification(const QString &appId, const QString &title,
                                           const QString &description, const QString &priority);

private slots:
        void handleDisconnection();

private:
        void attemptRegistration();
        [[nodiscard]] bool registerOnBus(QDBusConnection &bus);

        const ApplicationCatalog &catalog;
        NotificationController &notifications;
        QTimer registrationRetryTimer;
        int registrationRetryDelayMs = 250;
};
