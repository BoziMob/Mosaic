#include "WindowPolicy.h"

#include <algorithm>
#include <set>
#include <utility>

namespace mosaic {

void WindowPolicy::setOutput(std::optional<WindowGeometry> geometry)
{
        if (geometry && (geometry->width <= 0 || geometry->height <= 0))
                geometry.reset();
        output = geometry;
}

void WindowPolicy::updateWindow(WindowId id, PolicyWindow window)
{
        windows.insert_or_assign(id, std::move(window));
}

void WindowPolicy::removeWindow(WindowId id)
{
        windows.erase(id);
}

bool WindowPolicy::activateApplication(ApplicationIdentity application)
{
        if (isLocked())
                return false;
        selectedApplication = std::move(application);
        return true;
}

void WindowPolicy::activateShell()
{
        selectedApplication.reset();
}

bool WindowPolicy::isLocked() const
{
        return lock.state != WindowLockState::Unlocked;
}

bool WindowPolicy::allowsHiddenFrameCallbacks(WindowId id) const
{
        const auto window = windows.find(id);
        return lock.state == WindowLockState::AwaitingLockScreen && window != windows.end()
               && window->second.identity.owner == WindowOwner::Shell
               && window->second.identity.role == WindowRole::Primary
               && !window->second.identity.parent;
}

void WindowPolicy::requestLock()
{
        activateShell();
        if (lock.generation != 0)
                ++lock.generation;
        lock.state = WindowLockState::AwaitingLockScreen;
}

bool WindowPolicy::setLocked(std::uint32_t generation, bool locked)
{
        if (generation == 0 || generation != lock.generation
            || (!locked && lock.state == WindowLockState::AwaitingLockScreen))
                return false;
        if (locked && !isLocked())
                requestLock();
        lock.state = locked ? WindowLockState::Locked : WindowLockState::Unlocked;
        activateShell();
        return true;
}

bool WindowPolicy::belongsToSelection(const WindowIdentity &window, bool applicationReady) const
{
        if (lock.state == WindowLockState::AwaitingLockScreen)
                return false;
        if (applicationReady)
                return window.owner == WindowOwner::Application
                       && window.application == selectedApplication;
        return window.owner == WindowOwner::Shell;
}

bool WindowPolicy::visible(WindowId id, bool applicationReady) const
{
        const auto &window = windows.at(id);
        if (window.notification)
                return !isLocked() && window.ready && window.identity.owner == WindowOwner::Shell
                       && !window.identity.parent;
        std::set<WindowId> visited;
        auto current = std::optional<WindowId>(id);
        while (current) {
                const auto it = windows.find(*current);
                if (!visited.insert(*current).second || it == windows.end() || !it->second.ready
                    || !belongsToSelection(it->second.identity, applicationReady))
                        return false;
                const auto &identity = it->second.identity;
                if (identity.role == WindowRole::Primary)
                        return !identity.parent;
                if (!identity.parent)
                        return false;
                current = identity.parent;
        }
        return false;
}

int WindowPolicy::depth(WindowId id) const
{
        int depth = 0;
        std::set<WindowId> visited;
        auto it = windows.find(id);
        while (it != windows.end() && it->second.identity.parent
               && visited.insert(it->first).second) {
                ++depth;
                it = windows.find(*it->second.identity.parent);
        }
        return depth;
}

WindowGeometry WindowPolicy::geometry(WindowId id) const
{
        if (!output)
                return {};
        const auto &window = windows.at(id);
        if (window.identity.role == WindowRole::Primary && !window.notification)
                return *output;
        const auto width = std::clamp(window.width, 0, output->width);
        const auto height = std::clamp(window.height, 0, output->height);
        WindowGeometry parent = *output;
        if (window.identity.parent) {
                const auto it = windows.find(*window.identity.parent);
                if (it != windows.end() && it->second.identity.role != WindowRole::Primary) {
                        const auto parentWidth = std::clamp(it->second.width, 0, output->width);
                        const auto parentHeight = std::clamp(it->second.height, 0, output->height);
                        parent = {output->x + (output->width - parentWidth) / 2,
                                   output->y + (output->height - parentHeight) / 2,
                                   parentWidth,
                                   parentHeight};
                }
        }
        return {std::clamp(
                        parent.x + (parent.width - width) / 2,
                        output->x,
                        output->x + output->width - width),
                std::clamp(
                        parent.y + (parent.height - height) / 2,
                        output->y,
                        output->y + output->height - height),
                width,
                height};
}

std::vector<WindowPlacement> WindowPolicy::placements() const
{
        bool applicationReady = false;
        if (!isLocked() && output && selectedApplication) {
                for (const auto &[id, window] : windows) {
                        if (window.ready && window.identity.role == WindowRole::Primary
                            && !window.identity.parent
                            && window.identity.owner == WindowOwner::Application
                            && window.identity.application == selectedApplication) {
                                applicationReady = true;
                                break;
                        }
                }
        }
        std::vector<WindowPlacement> result;
        for (const auto &[id, window] : windows)
                result.push_back(
                        {id,
                         geometry(id),
                         window.identity.role == WindowRole::Primary && !window.notification,
                         output && visible(id, applicationReady),
                         false});
        std::stable_sort(result.begin(), result.end(), [this](const auto &left, const auto &right) {
                const bool leftNotification = windows.at(left.id).notification;
                if (leftNotification != windows.at(right.id).notification)
                        return !leftNotification;
                return depth(left.id) < depth(right.id);
        });
        for (auto it = result.rbegin(); it != result.rend(); ++it) {
                const auto &window = windows.at(it->id);
                if (it->visible && window.identity.role != WindowRole::Popup) {
                        it->focused = true;
                        break;
                }
        }
        return result;
}

}
