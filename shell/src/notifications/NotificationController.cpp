#include "NotificationController.h"

#include <algorithm>

bool NotificationController::post(const Alert &alert)
{
        constexpr qsizetype capacityPerPriority = 17;

        const bool urgent = alert.priority == Priority::Critical;
        auto &queue = urgent ? critical : normal;
        if (queue.size() >= capacityPerPriority)
                return false;

        const Entry entry{++lastNotificationId, alert};
        if (urgent) {
                queue.prepend(entry);
                emit currentChanged();
        } else {
                queue.append(entry);
                if (currentEntry() == &queue.constLast())
                        emit currentChanged();
        }
        return true;
}

const NotificationController::Entry *NotificationController::currentEntry() const
{
        if (!critical.isEmpty())
                return &critical.constFirst();
        if (!locked && !normal.isEmpty())
                return &normal.constFirst();
        return nullptr;
}

std::optional<NotificationController::Alert> NotificationController::current() const
{
        if (const auto *entry = currentEntry())
                return entry->alert;
        return std::nullopt;
}

void NotificationController::setLocked(const bool locked)
{
        if (this->locked == locked)
                return;
        this->locked = locked;
        if (pendingHandle && !locked) {
                const auto entry
                        = std::find_if(critical.cbegin(), critical.cend(), [this](const Entry &item) {
                                  return item.id == pendingHandle;
                          });
                if (entry != critical.cend()) {
                        openApplication(*entry);
                        return;
                }
                pendingHandle.reset();
        }
        emit currentChanged();
}

void NotificationController::close()
{
        const auto *entry = currentEntry();
        if (!entry)
                return;
        if (pendingHandle == entry->id)
                pendingHandle.reset();
        auto &queue = entry->alert.priority == Priority::Critical ? critical : normal;
        queue.removeFirst();
        emit currentChanged();
}

void NotificationController::handle()
{
        const auto *entry = currentEntry();
        if (!entry)
                return;
        if (locked) {
                pendingHandle = entry->id;
                emit authenticationRequested();
                return;
        }
        openApplication(*entry);
}

void NotificationController::openApplication(const Entry &entry)
{
        const QString appId = entry.alert.appId;
        auto &queue = entry.alert.priority == Priority::Critical ? critical : normal;
        queue.removeIf([id = entry.id](const Entry &item) { return item.id == id; });
        pendingHandle.reset();
        emit currentChanged();
        emit applicationRequested(appId);
}
