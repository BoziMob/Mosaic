#pragma once

#include "SystemdShellIdentity.h"
#include <cstdint>
#include <optional>
#include <string>

namespace mosaic {

enum class ClientId : std::uint64_t {};
enum class WindowId : std::uint64_t {};
enum class WindowRole { Primary, Dialog, Popup };
enum class WindowOwner { Unassigned, Shell, Application };

struct ApplicationIdentity
{
        std::string catalogueId;
        std::uint64_t runId = 0;
        InvocationId shellInvocation{};

        bool operator==(const ApplicationIdentity &other) const
        {
                return catalogueId == other.catalogueId && runId == other.runId
                       && shellInvocation == other.shellInvocation;
        }
};

struct WindowIdentity
{
        ClientId client;
        WindowRole role;
        std::optional<WindowId> parent;
        std::string appId;
        WindowOwner owner = WindowOwner::Unassigned;
        std::optional<ApplicationIdentity> application;
};

}
