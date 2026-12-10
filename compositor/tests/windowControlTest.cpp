#include "WindowControlBackend.h"
#include "WindowControlServer.h"
#include "WindowPolicy.h"
#include "mosaic-window-manager-v1-client-protocol.h"

#include <algorithm>
#include <cstring>
#include <poll.h>
#include <string>
#include <sys/socket.h>
#include <unistd.h>
#include <wayland-client.h>
#include <wayland-server.h>
#include <QTest>

using namespace mosaic;

namespace {

constexpr std::uint32_t runHigh = 7, runLow = 42;
constexpr std::uint64_t applicationRun = (std::uint64_t(runHigh) << 32) | runLow;

class Backend : public WindowControlBackend
{
public:
        std::optional<InvocationId> authorize(wl_client *client) override
        {
                return client == trusted ? std::optional(invocation) : std::nullopt;
        }
        bool registerShell(wl_client *client, wl_resource *surface) override
        {
                ++requests;
                return wl_resource_get_client(surface) == client;
        }
        ControlResult registerNotification(wl_client *, wl_resource *) override
        {
                ++requests;
                return ControlResult::Success;
        }
        ControlResult registerTopBar(wl_client *, wl_resource *) override
        {
                ++requests;
                return topBarResult;
        }
        bool registerApplication(wl_client *, const char *id, std::uint64_t run, pid_t) override
        {
                ++requests;
                return launches.emplace(run, id).second;
        }
        bool unregisterApplication(wl_client *, std::uint64_t run) override
        {
                ++requests;
                return launches.erase(run) != 0;
        }
        bool applicationReady(wl_client *, std::uint64_t run) override
        {
                return ready && launches.count(run);
        }
        bool activateApplication(wl_client *, std::uint64_t run) override
        {
                if (enforceLock && locking.isLocked())
                        return false;
                ++requests;
                selected = run;
                return true;
        }
        bool activateShell(wl_client *) override
        {
                ++requests;
                selected = 0;
                return true;
        }
        void releaseControl() override
        {
                ++releases;
                locking.requestLock();
                selected = 0;
        }

        void requestLock() override
        {
                locking.requestLock();
                selected = 0;
        }
        std::uint32_t capabilities() const override
        {
                return enforceLock ? MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_LOCK_ENFORCEMENT
                                             | MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_GLOBAL_SHORTCUTS
                                   : 0;
        }
        std::optional<WindowLockStatus> lockStatus() const override
        {
                return enforceLock ? std::optional(locking.lockStatus()) : std::nullopt;
        }
        ControlResult setLocked(wl_client *, std::uint32_t generation, bool locked) override
        {
                if (!enforceLock)
                        return ControlResult::Unsupported;
                if (!locking.setLocked(generation, locked))
                        return ControlResult::Rejected;
                selected = 0;
                return ControlResult::Success;
        }

        wl_client *trusted = nullptr;
        InvocationId invocation{1};
        std::map<std::uint64_t, std::string> launches;
        std::uint64_t selected = 0;
        bool ready = false;
        bool enforceLock = false;
        WindowPolicy locking;
        ControlResult topBarResult = ControlResult::Success;
        int requests = 0, releases = 0;
};

class Fixture
{
public:
        ~Fixture()
        {
                if (control)
                        wl_proxy_destroy(reinterpret_cast<wl_proxy *>(control));
                if (surface)
                        wl_proxy_destroy(reinterpret_cast<wl_proxy *>(surface));
                if (compositor)
                        wl_compositor_destroy(compositor);
                if (registry)
                        wl_registry_destroy(registry);
                if (client)
                        wl_display_disconnect(client);
                server.reset();
                if (display) {
                        wl_display_destroy_clients(display);
                        wl_display_destroy(display);
                }
        }

        bool start(bool trusted = true, bool enforceLock = false, std::uint32_t version = 3)
        {
                maximumVersion = version;
                backend.enforceLock = enforceLock;
                display = wl_display_create();
                if (!display
                    || !wl_global_create(
                            display, &wl_compositor_interface, 1, nullptr, bindCompositor))
                        return false;
                server = std::make_unique<WindowControlServer>(display, backend);
                int sockets[2];
                if (!server->valid()
                    || socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, sockets) < 0)
                        return false;
                auto *peer = wl_client_create(display, sockets[0]);
                if (!peer) {
                        close(sockets[0]);
                        close(sockets[1]);
                        return false;
                }
                client = wl_display_connect_to_fd(sockets[1]);
                if (!client)
                        return false;
                backend.trusted = trusted ? peer : nullptr;
                registry = wl_display_get_registry(client);
                static const wl_registry_listener listener{
                        [](void *data,
                           wl_registry *registry,
                           std::uint32_t id,
                           const char *name,
                           std::uint32_t version) {
                                auto &self = *static_cast<Fixture *>(data);
                                if (std::strcmp(name, "mosaic_window_manager_v1") == 0) {
                                        self.control = static_cast<mosaic_window_manager_v1 *>(
                                                wl_registry_bind(
                                                        registry,
                                                        id,
                                                        &mosaic_window_manager_v1_interface,
                                                        std::min(version, self.maximumVersion)));
                                        self.listen();
                                } else if (std::strcmp(name, "wl_compositor") == 0) {
                                        self.compositor = static_cast<wl_compositor *>(
                                                wl_registry_bind(
                                                        registry, id, &wl_compositor_interface, 1));
                                }
                        },
                        [](void *, wl_registry *, std::uint32_t) {}};
                wl_registry_add_listener(registry, &listener, this);
                if (!roundtrip() || !roundtrip() || !control || !compositor)
                        return false;
                surface = wl_compositor_create_surface(compositor);
                return true;
        }

        bool roundtrip()
        {
                bool done = false;
                const std::unique_ptr<wl_callback, decltype(&wl_callback_destroy)>
                        callback(wl_display_sync(client), wl_callback_destroy);
                static const wl_callback_listener listener{
                        [](void *data, wl_callback *, std::uint32_t) {
                                *static_cast<bool *>(data) = true;
                        }};
                wl_callback_add_listener(callback.get(), &listener, &done);
                if (wl_display_flush(client) < 0)
                        return false;
                for (int attempt = 0; attempt < 100 && !done; ++attempt) {
                        if (wl_event_loop_dispatch(wl_display_get_event_loop(display), 0) < 0)
                                return false;
                        wl_display_flush_clients(display);
                        while (wl_display_prepare_read(client) != 0) {
                                if (wl_display_dispatch_pending(client) < 0)
                                        return false;
                        }
                        pollfd ready{wl_display_get_fd(client), POLLIN, 0};
                        if (poll(&ready, 1, 10) > 0 && (ready.revents & POLLIN)) {
                                if (wl_display_read_events(client) < 0)
                                        return false;
                        } else {
                                wl_display_cancel_read(client);
                        }
                        if (wl_display_dispatch_pending(client) < 0)
                                return false;
                }
                return done;
        }

        wl_surface *createSurface() { return wl_compositor_create_surface(compositor); }

        bool registerShell()
        {
                mosaic_window_manager_v1_register_shell(control, 1, surface);
                return roundtrip() && results.count(1)
                       && results.at(1) == MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS;
        }

        void registerApplication(std::uint32_t serial = 2)
        {
                mosaic_window_manager_v1_register_application(
                        control, serial, "example", runHigh, runLow, 100);
        }

        Backend backend;
        std::unique_ptr<WindowControlServer> server;
        mosaic_window_manager_v1 *control = nullptr;
        wl_surface *surface = nullptr;
        std::map<std::uint32_t, mosaic_window_manager_v1_status> results;
        std::uint64_t windowRun = 0;
        mosaic_window_manager_v1_window_state windowState
                = MOSAIC_WINDOW_MANAGER_V1_WINDOW_STATE_UNAVAILABLE;
        bool revoked = false;
        int lockAcknowledgements = 0;
        std::uint32_t lockGeneration = 0, acknowledgedGeneration = 0;
        mosaic_window_manager_v1_lock_state lockState
                = MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_AWAITING_LOCK_SCREEN;
        int homeRequests = 0, lockRequests = 0;
        bool lockWasEnforcedBeforeRequest = false;

private:
        static void bindCompositor(wl_client *client, void *, std::uint32_t, std::uint32_t id)
        {
                static const struct wl_compositor_interface implementation
                {
                        [](wl_client *client, wl_resource *, std::uint32_t id) {
                                auto *surface
                                        = wl_resource_create(client, &wl_surface_interface, 1, id);
                                static const struct wl_surface_interface methods = [] {
                                        struct wl_surface_interface value
                                        {};
                                        value.destroy = [](wl_client *, wl_resource *resource) {
                                                wl_resource_destroy(resource);
                                        };
                                        return value;
                                }();
                                wl_resource_set_implementation(surface, &methods, nullptr, nullptr);
                        },
                                nullptr
                };
                auto *resource = wl_resource_create(client, &wl_compositor_interface, 1, id);
                wl_resource_set_implementation(resource, &implementation, nullptr, nullptr);
        }

        void listen()
        {
                static const mosaic_window_manager_v1_listener listener{
                        [](void *, mosaic_window_manager_v1 *, std::uint32_t) {},
                        [](void *, mosaic_window_manager_v1 *, wl_array *) {},
                        [](void *data,
                           mosaic_window_manager_v1 *,
                           std::uint32_t serial,
                           std::uint32_t status) {
                                static_cast<Fixture *>(data)->results[serial]
                                        = static_cast<mosaic_window_manager_v1_status>(status);
                        },
                        [](void *data,
                           mosaic_window_manager_v1 *,
                           std::uint32_t high,
                           std::uint32_t low,
                           std::uint32_t state) {
                                auto &self = *static_cast<Fixture *>(data);
                                self.windowRun = (std::uint64_t(high) << 32) | low;
                                self.windowState
                                        = static_cast<mosaic_window_manager_v1_window_state>(state);
                        },
                        [](void *data, mosaic_window_manager_v1 *, std::uint32_t) {
                                static_cast<Fixture *>(data)->revoked = true;
                        },
                        [](void *data, mosaic_window_manager_v1 *, std::uint32_t, std::uint32_t) {
                                auto &self = *static_cast<Fixture *>(data);
                                ++self.lockAcknowledgements;
                                self.acknowledgedGeneration = self.lockGeneration;
                        },
                        [](void *data, mosaic_window_manager_v1 *) {
                                ++static_cast<Fixture *>(data)->homeRequests;
                        },
                        [](void *data, mosaic_window_manager_v1 *) {
                                auto &self = *static_cast<Fixture *>(data);
                                ++self.lockRequests;
                                self.lockWasEnforcedBeforeRequest
                                        = self.backend.locking.isLocked()
                                          && self.lockState
                                                     == MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_AWAITING_LOCK_SCREEN;
                        },
                        [](void *data,
                           mosaic_window_manager_v1 *,
                           std::uint32_t generation,
                           std::uint32_t state) {
                                auto &self = *static_cast<Fixture *>(data);
                                self.lockGeneration = generation;
                                self.lockState = static_cast<mosaic_window_manager_v1_lock_state>(
                                        state);
                        }};
                mosaic_window_manager_v1_add_listener(control, &listener, this);
        }

        wl_display *display = nullptr, *client = nullptr;
        wl_registry *registry = nullptr;
        wl_compositor *compositor = nullptr;
        std::uint32_t maximumVersion = 3;
};

}

class WindowControlTest : public QObject
{
        Q_OBJECT

private slots:
        void topBarRegistration()
        {
                Fixture test;
                QVERIFY(test.start());
                QCOMPARE(mosaic_window_manager_v1_get_version(test.control), 3u);
                auto *bar = test.createSurface();
                QVERIFY(bar);
                mosaic_window_manager_v1_register_top_bar(test.control, 1, bar);
                mosaic_window_manager_v1_register_shell(test.control, 2, test.surface);
                mosaic_window_manager_v1_register_top_bar(test.control, 3, test.surface);
                test.backend.topBarResult = ControlResult::NotReady;
                mosaic_window_manager_v1_register_top_bar(test.control, 4, bar);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(1), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.results.at(3), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.results.at(4), MOSAIC_WINDOW_MANAGER_V1_STATUS_NOT_READY);
                test.backend.topBarResult = ControlResult::Success;
                mosaic_window_manager_v1_register_top_bar(test.control, 5, bar);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(5), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                wl_surface_destroy(bar);
                QVERIFY(test.roundtrip());
                QVERIFY(!test.revoked);
                QCOMPARE(test.backend.releases, 0);
                auto *replacement = test.createSurface();
                mosaic_window_manager_v1_register_top_bar(test.control, 6, replacement);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(6), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                wl_surface_destroy(test.surface);
                test.surface = nullptr;
                mosaic_window_manager_v1_register_top_bar(test.control, 7, replacement);
                QVERIFY(test.roundtrip());
                QVERIFY(test.revoked);
                QCOMPARE(test.results.at(7), MOSAIC_WINDOW_MANAGER_V1_STATUS_REVOKED);
                wl_surface_destroy(replacement);
        }

        void olderClientsStillRegisterShell()
        {
                for (std::uint32_t version : {1u, 2u}) {
                        Fixture test;
                        QVERIFY(test.start(true, false, version));
                        QCOMPARE(mosaic_window_manager_v1_get_version(test.control), version);
                        QVERIFY(test.registerShell());
                        mosaic_window_manager_v1_activate_shell(test.control, 2);
                        QVERIFY(test.roundtrip());
                        QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                }
        }

        void notificationRegistration()
        {
                Fixture test;
                QVERIFY(test.start());
                auto *overlay = test.createSurface();
                QVERIFY(overlay);
                mosaic_window_manager_v1_register_notification(test.control, 1, overlay);
                mosaic_window_manager_v1_register_shell(test.control, 2, test.surface);
                mosaic_window_manager_v1_register_notification(test.control, 3, test.surface);
                mosaic_window_manager_v1_register_notification(test.control, 4, overlay);
                mosaic_window_manager_v1_register_notification(test.control, 5, overlay);
                wl_surface_destroy(overlay);
                auto *replacement = test.createSurface();
                mosaic_window_manager_v1_register_notification(test.control, 6, replacement);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(1), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.results.at(3), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.results.at(4), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.results.at(5), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.results.at(6), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QVERIFY(!test.revoked);
                wl_surface_destroy(test.surface);
                test.surface = nullptr;
                mosaic_window_manager_v1_register_notification(test.control, 7, replacement);
                QVERIFY(test.roundtrip());
                QVERIFY(test.revoked);
                QCOMPARE(test.results.at(7), MOSAIC_WINDOW_MANAGER_V1_STATUS_REVOKED);
                wl_surface_destroy(replacement);
        }

        void applicationLifecycle()
        {
                Fixture test;
                QVERIFY(test.start());
                QVERIFY(test.registerShell());
                test.registerApplication();
                mosaic_window_manager_v1_activate_application(test.control, 3, runHigh, runLow);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.results.at(3), MOSAIC_WINDOW_MANAGER_V1_STATUS_NOT_READY);
                QCOMPARE(test.windowRun, applicationRun);
                QCOMPARE(test.windowState, MOSAIC_WINDOW_MANAGER_V1_WINDOW_STATE_UNAVAILABLE);
                QCOMPARE(test.backend.selected, std::uint64_t(0));

                test.backend.ready = true;
                test.server->scheduleSynchronize();
                QVERIFY(test.roundtrip());
                QCOMPARE(test.windowState, MOSAIC_WINDOW_MANAGER_V1_WINDOW_STATE_READY);
                mosaic_window_manager_v1_activate_application(test.control, 4, runHigh, runLow);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(4), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.backend.selected, applicationRun);

                mosaic_window_manager_v1_activate_shell(test.control, 5);
                mosaic_window_manager_v1_unregister_application(test.control, 6, runHigh, runLow);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(5), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.results.at(6), MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS);
                QCOMPARE(test.backend.selected, std::uint64_t(0));
                QCOMPARE(test.windowState, MOSAIC_WINDOW_MANAGER_V1_WINDOW_STATE_REMOVED);
                QVERIFY(test.backend.launches.empty());
        }

        void unauthorizedRequests()
        {
                Fixture test;
                QVERIFY(test.start(false));
                mosaic_window_manager_v1_register_shell(test.control, 1, test.surface);
                test.registerApplication();
                mosaic_window_manager_v1_activate_application(test.control, 3, runHigh, runLow);
                mosaic_window_manager_v1_unregister_application(test.control, 4, runHigh, runLow);
                mosaic_window_manager_v1_activate_shell(test.control, 5);
                mosaic_window_manager_v1_set_locked(test.control, 6, 1, 0);
                mosaic_window_manager_v1_register_notification(test.control, 7, test.surface);
                mosaic_window_manager_v1_register_top_bar(test.control, 8, test.surface);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.size(), std::size_t(8));
                for (const auto &[serial, status] : test.results)
                        QCOMPARE(status, MOSAIC_WINDOW_MANAGER_V1_STATUS_UNAUTHORIZED);
                QCOMPARE(test.backend.requests, 0);
        }

        void repeatedRequestsAreRejected()
        {
                Fixture test;
                QVERIFY(test.start());
                QVERIFY(test.registerShell());
                test.registerApplication();
                QVERIFY(test.roundtrip());
                test.registerApplication();
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_INVALID_SERIAL);
                mosaic_window_manager_v1_unregister_application(test.control, 3, runHigh, runLow);
                test.registerApplication(4);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(4), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QVERIFY(test.backend.launches.empty());
        }

        void identityChangeRevokesControl()
        {
                Fixture test;
                QVERIFY(test.start(true, true));
                QVERIFY(test.registerShell());
                const auto generation = test.lockGeneration;
                mosaic_window_manager_v1_set_locked(test.control, 2, generation, 1);
                mosaic_window_manager_v1_set_locked(test.control, 3, generation, 0);
                test.registerApplication(4);
                QVERIFY(test.roundtrip());
                QVERIFY(!test.backend.locking.isLocked());
                test.backend.invocation = InvocationId{2};
                test.server->synchronize();
                mosaic_window_manager_v1_activate_shell(test.control, 5);
                QVERIFY(test.roundtrip());
                QVERIFY(test.revoked);
                QCOMPARE(test.results.at(5), MOSAIC_WINDOW_MANAGER_V1_STATUS_REVOKED);
                QVERIFY(test.backend.launches.empty());
                QCOMPARE(test.backend.releases, 1);
                QVERIFY(test.backend.locking.isLocked());
                QVERIFY(test.backend.locking.lockStatus().generation != generation);
        }

        void surfaceLossReleasesControl()
        {
                Fixture test;
                QVERIFY(test.start());
                QVERIFY(test.registerShell());
                test.registerApplication();
                QVERIFY(test.roundtrip());
                wl_surface_destroy(test.surface);
                test.surface = nullptr;
                QVERIFY(test.roundtrip());
                QVERIFY(test.revoked);
                QVERIFY(test.backend.launches.empty());
                QCOMPARE(test.backend.releases, 1);
        }

        void lockingIsUnsupported()
        {
                Fixture test;
                QVERIFY(test.start());
                QVERIFY(test.registerShell());
                mosaic_window_manager_v1_set_locked(test.control, 2, 1, 1);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_UNSUPPORTED);
                QCOMPARE(test.lockAcknowledgements, 0);
        }

        void globalNavigationAndLockAcknowledgements()
        {
                Fixture test;
                QVERIFY(test.start(true, true));
                QVERIFY(test.registerShell());
                const auto firstGeneration = test.lockGeneration;
                mosaic_window_manager_v1_set_locked(test.control, 2, firstGeneration, 0);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(2), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.lockAcknowledgements, 0);
                mosaic_window_manager_v1_set_locked(test.control, 3, firstGeneration, 1);
                mosaic_window_manager_v1_set_locked(test.control, 4, firstGeneration, 0);
                test.registerApplication(5);
                test.backend.ready = true;
                mosaic_window_manager_v1_activate_application(test.control, 6, runHigh, runLow);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.backend.selected, applicationRun);
                QCOMPARE(test.lockState, MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_UNLOCKED);
                test.server->notifyHomeRequested();
                QVERIFY(test.roundtrip());
                QCOMPARE(test.homeRequests, 1);
                QCOMPARE(test.backend.selected, std::uint64_t(0));
                mosaic_window_manager_v1_activate_application(test.control, 7, runHigh, runLow);
                QVERIFY(test.roundtrip());

                test.server->notifyLockRequested();
                QVERIFY(test.roundtrip());
                QCOMPARE(test.lockRequests, 1);
                QVERIFY(test.lockWasEnforcedBeforeRequest);
                QVERIFY(test.lockGeneration != firstGeneration);
                QCOMPARE(test.backend.selected, std::uint64_t(0));
                test.backend.ready = false;
                mosaic_window_manager_v1_activate_application(test.control, 8, runHigh, runLow);
                mosaic_window_manager_v1_set_locked(test.control, 9, firstGeneration, 0);
                test.server->notifyHomeRequested();
                QVERIFY(test.roundtrip());
                QCOMPARE(test.results.at(8), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.results.at(9), MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED);
                QCOMPARE(test.homeRequests, 1);
                QCOMPARE(test.lockAcknowledgements, 2);

                test.backend.ready = true;
                mosaic_window_manager_v1_set_locked(test.control, 10, test.lockGeneration, 1);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.lockState, MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_LOCKED);
                QCOMPARE(test.acknowledgedGeneration, test.lockGeneration);
                mosaic_window_manager_v1_set_locked(test.control, 11, test.lockGeneration, 0);
                QVERIFY(test.roundtrip());
                QCOMPARE(test.lockAcknowledgements, 4);
                QCOMPARE(test.lockState, MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_UNLOCKED);
                QCOMPARE(test.backend.selected, std::uint64_t(0));
                QVERIFY(!test.backend.launches.empty());
        }
};

QTEST_GUILESS_MAIN(WindowControlTest)
#include "windowControlTest.moc"
