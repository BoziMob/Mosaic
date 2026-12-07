#pragma once

#include <cstdint>

namespace mosaic {

enum class WindowLockState : std::uint32_t { AwaitingLockScreen, Locked, Unlocked };

struct WindowLockStatus
{
        std::uint32_t generation = 1;
        WindowLockState state = WindowLockState::AwaitingLockScreen;

        bool operator==(const WindowLockStatus &other) const
        {
                return generation == other.generation && state == other.state;
        }
};

}
