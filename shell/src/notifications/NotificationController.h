#pragma once

#include <optional>
#include <QList>
#include <QObject>
#include <QString>

class NotificationController : public QObject
{
        Q_OBJECT

public:
        enum class Priority { Normal, Critical };

        struct Alert
        {
                QString appId;
                QString title;
                QString description;
                Priority priority;
        };

        using QObject::QObject;

        [[nodiscard]] bool post(const Alert &alert);
        [[nodiscard]] std::optional<Alert> current() const;
        void setLocked(bool locked);
        void close();
        void handle();

signals:
        void currentChanged();
        void authenticationRequested();
        void applicationRequested(const QString &id);

private:
        struct Entry
        {
                quint64 id;
                Alert alert;
        };

        [[nodiscard]] const Entry *currentEntry() const;
        void openApplication(const Entry &entry);

        QList<Entry> normal;
        QList<Entry> critical;
        quint64 lastNotificationId = 0;
        std::optional<quint64> pendingHandle;
        bool locked = true;
};
