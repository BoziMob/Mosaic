#include "SystemdShellIdentity.h"

#include <algorithm>
#include <memory>
#include <string>
#include <systemd/sd-bus.h>

namespace mosaic {

std::optional<ShellIdentity> readSystemdShellIdentity()
{
        constexpr auto destination = "org.freedesktop.systemd1";
        constexpr auto managerPath = "/org/freedesktop/systemd1";
        constexpr auto manager = "org.freedesktop.systemd1.Manager";
        constexpr auto service = "mosaic-shell.service";

        sd_bus *rawBus = nullptr;
        const int opened = sd_bus_open_system(&rawBus);
        const std::unique_ptr<sd_bus, decltype(&sd_bus_unref)> bus(rawBus, sd_bus_unref);
        if (opened < 0 || sd_bus_set_method_call_timeout(bus.get(), 250000) < 0)
                return std::nullopt;

        sd_bus_message *rawUnit = nullptr;
        const int loaded = sd_bus_call_method(
                bus.get(),
                destination,
                managerPath,
                manager,
                "GetUnit",
                nullptr,
                &rawUnit,
                "s",
                service);
        const std::unique_ptr<sd_bus_message, decltype(&sd_bus_message_unref)>
                unit(rawUnit, sd_bus_message_unref);
        const char *path = nullptr;
        if (loaded < 0 || sd_bus_message_read(unit.get(), "o", &path) <= 0)
                return std::nullopt;

        std::uint32_t mainPid = 0;
        if (sd_bus_get_property_trivial(
                    bus.get(),
                    destination,
                    path,
                    "org.freedesktop.systemd1.Service",
                    "MainPID",
                    nullptr,
                    'u',
                    &mainPid)
                    < 0
            || mainPid == 0)
                return std::nullopt;
        const auto process = ProcessIdentity::fromPid(static_cast<pid_t>(mainPid));
        if (!process)
                return std::nullopt;

        sd_bus_message *rawMembership = nullptr;
        const int queried = sd_bus_call_method(
                bus.get(),
                destination,
                managerPath,
                manager,
                "GetUnitByPIDFD",
                nullptr,
                &rawMembership,
                "h",
                process->pidfd());
        const std::unique_ptr<sd_bus_message, decltype(&sd_bus_message_unref)>
                membership(rawMembership, sd_bus_message_unref);
        const char *memberPath = nullptr;
        const char *memberUnit = nullptr;
        const void *invocation = nullptr;
        std::size_t size = 0;
        if (queried < 0
            || sd_bus_message_read(membership.get(), "os", &memberPath, &memberUnit) <= 0
            || std::string(memberPath) != path || std::string(memberUnit) != service
            || sd_bus_message_read_array(membership.get(), 'y', &invocation, &size) <= 0
            || size != InvocationId{}.size())
                return std::nullopt;

        ShellIdentity identity{*process, {}};
        std::copy_n(static_cast<const std::uint8_t *>(invocation), size, identity.invocation.begin());
        sd_bus_message *rawCurrent = nullptr;
        const int current = sd_bus_get_property(
                bus.get(),
                destination,
                path,
                "org.freedesktop.systemd1.Unit",
                "InvocationID",
                nullptr,
                &rawCurrent,
                "ay");
        const std::unique_ptr<sd_bus_message, decltype(&sd_bus_message_unref)>
                currentInvocation(rawCurrent, sd_bus_message_unref);
        std::uint32_t currentPid = 0;
        if (current < 0
            || sd_bus_message_read_array(currentInvocation.get(), 'y', &invocation, &size) <= 0
            || size != identity.invocation.size()
            || !std::equal(
                    identity.invocation.begin(),
                    identity.invocation.end(),
                    static_cast<const std::uint8_t *>(invocation))
            || sd_bus_get_property_trivial(
                       bus.get(),
                       destination,
                       path,
                       "org.freedesktop.systemd1.Service",
                       "MainPID",
                       nullptr,
                       'u',
                       &currentPid)
                       < 0
            || currentPid != mainPid || !process->alive())
                return std::nullopt;
        return identity;
}

}
