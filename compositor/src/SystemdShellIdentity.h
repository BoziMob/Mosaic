#pragma once

#include "ProcessIdentity.h"
#include <array>
#include <cstdint>
#include <functional>
#include <optional>

namespace mosaic {

using InvocationId = std::array<std::uint8_t, 16>;

struct ShellIdentity
{
        ProcessIdentity process;
        InvocationId invocation;
};

using ShellIdentityProvider = std::function<std::optional<ShellIdentity>()>;

std::optional<ShellIdentity> readSystemdShellIdentity();

}
