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
        void passwordFocusRequested();
        void applicationRequested(const QString &id);

private:
        QList<Alert> normal;
        QList<Alert> critical;
        std::optional<QString> pendingApplication;
        bool locked = true;
};
