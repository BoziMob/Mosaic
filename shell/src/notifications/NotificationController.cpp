#include "NotificationController.h"

#include <utility>

bool NotificationController::post(const Alert &alert)
{
        constexpr qsizetype capacityPerPriority = 17;

        const bool urgent = alert.priority == Priority::Critical;
        auto &queue = urgent ? critical : normal;
        if (queue.size() >= capacityPerPriority)
                return false;

        if (urgent) {
                critical.prepend(alert);
                emit currentChanged();
        } else {
                normal.append(alert);
                if (normal.size() == 1 && critical.isEmpty() && !locked)
                        emit currentChanged();
        }
        return true;
}

std::optional<NotificationController::Alert> NotificationController::current() const
{
        if (!critical.isEmpty())
                return critical.first();
        if (!locked && !normal.isEmpty())
                return normal.first();
        return std::nullopt;
}

void NotificationController::setLocked(const bool locked)
{
        if (this->locked == locked)
                return;
        this->locked = locked;
        const auto selected = std::exchange(pendingApplication, std::nullopt);
        emit currentChanged();
        if (!locked && selected)
                emit applicationRequested(*selected);
}

void NotificationController::close()
{
        if (!critical.isEmpty()) {
                critical.removeFirst();
        } else if (!locked && !normal.isEmpty()) {
                normal.removeFirst();
        } else {
                return;
        }
        emit currentChanged();
}

void NotificationController::handle()
{
        const auto alert = current();
        if (!alert)
                return;
        if (locked) {
                pendingApplication = alert->appId;
                close();
                emit passwordFocusRequested();
        } else {
                close();
                emit applicationRequested(alert->appId);
        }
}
