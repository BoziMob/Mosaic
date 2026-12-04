#pragma once

#include "WindowIdentity.h"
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
        void setOutput(std::optional<WindowGeometry> output);
        void updateWindow(WindowId id, PolicyWindow window);
        void removeWindow(WindowId id);
        void activateApplication(ApplicationIdentity application);
        void activateShell();
        [[nodiscard]] std::vector<WindowPlacement> placements() const;

private:
        bool belongsToSelection(const WindowIdentity &window, bool applicationReady) const;
        bool visible(WindowId id, bool applicationReady) const;
        WindowGeometry geometry(WindowId id) const;
        int depth(WindowId id) const;

        std::optional<WindowGeometry> output;
        std::optional<ApplicationIdentity> selectedApplication;
        std::map<WindowId, PolicyWindow> windows;
};

}
