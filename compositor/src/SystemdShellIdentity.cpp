#include "SystemdShellIdentity.h"

#include <algorithm>
#include <memory>
#include <string>
#include <systemd/sd-bus.h>

namespace mosaic {
namespace {

constexpr auto destination = "org.freedesktop.systemd1";
constexpr auto managerPath = "/org/freedesktop/systemd1";
constexpr auto manager = "org.freedesktop.systemd1.Manager";
constexpr auto service = "mosaic-shell.service";

using Bus = std::unique_ptr<sd_bus, decltype(&sd_bus_unref)>;
using Message = std::unique_ptr<sd_bus_message, decltype(&sd_bus_message_unref)>;

Bus openSystemBus()
{
        sd_bus *rawBus = nullptr;
        const int opened = sd_bus_open_system(&rawBus);
        Bus bus(rawBus, sd_bus_unref);
        if (opened < 0 || sd_bus_set_method_call_timeout(bus.get(), 250000) < 0)
                return Bus(nullptr, sd_bus_unref);
        return bus;
}

std::optional<std::string> readUnitPath(sd_bus *bus)
{
        sd_bus_message *rawUnit = nullptr;
        const int loaded = sd_bus_call_method(
                bus, destination, managerPath, manager, "GetUnit", nullptr, &rawUnit, "s", service);
        const Message unit(rawUnit, sd_bus_message_unref);
        const char *path = nullptr;
        if (loaded < 0 || sd_bus_message_read(unit.get(), "o", &path) <= 0)
                return std::nullopt;
        return std::string(path);
}

std::optional<std::uint32_t> readMainPid(sd_bus *bus, const std::string &path)
{
        std::uint32_t mainPid = 0;
        if (sd_bus_get_property_trivial(
                    bus,
                    destination,
                    path.c_str(),
                    "org.freedesktop.systemd1.Service",
                    "MainPID",
                    nullptr,
                    'u',
                    &mainPid)
                    < 0
            || mainPid == 0)
                return std::nullopt;
        return mainPid;
}

std::optional<InvocationId> readInvocation(sd_bus_message *message)
{
        const void *data = nullptr;
        std::size_t size = 0;
        InvocationId invocation{};
        if (sd_bus_message_read_array(message, 'y', &data, &size) <= 0 || size != invocation.size())
                return std::nullopt;
        std::copy_n(static_cast<const std::uint8_t *>(data), size, invocation.begin());
        return invocation;
}

std::optional<InvocationId> readProcessInvocation(
        sd_bus *bus, const std::string &path, const ProcessIdentity &process)
{
        sd_bus_message *rawMembership = nullptr;
        const int queried = sd_bus_call_method(
                bus,
                destination,
                managerPath,
                manager,
                "GetUnitByPIDFD",
                nullptr,
                &rawMembership,
                "h",
                process.pidfd());
        const Message membership(rawMembership, sd_bus_message_unref);
        const char *memberPath = nullptr;
        const char *memberUnit = nullptr;
        if (queried < 0
            || sd_bus_message_read(membership.get(), "os", &memberPath, &memberUnit) <= 0
            || std::string(memberPath) != path || std::string(memberUnit) != service)
                return std::nullopt;
        return readInvocation(membership.get());
}

std::optional<InvocationId> readCurrentInvocation(sd_bus *bus, const std::string &path)
{
        sd_bus_message *rawCurrent = nullptr;
        const int current = sd_bus_get_property(
                bus,
                destination,
                path.c_str(),
                "org.freedesktop.systemd1.Unit",
                "InvocationID",
                nullptr,
                &rawCurrent,
                "ay");
        const Message currentInvocation(rawCurrent, sd_bus_message_unref);
        if (current < 0)
                return std::nullopt;
        return readInvocation(currentInvocation.get());
}

}

std::optional<ShellIdentity> readSystemdShellIdentity()
{
        const auto bus = openSystemBus();
        if (!bus)
                return std::nullopt;

        const auto path = readUnitPath(bus.get());
        if (!path)
                return std::nullopt;

        const auto mainPid = readMainPid(bus.get(), *path);
        if (!mainPid)
                return std::nullopt;

        const auto process = ProcessIdentity::fromPid(static_cast<pid_t>(*mainPid));
        if (!process)
                return std::nullopt;

        const auto invocation = readProcessInvocation(bus.get(), *path, *process);
        if (!invocation)
                return std::nullopt;

        if (readCurrentInvocation(bus.get(), *path) != invocation
            || readMainPid(bus.get(), *path) != mainPid || !process->alive())
                return std::nullopt;

        return ShellIdentity{*process, *invocation};
}

}
