#include "WindowControlServer.h"
#include "WindowControlBackend.h"
#include "mosaic-window-manager-v1-server-protocol.h"

#include <algorithm>
#include <limits>
#include <utility>

namespace mosaic {
namespace {

std::uint64_t runId(std::uint32_t high, std::uint32_t low)
{
        return (std::uint64_t(high) << 32) | low;
}

void result(wl_resource *resource, std::uint32_t serial, std::uint32_t status)
{
        mosaic_window_manager_v1_send_result(resource, serial, status);
}

void result(wl_resource *resource, std::uint32_t serial, bool accepted)
{
        result(resource,
               serial,
               std::uint32_t(
                       accepted ? MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS
                                : MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED));
}

static_assert(std::uint32_t(ControlResult::Success) == MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
static_assert(std::uint32_t(ControlResult::Rejected) == MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
static_assert(std::uint32_t(ControlResult::NotReady) == MOSAIC_WINDOW_MANAGER_V1_STATUS_NOT_READY);
static_assert(
        std::uint32_t(ControlResult::Unsupported) == MOSAIC_WINDOW_MANAGER_V1_STATUS_UNSUPPORTED);
static_assert(
        std::uint32_t(WindowLockState::AwaitingLockScreen)
        == MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_AWAITING_LOCK_SCREEN);
static_assert(std::uint32_t(WindowLockState::Locked) == MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_LOCKED);
static_assert(
        std::uint32_t(WindowLockState::Unlocked) == MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_UNLOCKED);

}

struct WindowControlServer::Session
{
        struct SurfaceListener
        {
                wl_listener listener{};
                Session *session;
        } surfaceDestroyed{{}, this};
        WindowControlServer *server;
        wl_resource *resource;
        wl_resource *surface = nullptr;
        std::optional<InvocationId> invocation;
        std::optional<WindowLockStatus> lastLock;
        std::map<std::uint64_t, bool> runs;
        std::uint64_t lastRun = 0;
        std::uint32_t lastSerial = 0;
        bool revoked = false;

        Session(WindowControlServer *server, wl_resource *resource)
                : server(server)
                , resource(resource)
        {
                wl_list_init(&surfaceDestroyed.listener.link);
                surfaceDestroyed.listener.notify = [](wl_listener *listener, void *) {
                        auto &session = *reinterpret_cast<SurfaceListener *>(listener)->session;
                        session.server->revoke(
                                session,
                                MOSAIC_WINDOW_MANAGER_V1_REVOCATION_REASON_SHELL_SURFACE_LOST);
                };
        }

        ~Session() { wl_list_remove(&surfaceDestroyed.listener.link); }

        wl_client *client() const { return wl_resource_get_client(resource); }

        static Session &from(wl_resource *resource)
        {
                return *static_cast<Session *>(wl_resource_get_user_data(resource));
        }

        static void registerShell(
                wl_client *, wl_resource *resource, std::uint32_t serial, wl_resource *surface)
        {
                auto &session = from(resource);
                auto &server = *session.server;
                if (!server.begin(session, serial, false))
                        return;
                const bool accepted = (!server.active || server.active == &session)
                                      && (!session.surface || session.surface == surface)
                                      && wl_resource_get_client(surface) == session.client()
                                      && server.backend.registerShell(session.client(), surface);
                if (accepted && !session.surface) {
                        session.surface = surface;
                        server.active = &session;
                        wl_resource_add_destroy_listener(surface, &session.surfaceDestroyed.listener);
                }
                result(resource, serial, accepted);
                if (accepted)
                        server.sendLockState(session);
        }

        static void registerNotification(
                wl_client *, wl_resource *resource, std::uint32_t serial, wl_resource *surface)
        {
                auto &session = from(resource);
                if (!session.server->begin(session, serial))
                        return;
                auto status = ControlResult::Rejected;
                if (surface != session.surface && wl_resource_get_client(surface) == session.client())
                        status = session.server->backend.registerNotification(session.client(), surface);
                result(resource, serial, std::uint32_t(status));
        }

        static void registerTopBar(
                wl_client *, wl_resource *resource, std::uint32_t serial, wl_resource *surface)
        {
                auto &session = from(resource);
                if (!session.server->begin(session, serial))
                        return;
                auto status = ControlResult::Rejected;
                if (surface != session.surface
                    && wl_resource_get_client(surface) == session.client())
                        status = session.server->backend.registerTopBar(session.client(), surface);
                result(resource, serial, std::uint32_t(status));
        }

        static void registerApplication(
                wl_client *,
                wl_resource *resource,
                std::uint32_t serial,
                const char *id,
                std::uint32_t high,
                std::uint32_t low,
                std::uint32_t pid)
        {
                auto &session = from(resource);
                auto &server = *session.server;
                if (!server.begin(session, serial))
                        return;
                const auto run = runId(high, low);
                const bool accepted = id[0] && run > session.lastRun && pid > 1
                                      && pid <= std::uint32_t(std::numeric_limits<pid_t>::max())
                                      && server.backend.registerApplication(
                                              session.client(), id, run, static_cast<pid_t>(pid));
                if (accepted) {
                        session.lastRun = run;
                        const bool ready = server.backend.applicationReady(session.client(), run);
                        session.runs.emplace(run, ready);
                }
                result(resource, serial, accepted);
                if (accepted)
                        server.sendWindowState(session, run, session.runs.at(run));
        }

        static void unregisterApplication(
                wl_client *,
                wl_resource *resource,
                std::uint32_t serial,
                std::uint32_t high,
                std::uint32_t low)
        {
                auto &session = from(resource);
                auto &server = *session.server;
                if (!server.begin(session, serial))
                        return;
                const auto run = runId(high, low);
                const bool accepted = session.runs.count(run)
                                      && server.backend.unregisterApplication(session.client(), run);
                result(resource, serial, accepted);
                if (accepted) {
                        session.runs.erase(run);
                        server.sendWindowState(
                                session, run, MOSAIC_WINDOW_MANAGER_V1_WINDOW_STATE_REMOVED);
                }
        }

        static void activateApplication(
                wl_client *,
                wl_resource *resource,
                std::uint32_t serial,
                std::uint32_t high,
                std::uint32_t low)
        {
                auto &session = from(resource);
                auto &server = *session.server;
                if (!server.begin(session, serial))
                        return;
                const auto run = runId(high, low);
                const auto lock = server.backend.lockStatus();
                if ((lock && lock->state != WindowLockState::Unlocked)
                    || !session.runs.count(run)) {
                        result(resource,
                               serial,
                               std::uint32_t(MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED));
                        return;
                }
                if (!server.backend.applicationReady(session.client(), run)) {
                        result(resource,
                               serial,
                               std::uint32_t(MOSAIC_WINDOW_MANAGER_V1_STATUS_NOT_READY));
                        return;
                }
                result(resource, serial, server.backend.activateApplication(session.client(), run));
        }

        static void activateShell(wl_client *, wl_resource *resource, std::uint32_t serial)
        {
                auto &session = from(resource);
                if (session.server->begin(session, serial))
                        result(resource,
                               serial,
                               session.server->backend.activateShell(session.client()));
        }

        static void setLocked(
                wl_client *,
                wl_resource *resource,
                std::uint32_t serial,
                std::uint32_t generation,
                std::uint32_t locked)
        {
                auto &session = from(resource);
                auto &server = *session.server;
                if (!server.begin(session, serial))
                        return;
                auto status = ControlResult::Rejected;
                if (locked <= 1) {
                        status = server.backend.capabilities()
                                                 & MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_LOCK_ENFORCEMENT
                                         ? server.backend
                                                   .setLocked(session.client(), generation, locked)
                                         : ControlResult::Unsupported;
                }
                server.sendLockState(session);
                result(resource, serial, std::uint32_t(status));
                if (status == ControlResult::Success)
                        mosaic_window_manager_v1_send_lock_applied(resource, serial, locked);
        }
};

WindowControlServer::WindowControlServer(wl_display *display, WindowControlBackend &backend)
        : backend(backend)
        , loop(wl_display_get_event_loop(display))
{
        global = wl_global_create(
                display,
                &mosaic_window_manager_v1_interface,
                mosaic_window_manager_v1_interface.version,
                this,
                bind);
}

WindowControlServer::~WindowControlServer()
{
        if (synchronizationIdle)
                wl_event_source_remove(synchronizationIdle);
        if (global)
                wl_global_destroy(global);
        while (!sessions.empty())
                wl_resource_destroy(sessions.begin()->first);
}

void WindowControlServer::bind(wl_client *client, void *data, std::uint32_t version, std::uint32_t id)
{
        auto &server = *static_cast<WindowControlServer *>(data);
        auto *resource = wl_resource_create(
                client,
                &mosaic_window_manager_v1_interface,
                std::min(version, std::uint32_t(mosaic_window_manager_v1_interface.version)),
                id);
        if (!resource) {
                wl_client_post_no_memory(client);
                return;
        }
        static const struct mosaic_window_manager_v1_interface implementation
        {
                [](wl_client *, wl_resource *resource) { wl_resource_destroy(resource); },
                        Session::registerShell, Session::registerApplication,
                        Session::unregisterApplication, Session::activateApplication,
                        Session::activateShell, Session::setLocked, Session::registerNotification,
                        Session::registerTopBar
        };
        try {
                auto session = std::make_unique<Session>(&server, resource);
                auto *pointer = session.get();
                server.sessions.emplace(resource, std::move(session));
                wl_resource_set_implementation(
                        resource, &implementation, pointer, [](wl_resource *resource) {
                                auto &session = Session::from(resource);
                                auto &server = *session.server;
                                server.release(session);
                                server.sessions.erase(resource);
                        });
        } catch (const std::bad_alloc &) {
                wl_resource_destroy(resource);
                wl_client_post_no_memory(client);
                return;
        }
        mosaic_window_manager_v1_send_capabilities(resource, server.backend.capabilities());
}

void WindowControlServer::release(Session &session)
{
        wl_list_remove(&session.surfaceDestroyed.listener.link);
        wl_list_init(&session.surfaceDestroyed.listener.link);
        session.surface = nullptr;
        if (active != &session)
                return;
        active = nullptr;
        auto runs = std::move(session.runs);
        session.runs.clear();
        backend.releaseControl();
        for (const auto &[run, ready] : runs)
                backend.unregisterApplication(session.client(), run);
}

void WindowControlServer::revoke(Session &session, std::uint32_t reason)
{
        if (session.revoked)
                return;
        session.revoked = true;
        release(session);
        mosaic_window_manager_v1_send_revoked(session.resource, reason);
}

bool WindowControlServer::authorize(Session &session)
{
        if (session.revoked)
                return false;
        const auto invocation = backend.authorize(session.client());
        if (session.invocation && invocation != session.invocation) {
                revoke(session, MOSAIC_WINDOW_MANAGER_V1_REVOCATION_REASON_IDENTITY_CHANGED);
                return false;
        }
        if (!invocation)
                return false;
        if (!session.invocation) {
                session.invocation = invocation;
                wl_array bytes{invocation->size(), 0, session.invocation->data()};
                mosaic_window_manager_v1_send_authorized(session.resource, &bytes);
        }
        return true;
}

bool WindowControlServer::begin(Session &session, std::uint32_t serial, bool needsShell)
{
        if (!authorize(session)) {
                result(session.resource,
                       serial,
                       std::uint32_t(
                               session.revoked ? MOSAIC_WINDOW_MANAGER_V1_STATUS_REVOKED
                                               : MOSAIC_WINDOW_MANAGER_V1_STATUS_UNAUTHORIZED));
                return false;
        }
        if (serial == 0 || serial <= session.lastSerial) {
                result(session.resource,
                       serial,
                       std::uint32_t(MOSAIC_WINDOW_MANAGER_V1_STATUS_INVALID_SERIAL));
                return false;
        }
        session.lastSerial = serial;
        if (needsShell && active != &session) {
                result(session.resource,
                       serial,
                       std::uint32_t(MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED));
                return false;
        }
        return true;
}

void WindowControlServer::sendWindowState(Session &session, std::uint64_t run, std::uint32_t state)
{
        mosaic_window_manager_v1_send_application_window(
                session.resource, std::uint32_t(run >> 32), std::uint32_t(run), state);
}

void WindowControlServer::sendLockState(Session &session)
{
        const auto current = backend.lockStatus();
        if (current && active == &session
            && (!session.lastLock || !(*session.lastLock == *current))) {
                session.lastLock = current;
                mosaic_window_manager_v1_send_lock_state(
                        session.resource, current->generation, std::uint32_t(current->state));
        }
}

void WindowControlServer::synchronize()
{
        if (synchronizing)
                return;
        synchronizing = true;
        for (auto &[resource, session] : sessions) {
                if (session->invocation && !authorize(*session))
                        continue;
                if (active != session.get())
                        continue;
                sendLockState(*session);
                for (auto &[run, ready] : session->runs) {
                        const bool current = backend.applicationReady(session->client(), run);
                        if (ready != current) {
                                ready = current;
                                sendWindowState(*session, run, ready);
                        }
                }
        }
        synchronizing = false;
}

void WindowControlServer::scheduleSynchronize()
{
        if (!synchronizationIdle)
                synchronizationIdle = wl_event_loop_add_idle(
                        loop,
                        [](void *data) {
                                auto &server = *static_cast<WindowControlServer *>(data);
                                server.synchronizationIdle = nullptr;
                                server.synchronize();
                        },
                        this);
}

void WindowControlServer::shellSurfaceLost(wl_resource *surface)
{
        if (active && active->surface == surface)
                revoke(*active, MOSAIC_WINDOW_MANAGER_V1_REVOCATION_REASON_SHELL_SURFACE_LOST);
}

void WindowControlServer::notifyHomeRequested()
{
        synchronize();
        const auto lock = backend.lockStatus();
        if (active
            && (backend.capabilities() & MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_GLOBAL_SHORTCUTS)
            && (!lock || lock->state == WindowLockState::Unlocked)) {
                backend.activateShell(active->client());
                mosaic_window_manager_v1_send_home_requested(active->resource);
        }
}

void WindowControlServer::notifyLockRequested()
{
        if (!(backend.capabilities() & MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_GLOBAL_SHORTCUTS))
                return;
        backend.requestLock();
        synchronize();
        if (active)
                mosaic_window_manager_v1_send_lock_requested(active->resource);
}

}
