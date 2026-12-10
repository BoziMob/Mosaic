#pragma once

#include "SystemdShellIdentity.h"
#include "WindowLockStatus.h"

struct wl_client;
struct wl_resource;

namespace mosaic {

enum class ControlResult : std::uint32_t { Success, Rejected, NotReady, Unsupported };

class WindowControlBackend
{
public:
        virtual ~WindowControlBackend() = default;
        virtual std::optional<InvocationId> authorize(wl_client *client) = 0;
        virtual bool registerShell(wl_client *client, wl_resource *surface) = 0;
        virtual ControlResult registerNotification(wl_client *client, wl_resource *surface) = 0;
        virtual ControlResult registerTopBar(wl_client *client, wl_resource *surface) = 0;
        virtual bool registerApplication(
                wl_client *client, const char *catalogueId, std::uint64_t runId, pid_t leaderPid)
                = 0;
        virtual bool unregisterApplication(wl_client *client, std::uint64_t runId) = 0;
        virtual bool applicationReady(wl_client *client, std::uint64_t runId) = 0;
        virtual bool activateApplication(wl_client *client, std::uint64_t runId) = 0;
        virtual bool activateShell(wl_client *client) = 0;
        virtual void releaseControl() = 0;
        virtual void requestLock() {}
        virtual std::uint32_t capabilities() const { return 0; }
        virtual std::optional<WindowLockStatus> lockStatus() const { return std::nullopt; }
        virtual ControlResult setLocked(wl_client *, std::uint32_t, bool)
        {
                return ControlResult::Unsupported;
        }
};

}
