#pragma once

#include <cstdint>
#include <map>
#include <memory>
#include <wayland-server-core.h>

namespace mosaic {

class WindowControlBackend;

class WindowControlServer
{
public:
        WindowControlServer(wl_display *display, WindowControlBackend &backend);
        ~WindowControlServer();
        WindowControlServer(const WindowControlServer &) = delete;
        WindowControlServer &operator=(const WindowControlServer &) = delete;

        [[nodiscard]] bool valid() const { return global != nullptr; }
        void synchronize();
        void scheduleSynchronize();
        void shellSurfaceLost(wl_resource *surface);
        void notifyHomeRequested();
        void notifyLockRequested();

private:
        struct Session;
        static void bind(wl_client *client, void *data, std::uint32_t version, std::uint32_t id);
        void release(Session &session);
        void revoke(Session &session, std::uint32_t reason);
        bool authorize(Session &session);
        bool begin(Session &session, std::uint32_t serial, bool needsShell = true);
        void sendWindowState(Session &session, std::uint64_t runId, std::uint32_t state);
        void sendLockState(Session &session);

        WindowControlBackend &backend;
        wl_event_loop *loop;
        wl_global *global = nullptr;
        wl_event_source *synchronizationIdle = nullptr;
        std::map<wl_resource *, std::unique_ptr<Session>> sessions;
        Session *active = nullptr;
        bool synchronizing = false;
};

}
