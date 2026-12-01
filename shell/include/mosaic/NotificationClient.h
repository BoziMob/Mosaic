#pragma once

#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingReply>
#include <QString>

#include <utility>

namespace Mosaic {

enum class Priority { Normal, Critical };

class NotificationClient
{
public:
        explicit NotificationClient(QString applicationId,
                                    const QDBusConnection &connection = QDBusConnection::systemBus())
                : applicationId(std::move(applicationId)), connection(connection)
        {}

        [[nodiscard]] QDBusPendingReply<> post(const QString &title, const QString &description,
                                               Priority priority) const
        {
                auto message = QDBusMessage::createMethodCall(
                        QStringLiteral("org.mosaic.Notifications"),
                        QStringLiteral("/org/mosaic/Notifications"),
                        QStringLiteral("org.mosaic.Notifications1"),
                        QStringLiteral("PostNotification"));
                const auto urgency = priority == Priority::Critical ? QStringLiteral("critical")
                                                                    : QStringLiteral("normal");
                message.setArguments({applicationId, title, description, urgency});
                return connection.asyncCall(message);
        }

private:
        QString applicationId;
        QDBusConnection connection;
};

} // namespace Mosaic
