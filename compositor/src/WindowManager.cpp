#include "WindowControlBackend.h"
#include "WindowControlServer.h"
#include "WindowIdentityRegistry.h"
#include "WindowManagerControl.h"
#include "WindowPolicy.h"
#include "mosaic-window-manager-v1-server-protocol.h"

#include <array>
#include <chrono>
#include <future>
#include <libweston/desktop.h>
#include <libweston/plugin-registry.h>
#include <libweston/shell-utils.h>
#include <libweston/version.h>
#include <linux/input-event-codes.h>
#include <memory>
#include <weston.h>

static_assert(WESTON_VERSION_MAJOR == 15);

namespace mosaic {
namespace {

struct Listener
{
        wl_listener listener{};
        void *owner;
        void (*callback)(void *, void *);

        Listener(void *owner, void (*callback)(void *, void *))
                : owner(owner)
                , callback(callback)
        {
                wl_list_init(&listener.link);
                listener.notify = [](wl_listener *listener, void *data) {
                        auto *self = reinterpret_cast<Listener *>(listener);
                        self->callback(self->owner, data);
                };
        }

        ~Listener() { disconnect(); }
        Listener(const Listener &) = delete;
        Listener &operator=(const Listener &) = delete;

        void disconnect()
        {
                wl_list_remove(&listener.link);
                wl_list_init(&listener.link);
        }

        void connect(wl_signal *signal)
        {
                disconnect();
                wl_signal_add(signal, &listener);
        }

        void abandon() { wl_list_init(&listener.link); }
};

class WindowManager : public WindowControlBackend
{
        struct Client
        {
                WindowManager *manager;
                wl_client *handle;
                std::optional<ClientId> id;
                Listener destroyed{this, [](void *data, void *) {
                                           auto *client = static_cast<Client *>(data);
                                           auto *manager = client->manager;
                                           if (client->id)
                                                   manager->identities.removeClient(*client->id);
                                           manager->clients.erase(client->handle);
                                           manager->apply();
                                   }};
        };

        struct Window
        {
                WindowManager *manager;
                weston_desktop_surface *desktop;
                weston_desktop_surface *parent = nullptr;
                weston_view *view;
                std::optional<WindowId> id;
                std::optional<bool> fullscreen;
                std::optional<bool> activated;
                int configuredWidth = -1;
                int configuredHeight = -1;
                bool visible = false;
                Listener metadata{this, [](void *data, void *) {
                                          auto *window = static_cast<Window *>(data);
                                          window->manager->apply();
                                  }};
        };

        struct Seat
        {
                WindowManager *manager;
                weston_seat *handle;
                std::optional<WindowId> focused;
                Listener focus{this, [](void *data, void *) {
                                       auto *seat = static_cast<Seat *>(data);
                                       if (!seat->manager->applying)
                                               seat->manager->applyFocus(*seat);
                               }};
                Listener capabilities{this, [](void *data, void *) {
                                              auto *seat = static_cast<Seat *>(data);
                                              seat->focus.disconnect();
                                              if (auto *keyboard = weston_seat_get_keyboard(
                                                          seat->handle))
                                                      seat->focus.connect(&keyboard->focus_signal);
                                              seat->focused.reset();
                                              seat->manager->apply();
                                      }};
                Listener destroyed{this, [](void *data, void *) {
                                           auto *seat = static_cast<Seat *>(data);
                                           seat->focus.abandon();
                                           seat->manager->seats.erase(seat->handle);
                                   }};
        };

public:
        explicit WindowManager(weston_compositor *compositor)
                : compositor(compositor)
                , identities([this] { return shellIdentity; })
        {}

        ~WindowManager() override
        {
                shuttingDown = true;
                for (auto *binding : navigationBindings) {
                        if (binding)
                                weston_binding_destroy(binding);
                }
                protocol.reset();
                if (identityTimer)
                        wl_event_source_remove(identityTimer);
                if (lockFrameTimer)
                        wl_event_source_remove(lockFrameTimer);
                if (pendingIdentity.valid())
                        pendingIdentity.wait();
                seats.clear();
                clients.clear();
                while (!windows.empty())
                        removeWindow(windows.begin()->first);
                for (auto *curtain : curtains)
                        weston_shell_utils_curtain_destroy(curtain);
                if (desktop)
                        weston_desktop_destroy(desktop);
                if (layersInitialized) {
                        weston_layer_fini(&topBarLayer);
                        weston_layer_fini(&notificationLayer);
                        weston_layer_fini(&visibleLayer);
                        weston_layer_fini(&hiddenLayer);
                        weston_layer_fini(&backgroundLayer);
                }
        }

        bool initialize()
        {
                initializeLayers();
                if (!initializeDesktop())
                        return false;
                connectCompositorSignals();
                trackExistingClientsAndSeats();
                updateOutputs();
                initializeControlApi();
                if (!initializeIdentityRefresh() || !initializeLockScreenFrames())
                        return false;
                protocol = std::make_unique<WindowControlServer>(compositor->wl_display, *this);
                if (!protocol->valid())
                        return false;
                if (!initializeNavigation())
                        return false;
                return weston_plugin_api_register(
                               compositor,
                               MOSAIC_WINDOW_MANAGER_CONTROL_API,
                               &control,
                               sizeof(control))
                       >= 0;
        }

private:
        bool initializeNavigation()
        {
                navigationBindings[0] = weston_compositor_add_key_binding(
                        compositor,
                        KEY_HOME,
                        MODIFIER_SUPER,
                        [](weston_keyboard *, const timespec *, std::uint32_t, void *data) {
                                static_cast<WindowManager *>(data)->protocol->notifyHomeRequested();
                        },
                        this);
                navigationBindings[1] = weston_compositor_add_key_binding(
                        compositor,
                        KEY_L,
                        MODIFIER_SUPER,
                        [](weston_keyboard *, const timespec *, std::uint32_t, void *data) {
                                static_cast<WindowManager *>(data)->protocol->notifyLockRequested();
                        },
                        this);
                return navigationBindings[0] && navigationBindings[1];
        }

        void initializeLayers()
        {
                weston_layer_init(&backgroundLayer, compositor);
                weston_layer_init(&visibleLayer, compositor);
                weston_layer_init(&notificationLayer, compositor);
                weston_layer_init(&topBarLayer, compositor);
                weston_layer_init(&hiddenLayer, compositor);
                layersInitialized = true;
                weston_layer_set_position(&backgroundLayer, WESTON_LAYER_POSITION_BACKGROUND);
                weston_layer_set_position(&visibleLayer, WESTON_LAYER_POSITION_FULLSCREEN);
                weston_layer_set_position(&notificationLayer, WESTON_LAYER_POSITION_TOP_UI);
                weston_layer_set_position(&topBarLayer, WESTON_LAYER_POSITION_TOP_UI);
                weston_layer_set_position(&hiddenLayer, WESTON_LAYER_POSITION_HIDDEN);
                weston_layer_unset_position(&hiddenLayer);
        }

        bool initializeDesktop()
        {
                weston_desktop_api api{};
                api.struct_size = sizeof(api);
                api.surface_added = [](weston_desktop_surface *surface, void *data) {
                        static_cast<WindowManager *>(data)->addWindow(surface);
                };
                api.surface_removed = [](weston_desktop_surface *surface, void *data) {
                        static_cast<WindowManager *>(data)->removeWindow(surface);
                };
                api.committed = [](weston_desktop_surface *,
                                   struct weston_coord_surface,
                                   void *data) { static_cast<WindowManager *>(data)->apply(); };
                api.set_parent = [](weston_desktop_surface *surface,
                                    weston_desktop_surface *parent,
                                    void *data) {
                        auto *manager = static_cast<WindowManager *>(data);
                        const auto it = manager->windows.find(surface);
                        if (it != manager->windows.end()) {
                                it->second->parent = parent;
                                manager->apply();
                        }
                };
                api.fullscreen_requested =
                        [](weston_desktop_surface *surface, bool, weston_output *, void *data) {
                                auto *manager = static_cast<WindowManager *>(data);
                                const auto it = manager->windows.find(surface);
                                if (it != manager->windows.end())
                                        it->second->fullscreen.reset();
                                manager->apply();
                        };
                desktop = weston_desktop_create(compositor, &api, this);
                return desktop != nullptr;
        }

        void connectCompositorSignals()
        {
                destroy.connect(&compositor->destroy_signal);
                outputCreated.connect(&compositor->output_created_signal);
                outputMoved.connect(&compositor->output_moved_signal);
                outputResized.connect(&compositor->output_resized_signal);
                outputDestroyed.connect(&compositor->output_destroyed_signal);
                seatCreated.connect(&compositor->seat_created_signal);
                sessionChanged.connect(&compositor->session_signal);
                wl_display_add_client_created_listener(
                        compositor->wl_display, &clientCreated.listener);
        }

        void trackExistingClientsAndSeats()
        {
                wl_client *client;
                wl_client_for_each(client, wl_display_get_client_list(compositor->wl_display))
                        ensureClient(client);
                weston_seat *seat;
                wl_list_for_each(seat, &compositor->seat_list, link) addSeat(seat);
        }

        void initializeControlApi()
        {
                control.context = this;
                control.register_application = [](void *data,
                                                  wl_client *client,
                                                  const char *id,
                                                  std::uint64_t run,
                                                  pid_t pid) {
                        return static_cast<WindowManager *>(data)
                                ->registerApplication(client, id, run, pid);
                };
                control.unregister_application = [](void *data,
                                                    wl_client *client,
                                                    std::uint64_t run) {
                        return static_cast<WindowManager *>(data)->unregisterApplication(client, run);
                };
                control.activate_application = [](void *data, wl_client *client, std::uint64_t run) {
                        return static_cast<WindowManager *>(data)->activateApplication(client, run);
                };
                control.activate_shell = [](void *data, wl_client *client) {
                        return static_cast<WindowManager *>(data)->activateShell(client);
                };
        }

        bool initializeIdentityRefresh()
        {
                identityTimer = wl_event_loop_add_timer(
                        wl_display_get_event_loop(compositor->wl_display),
                        [](void *data) {
                                return static_cast<WindowManager *>(data)->refreshIdentity();
                        },
                        this);
                if (!identityTimer)
                        return false;
                refreshIdentity();
                return true;
        }

        std::optional<InvocationId> authorize(wl_client *client) override
        {
                const auto trusted = clientIdentity(client);
                if (!trusted || !identities.isShell(*trusted) || !shellIdentity)
                        return std::nullopt;
                return shellIdentity->invocation;
        }

        bool initializeLockScreenFrames()
        {
                lockFrameTimer = wl_event_loop_add_timer(
                        wl_display_get_event_loop(compositor->wl_display),
                        [](void *data) {
                                return static_cast<WindowManager *>(data)->dispatchLockScreenFrames();
                        },
                        this);
                return lockFrameTimer != nullptr;
        }

        weston_surface *preparingLockSurface() const
        {
                if (!registeredShell || !policy.allowsHiddenFrameCallbacks(*registeredShell))
                        return nullptr;
                const auto *window = findWindow(*registeredShell);
                if (!window || window->visible)
                        return nullptr;
                auto *surface = window->view->surface;
                return wl_list_empty(&surface->frame_callback_list) ? nullptr : surface;
        }

        void updateLockScreenFrames()
        {
                if (!lockFrameTimer)
                        return;
                const bool needed = preparingLockSurface() != nullptr;
                if (needed == lockFrameTimerActive)
                        return;
                lockFrameTimerActive = needed;
                wl_event_source_timer_update(lockFrameTimer, needed ? lockFrameIntervalMs : 0);
        }

        int dispatchLockScreenFrames()
        {
                auto *surface = preparingLockSurface();
                if (!surface) {
                        lockFrameTimerActive = false;
                        return 0;
                }
                const auto now = std::chrono::steady_clock::now().time_since_epoch();
                const auto timestamp = static_cast<std::uint32_t>(
                        std::chrono::duration_cast<std::chrono::milliseconds>(now).count());
                wl_resource *callback, *next;
                wl_resource_for_each_safe(callback, next, &surface->frame_callback_list)
                {
                        wl_callback_send_done(callback, timestamp);
                        wl_resource_destroy(callback);
                }
                wl_event_source_timer_update(lockFrameTimer, lockFrameIntervalMs);
                return 0;
        }

        bool registerShell(wl_client *client, wl_resource *resource) override
        {
                if (!authorize(client) || wl_resource_get_client(resource) != client)
                        return false;
                auto *surface = static_cast<weston_surface *>(wl_resource_get_user_data(resource));
                for (const auto &[handle, window] : windows) {
                        if (weston_desktop_surface_get_surface(handle) == surface && !window->parent
                            && window->id) {
                                registeredShell = window->id;
                                apply();
                                return true;
                        }
                }
                return false;
        }

        enum class ShellSurface { Notification, TopBar };

        ControlResult registerShellSurface(
                wl_client *client, wl_resource *resource, ShellSurface role)
        {
                if (!registeredShell || !authorize(client) || wl_resource_get_client(resource) != client)
                        return ControlResult::Rejected;
                const auto shell = clientIdentity(client);
                if (!shell)
                        return ControlResult::Rejected;
                for (const auto &[handle, window] : windows) {
                        if (weston_desktop_surface_get_surface(handle)->resource != resource)
                                continue;
                        if (!window->id || window->parent || window->id == registeredShell)
                                return ControlResult::Rejected;
                        const bool accepted
                                = role == ShellSurface::TopBar
                                          ? identities.registerTopBar(*shell, *window->id)
                                          : identities.registerNotification(*shell, *window->id);
                        if (!accepted)
                                return ControlResult::Rejected;
                        apply();
                        return ControlResult::Success;
                }
                return ControlResult::NotReady;
        }

        ControlResult registerNotification(wl_client *client, wl_resource *resource) override
        {
                return registerShellSurface(client, resource, ShellSurface::Notification);
        }

        ControlResult registerTopBar(wl_client *client, wl_resource *resource) override
        {
                return registerShellSurface(client, resource, ShellSurface::TopBar);
        }

        std::uint32_t capabilities() const override
        {
                return MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_LOCK_ENFORCEMENT
                       | MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_GLOBAL_SHORTCUTS;
        }

        std::optional<WindowLockStatus> lockStatus() const override { return policy.lockStatus(); }

        void requestLock() override
        {
                policy.requestLock();
                resetFocus();
                apply();
        }

        ControlResult setLocked(wl_client *client, std::uint32_t generation, bool locked) override
        {
                if (!authorize(client) || !registeredShell)
                        return ControlResult::Rejected;
                const auto *window = findWindow(*registeredShell);
                if (!window || !weston_surface_has_content(window->view->surface)
                    || window->view->surface->width <= 0 || window->view->surface->height <= 0)
                        return ControlResult::NotReady;
                if (!policy.setLocked(generation, locked))
                        return ControlResult::Rejected;
                resetFocus();
                apply();
                return ControlResult::Success;
        }

        bool applicationReady(wl_client *client, std::uint64_t run) override
        {
                const auto trusted = clientIdentity(client);
                const auto application = trusted ? identities.application(*trusted, run)
                                                 : std::nullopt;
                if (!application || !output)
                        return false;
                for (const auto &[handle, window] : windows) {
                        if (!window->id || window->parent)
                                continue;
                        const auto identity = identities.window(*window->id);
                        auto *surface = weston_desktop_surface_get_surface(handle);
                        if (identity && identity->owner == WindowOwner::Application
                            && identity->application == application
                            && weston_surface_has_content(surface) && surface->width > 0
                            && surface->height > 0)
                                return true;
                }
                return false;
        }

        void releaseControl() override
        {
                registeredShell.reset();
                identities.clearNotification();
                identities.clearTopBar();
                policy.requestLock();
                resetFocus();
                apply();
        }

        bool registerApplication(
                wl_client *client, const char *id, std::uint64_t run, pid_t pid) override
        {
                const auto trusted = clientIdentity(client);
                const bool accepted = trusted && id
                                      && identities.registerApplication(*trusted, id, run, pid);
                apply();
                return accepted;
        }

        bool unregisterApplication(wl_client *client, std::uint64_t run) override
        {
                const auto trusted = clientIdentity(client);
                const bool accepted = trusted && identities.unregisterApplication(*trusted, run);
                apply();
                return accepted;
        }

        bool activateApplication(wl_client *client, std::uint64_t run) override
        {
                const auto trusted = clientIdentity(client);
                const auto application = trusted ? identities.application(*trusted, run)
                                                 : std::nullopt;
                if (!application || policy.isLocked() || !applicationReady(client, run))
                        return false;
                if (!policy.activateApplication(*application))
                        return false;
                resetFocus();
                apply();
                return true;
        }

        bool activateShell(wl_client *client) override
        {
                const auto trusted = clientIdentity(client);
                if (!trusted || !identities.isShell(*trusted) || !registeredShell
                    || policy.lockStatus().state == WindowLockState::AwaitingLockScreen)
                        return false;
                policy.activateShell();
                resetFocus();
                apply();
                return true;
        }

        std::optional<ClientId> clientIdentity(wl_client *handle) const
        {
                const auto client = clients.find(handle);
                return client == clients.end() ? std::nullopt : client->second->id;
        }

        std::optional<ClientId> ensureClient(wl_client *handle)
        {
                if (!handle)
                        return std::nullopt;
                if (const auto it = clients.find(handle); it != clients.end())
                        return it->second->id;
                auto client = std::make_unique<Client>();
                client->manager = this;
                client->handle = handle;
                client->id = identities.addClient(wl_client_get_fd(handle));
                wl_client_add_destroy_listener(handle, &client->destroyed.listener);
                const auto id = client->id;
                clients.emplace(handle, std::move(client));
                return id;
        }

        void addSeat(weston_seat *handle)
        {
                if (seats.count(handle))
                        return;
                auto seat = std::make_unique<Seat>();
                seat->manager = this;
                seat->handle = handle;
                seat->destroyed.connect(&handle->destroy_signal);
                seat->capabilities.connect(&handle->updated_caps_signal);
                if (auto *keyboard = weston_seat_get_keyboard(handle))
                        seat->focus.connect(&keyboard->focus_signal);
                seats.emplace(handle, std::move(seat));
                apply();
        }

        void addWindow(weston_desktop_surface *desktopSurface)
        {
                auto *client = weston_desktop_client_get_client(
                        weston_desktop_surface_get_client(desktopSurface));
                const auto connection = ensureClient(client);
                auto *view = weston_desktop_surface_create_view(desktopSurface);
                if (!view)
                        return;
                auto window = std::make_unique<Window>();
                window->manager = this;
                window->desktop = desktopSurface;
                window->view = view;
                const char *appId = weston_desktop_surface_get_app_id(desktopSurface);
                if (connection)
                        window->id = identities.addWindow(*connection, appId ? appId : "");
                weston_desktop_surface_add_metadata_listener(
                        desktopSurface, &window->metadata.listener);
                weston_desktop_surface_set_user_data(desktopSurface, window.get());
                windows.emplace(desktopSurface, std::move(window));
                apply();
        }

        void removeWindow(weston_desktop_surface *surface)
        {
                const auto it = windows.find(surface);
                if (it == windows.end())
                        return;
                auto &window = *it->second;
                auto *resource = weston_desktop_surface_get_surface(surface)->resource;
                window.metadata.disconnect();
                if (window.id) {
                        identities.removeWindow(*window.id);
                        policy.removeWindow(*window.id);
                }
                for (auto &[handle, child] : windows) {
                        if (child->parent == surface)
                                child->parent = nullptr;
                }
                weston_desktop_surface_set_user_data(surface, nullptr);
                weston_desktop_surface_unlink_view(window.view);
                weston_view_destroy(window.view);
                windows.erase(it);
                if (protocol)
                        protocol->shellSurfaceLost(resource);
                apply();
        }

        void updateOutputs(weston_output *excluded = nullptr)
        {
                for (auto *curtain : curtains)
                        weston_shell_utils_curtain_destroy(curtain);
                curtains.clear();
                output = nullptr;
                weston_output *candidate;
                wl_list_for_each(candidate, &compositor->output_list, link)
                {
                        if (candidate == excluded || candidate->width <= 0 || candidate->height <= 0)
                                continue;
                        if (!output)
                                output = candidate;
                        weston_curtain_params params{};
                        params.a = 1.0f;
                        params.pos = candidate->pos;
                        params.width = candidate->width;
                        params.height = candidate->height;
                        params.capture_input = true;
                        auto *curtain = weston_shell_utils_curtain_create(compositor, &params);
                        if (!curtain)
                                continue;
                        weston_view_move_to_layer(curtain->view, &backgroundLayer.view_list);
                        weston_view_set_output(curtain->view, candidate);
                        curtains.push_back(curtain);
                        weston_output_set_ready(candidate);
                }
                policy.setOutput(
                        output ? std::optional<WindowGeometry>(
                                         {static_cast<int>(output->pos.c.x),
                                          static_cast<int>(output->pos.c.y),
                                          output->width,
                                          output->height})
                               : std::nullopt);
                apply();
        }

        int refreshIdentity()
        {
                if (collectIdentityResult()) {
                        authorizeShellClients();
                        apply();
                }
                startIdentityLookupIfNeeded();
                wl_event_source_timer_update(identityTimer, 250);
                return 0;
        }

        bool collectIdentityResult()
        {
                using namespace std::chrono_literals;
                if (!pendingIdentity.valid()
                    || pendingIdentity.wait_for(0ms) != std::future_status::ready)
                        return false;
                try {
                        shellIdentity = pendingIdentity.get();
                } catch (...) {
                        shellIdentity.reset();
                }
                return true;
        }

        void authorizeShellClients()
        {
                for (const auto &[handle, client] : clients) {
                        if (client->id)
                                identities.authorizeShell(*client->id);
                }
        }

        void startIdentityLookupIfNeeded()
        {
                if (!pendingIdentity.valid())
                        pendingIdentity = std::async(std::launch::async, readSystemdShellIdentity);
        }

        void resetFocus()
        {
                for (auto &[handle, seat] : seats)
                        seat->focused.reset();
        }

        bool allowedFocus(weston_surface *surface,
                          std::optional<WindowId> requiredWindow = std::nullopt) const
        {
                if (!surface)
                        return false;
                surface = weston_surface_get_main_surface(surface);
                if (!weston_surface_is_desktop_surface(surface))
                        return false;
                auto *desktopSurface = weston_surface_get_desktop_surface(surface);
                while (desktopSurface) {
                        const auto it = windows.find(desktopSurface);
                        if (it != windows.end())
                                return it->second->visible
                                       && (!requiredWindow || it->second->id == requiredWindow);
                        desktopSurface = weston_desktop_surface_get_parent(desktopSurface);
                }
                return false;
        }

        void clearHiddenInput(Seat &seat)
        {
                if (auto *pointer = weston_seat_get_pointer(seat.handle);
                    pointer && pointer->focus && !allowedFocus(pointer->focus->surface)) {
                        weston_seat_break_desktop_grabs(seat.handle);
                        weston_pointer_clear_focus(pointer);
                }
                if (auto *touch = weston_seat_get_touch(seat.handle);
                    touch && touch->focus && !allowedFocus(touch->focus->surface)) {
                        weston_seat_break_desktop_grabs(seat.handle);
                        weston_touch_set_focus(touch, nullptr);
                }
        }

        void applyFocus(Seat &seat)
        {
                auto *keyboard = weston_seat_get_keyboard(seat.handle);
                if (!keyboard)
                        return;
                const auto requiredWindow = focusedWindow == identities.notificationWindow()
                                                    ? identities.notificationWindow() : std::nullopt;
                const auto barId = identities.topBarWindow();
                const auto *bar = barId ? findWindow(*barId) : nullptr;
                const bool barHasFocus = bar && keyboard->focus
                                         && weston_surface_get_main_surface(keyboard->focus)
                                                    == bar->view->surface;
                if (!barHasFocus && seat.focused == focusedWindow
                    && allowedFocus(keyboard->focus, requiredWindow))
                        return;
                const bool previous = applying;
                applying = true;
                weston_seat_break_desktop_grabs(seat.handle);
                Window *target = nullptr;
                for (auto &[handle, window] : windows) {
                        if (compositor->session_active && window->id == focusedWindow
                            && window->visible)
                                target = window.get();
                }
                if (target)
                        weston_view_activate_input(
                                target->view, seat.handle, WESTON_ACTIVATE_FLAG_NONE);
                else
                        weston_seat_set_keyboard_focus(seat.handle, nullptr);
                seat.focused = focusedWindow;
                applying = previous;
        }

        void apply()
        {
                if (shuttingDown || applying)
                        return;
                applying = true;
                updatePolicyWindows();
                applyWindowPlacements();
                for (auto &[handle, seat] : seats) {
                        clearHiddenInput(*seat);
                        applyFocus(*seat);
                }
                updateLockScreenFrames();
                weston_compositor_schedule_repaint(compositor);
                applying = false;
                if (protocol)
                        protocol->scheduleSynchronize();
        }

        std::optional<WindowIdentity> updateWindowIdentity(Window &window)
        {
                std::optional<WindowId> parent;
                if (window.parent) {
                        const auto ancestor = windows.find(window.parent);
                        if (ancestor != windows.end())
                                parent = ancestor->second->id;
                }
                const auto role = window.parent ? WindowRole::Dialog : WindowRole::Primary;
                const bool valid = (!window.parent || parent.has_value())
                                   && identities.setRelationship(*window.id, role, parent);
                const char *appId = weston_desktop_surface_get_app_id(window.desktop);
                identities.setAppId(*window.id, appId ? appId : "");
                auto identity = identities.window(*window.id);
                if (identity && !valid)
                        identity->owner = WindowOwner::Unassigned;
                if (identity && identity->owner == WindowOwner::Shell
                    && window.id != identities.topBarWindow()
                    && window.id != identities.notificationWindow()
                    && (!registeredShell || !belongsToRegisteredShell(window)))
                        identity->owner = WindowOwner::Unassigned;
                return identity;
        }

        bool belongsToRegisteredShell(const Window &window) const
        {
                auto *candidate = &window;
                for (std::size_t depth = 0; depth < windows.size(); ++depth) {
                        if (candidate->id == registeredShell)
                                return true;
                        const auto parent = windows.find(candidate->parent);
                        if (parent == windows.end())
                                return false;
                        candidate = parent->second.get();
                }
                return false;
        }

        void updatePolicyWindows()
        {
                for (auto &[handle, window] : windows)
                        updatePolicyWindow(*window);
        }

        void updatePolicyWindow(Window &window)
        {
                if (!window.id)
                        return;
                const auto identity = updateWindowIdentity(window);
                if (!identity) {
                        policy.removeWindow(*window.id);
                        window.visible = false;
                        moveWindowToLayer(window, hiddenLayer);
                        setWindowActivated(window, false);
                        return;
                }
                const auto geometry = weston_desktop_surface_get_geometry(window.desktop);
                auto *surface = weston_desktop_surface_get_surface(window.desktop);
                const bool ready = weston_surface_has_content(surface) && surface->width > 0
                                   && surface->height > 0;
                policy.updateWindow(
                        *window.id,
                        {*identity,
                         geometry.width,
                         geometry.height,
                         ready,
                         window.id == identities.notificationWindow(),
                         window.id == identities.topBarWindow()});
        }

        Window *findWindow(WindowId id) const
        {
                for (const auto &[handle, window] : windows) {
                        if (window->id == id)
                                return window.get();
                }
                return nullptr;
        }

        void applyWindowPlacements()
        {
                const auto placements = policy.placements();
                focusedWindow.reset();
                for (const auto &placement : placements) {
                        auto *window = findWindow(placement.id);
                        if (!window)
                                continue;
                        applyWindowPlacement(*window, placement);
                        if (placement.focused)
                                focusedWindow = placement.id;
                }
        }

        weston_layer &windowLayer(const Window &window)
        {
                if (window.id == identities.topBarWindow())
                        return topBarLayer;
                if (window.id == identities.notificationWindow())
                        return notificationLayer;
                return visibleLayer;
        }

        void applyWindowPlacement(Window &window, const WindowPlacement &placement)
        {
                configureWindow(window, placement);
                positionWindow(window, placement.geometry);
                window.visible = placement.visible;
                mapWindowContent(window);
                moveWindowToLayer(window, placement.visible ? windowLayer(window) : hiddenLayer);
                setWindowActivated(window, placement.focused);
        }

        void configureWindow(Window &window, const WindowPlacement &placement)
        {
                const bool notification = identities.notificationWindow() && window.id == identities.notificationWindow();
                const bool fullscreen = placement.fullscreen;
                if (window.fullscreen != fullscreen) {
                        weston_desktop_surface_set_fullscreen(window.desktop, fullscreen);
                        window.fullscreen = fullscreen;
                }
                // A zero configure size lets the notification client choose its card size
                auto geometry = placement.geometry;
                if (notification && output) {
                        const auto content = weston_desktop_surface_get_geometry(window.desktop);
                        const auto area = policy.workArea();
                        geometry.width = content.width > area.width ? area.width : 0;
                        geometry.height = content.height > area.height ? area.height : 0;
                }
                if ((notification || (geometry.width > 0 && geometry.height > 0))
                    && (window.configuredWidth != geometry.width
                        || window.configuredHeight != geometry.height)) {
                        weston_desktop_surface_set_size(
                                window.desktop, geometry.width, geometry.height);
                        window.configuredWidth = geometry.width;
                        window.configuredHeight = geometry.height;
                }
        }

        void positionWindow(Window &window, const WindowGeometry &geometry)
        {
                const auto content = weston_desktop_surface_get_geometry(window.desktop);
                weston_coord_global position{};
                position.c.x = geometry.x - content.x;
                position.c.y = geometry.y - content.y;
                weston_view_set_position(window.view, position);
                if (output) {
                        const auto bounds = window.id == identities.topBarWindow()
                                                    ? geometry
                                                    : policy.workArea();
                        weston_view_set_mask(
                                window.view,
                                static_cast<int>(bounds.x - position.c.x),
                                static_cast<int>(bounds.y - position.c.y),
                                bounds.width,
                                bounds.height);
                }
                weston_view_set_output(window.view, output);
        }

        void mapWindowContent(Window &window)
        {
                auto *surface = weston_desktop_surface_get_surface(window.desktop);
                if (weston_surface_has_content(surface) && !weston_surface_is_mapped(surface))
                        weston_surface_map(surface);
        }

        void moveWindowToLayer(Window &window, weston_layer &layer)
        {
                weston_view_move_to_layer(window.view, &layer.view_list);
                weston_desktop_surface_propagate_layer(window.desktop);
        }

        void setWindowActivated(Window &window, bool activated)
        {
                if (window.activated == activated)
                        return;
                weston_desktop_surface_set_activated(window.desktop, activated);
                window.activated = activated;
        }

        weston_compositor *compositor;
        std::optional<ShellIdentity> shellIdentity;
        WindowIdentityRegistry identities;
        WindowPolicy policy;
        std::unique_ptr<WindowControlServer> protocol;
        std::array<weston_binding *, 2> navigationBindings{};
        std::optional<WindowId> registeredShell;
        weston_desktop *desktop = nullptr;
        weston_output *output = nullptr;
        weston_layer backgroundLayer{}, visibleLayer{}, notificationLayer{}, topBarLayer{},
                hiddenLayer{};
        std::map<wl_client *, std::unique_ptr<Client>> clients;
        std::map<weston_desktop_surface *, std::unique_ptr<Window>> windows;
        std::map<weston_seat *, std::unique_ptr<Seat>> seats;
        std::vector<weston_curtain *> curtains;
        std::optional<WindowId> focusedWindow;
        std::future<std::optional<ShellIdentity>> pendingIdentity;
        wl_event_source *identityTimer = nullptr;
        wl_event_source *lockFrameTimer = nullptr;
        static constexpr int lockFrameIntervalMs = 16;
        mosaic_window_manager_control_api control{};
        bool layersInitialized = false;
        bool applying = false;
        bool shuttingDown = false;
        bool lockFrameTimerActive = false;
        Listener destroy{this, [](void *data, void *) {
                                 delete static_cast<WindowManager *>(data);
                         }};
        Listener clientCreated{this, [](void *data, void *client) {
                                       static_cast<WindowManager *>(data)->ensureClient(
                                               static_cast<wl_client *>(client));
                               }};
        Listener outputCreated{this, [](void *data, void *) {
                                       static_cast<WindowManager *>(data)->updateOutputs();
                               }};
        Listener outputMoved{this, [](void *data, void *) {
                                     static_cast<WindowManager *>(data)->updateOutputs();
                             }};
        Listener outputResized{this, [](void *data, void *) {
                                       static_cast<WindowManager *>(data)->updateOutputs();
                               }};
        Listener outputDestroyed{this, [](void *data, void *output) {
                                         static_cast<WindowManager *>(data)->updateOutputs(
                                                 static_cast<weston_output *>(output));
                                 }};
        Listener seatCreated{this, [](void *data, void *seat) {
                                     static_cast<WindowManager *>(data)->addSeat(
                                             static_cast<weston_seat *>(seat));
                             }};
        Listener sessionChanged{this, [](void *data, void *) {
                                        auto *manager = static_cast<WindowManager *>(data);
                                        manager->resetFocus();
                                        manager->apply();
                                }};
};

}
}

extern "C" WL_EXPORT int wet_shell_init(weston_compositor *compositor, int *, char *[])
{
        if (weston_plugin_api_get(
                    compositor,
                    MOSAIC_WINDOW_MANAGER_CONTROL_API,
                    sizeof(mosaic_window_manager_control_api)))
                return 0;
        try {
                auto manager = std::make_unique<mosaic::WindowManager>(compositor);
                if (!manager->initialize())
                        return -1;
                manager.release();
                return 0;
        } catch (const std::exception &error) {
                weston_log("Mosaic window manager initialization failed: %s\n", error.what());
                return -1;
        }
}
