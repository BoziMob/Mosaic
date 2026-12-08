#include "NotificationService.h"

#include "ApplicationCatalog.h"
#include "NotificationController.h"
#include <QDBusConnection>

#include <algorithm>

namespace {
constexpr auto serviceName = "org.mosaic.Notifications";
constexpr auto objectPath = "/org/mosaic/Notifications";
constexpr auto connectionName = "mosaic-notification-service";
constexpr int maximumRetryDelayMs = 8000;

bool validText(const QString &text, const qsizetype limit, const bool multiline = false)
{
        return text.size() <= 2 * limit && !text.trimmed().isEmpty()
               && text.toUcs4().size() <= limit
               && std::none_of(text.cbegin(), text.cend(), [multiline](const QChar character) {
                       if (!multiline && (character.category() == QChar::Separator_Line
                                          || character.category() == QChar::Separator_Paragraph))
                               return true;
                       return character.category() == QChar::Other_Control
                              && !(multiline && character == u'\n');
               });
}
}

NotificationService::NotificationService(
        const ApplicationCatalog &catalog, NotificationController &notifications)
        : catalog(catalog), notifications(notifications)
{
        registrationRetryTimer.setSingleShot(true);
        connect(&registrationRetryTimer, &QTimer::timeout, this, &NotificationService::attemptRegistration);
        attemptRegistration();
}

NotificationService::~NotificationService()
{
        QDBusConnection::disconnectFromBus(QString::fromLatin1(connectionName));
}

void NotificationService::attemptRegistration()
{
        const auto name = QString::fromLatin1(connectionName);
        auto bus = QDBusConnection::connectToBus(QDBusConnection::SystemBus, name);
        if (bus.isConnected() && registerOnBus(bus)
            && bus.connect(QString(), QStringLiteral("/org/freedesktop/DBus/Local"),
                           QStringLiteral("org.freedesktop.DBus.Local"),
                           QStringLiteral("Disconnected"), this, SLOT(handleDisconnection()))) {
                registrationRetryDelayMs = 250;
                return;
        }

        QDBusConnection::disconnectFromBus(name);
        if (registrationRetryDelayMs == 250)
                qWarning() << "Could not register org.mosaic.Notifications. Retrying."
                           << bus.lastError().message();
        registrationRetryTimer.start(registrationRetryDelayMs);
        registrationRetryDelayMs = qMin(registrationRetryDelayMs * 2, maximumRetryDelayMs);
}

void NotificationService::handleDisconnection()
{
        QDBusConnection::disconnectFromBus(QString::fromLatin1(connectionName));
        registrationRetryTimer.start(0);
}

bool NotificationService::registerOnBus(QDBusConnection &bus)
{
        if (!bus.registerObject(QString::fromLatin1(objectPath), this,
                                QDBusConnection::ExportScriptableSlots))
                return false;
        if (bus.registerService(QString::fromLatin1(serviceName)))
                return true;
        bus.unregisterObject(QString::fromLatin1(objectPath));
        return false;
}

void NotificationService::PostNotification(const QString &appId, const QString &title,
                                           const QString &description, const QString &priority)
{
        if (!catalog.findById(appId)) {
                sendErrorReply(QDBusError::InvalidArgs, QStringLiteral("Unknown application ID"));
                return;
        }
        if (!validText(title, 80) || !validText(description, 240, true)) {
                sendErrorReply(QDBusError::InvalidArgs, QStringLiteral("Invalid title or description"));
                return;
        }
        if (priority != QStringLiteral("normal") && priority != QStringLiteral("critical")) {
                sendErrorReply(QDBusError::InvalidArgs, QStringLiteral("Expected normal or critical priority"));
                return;
        }
        const auto urgency = priority == QStringLiteral("critical")
                ? NotificationController::Priority::Critical : NotificationController::Priority::Normal;
        if (!notifications.post({appId, title, description, urgency}))
                sendErrorReply(QStringLiteral("org.mosaic.Notifications1.QueueFull"),
                               QStringLiteral("The notification queue for this priority is full"));
}
