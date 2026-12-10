#pragma once

#include "WindowIdentity.h"
#include "WindowLockStatus.h"
#include <map>
#include <vector>

namespace mosaic {

struct WindowGeometry
{
        int x = 0;
        int y = 0;
        int width = 0;
        int height = 0;

        bool operator==(const WindowGeometry &other) const
        {
                return x == other.x && y == other.y && width == other.width
                       && height == other.height;
        }
};

struct PolicyWindow
{
        WindowIdentity identity;
        int width = 0;
        int height = 0;
        bool ready = false;
        bool notification = false;
        bool topBar = false;
};

struct WindowPlacement
{
        WindowId id;
        WindowGeometry geometry;
        bool fullscreen = false;
        bool visible = false;
        bool focused = false;
};

class WindowPolicy
{
public:
        static constexpr int topBarHeight = 48;

        void setOutput(std::optional<WindowGeometry> output);
        void updateWindow(WindowId id, PolicyWindow window);
        void removeWindow(WindowId id);
        bool activateApplication(ApplicationIdentity application);
        void activateShell();
        void requestLock();
        bool setLocked(std::uint32_t generation, bool locked);
        [[nodiscard]] bool isLocked() const;
        [[nodiscard]] bool allowsHiddenFrameCallbacks(WindowId id) const;
        [[nodiscard]] WindowLockStatus lockStatus() const { return lock; }
        [[nodiscard]] WindowGeometry workArea() const;
        [[nodiscard]] std::vector<WindowPlacement> placements() const;

private:
        static bool isShellSurface(const PolicyWindow &window);
        bool hasReadyTopBar() const;
        WindowGeometry topBarGeometry() const;
        bool belongsToSelection(const WindowIdentity &window, bool applicationReady) const;
        bool visible(WindowId id, bool applicationReady) const;
        WindowGeometry geometry(WindowId id) const;
        int depth(WindowId id) const;

        std::optional<WindowGeometry> output;
        std::optional<ApplicationIdentity> selectedApplication;
        std::map<WindowId, PolicyWindow> windows;
        WindowLockStatus lock;
};

}
