#include "WindowControlClient.h"

#include <algorithm>
#include <limits>
#include <utility>
#include <QApplication>
#include <QBackingStore>
#include <QElapsedTimer>
#include <QMap>
#include <QPointer>
#include <QTimer>
#include <QWidget>
#include <QWindow>

#ifdef MOSAIC_WAYLAND_CONTROL
#include "mosaic-window-manager-v1-client-protocol.h"
#include <wayland-client.h>
#include <QPlatformSurfaceEvent>
#include <QWaylandClientExtension>
#include <qpa/qplatformwindow.h>
#include <qpa/qplatformwindow_p.h>
#endif

class WindowControlClient::Private
{
public:
        explicit Private(WindowControlClient &owner)
                : q(owner)
        {
#ifdef MOSAIC_WAYLAND_CONTROL
                retry.setInterval(50);
                QObject::connect(&retry, &QTimer::timeout, &q, [this] { advance(); });
#endif
        }

        ~Private()
        {
#ifdef MOSAIC_WAYLAND_CONTROL
                cancelRequests();
                if (control)
                        mosaic_window_manager_v1_destroy(control);
#endif
        }

        void changeMode(Mode next)
        {
                mode = next;
                emit q.modeChanged(next);
        }

        void fail(const QString &message)
        {
                if (mode == Mode::Failed)
                        return;
#ifdef MOSAIC_WAYLAND_CONTROL
                retry.stop();
                cancelRequests();
                if (control) {
                        mosaic_window_manager_v1_destroy(control);
                        control = nullptr;
                }
#endif
                changeMode(Mode::Failed);
                emit q.errorOccurred(message);
        }

        WindowControlClient &q;
        Mode mode = Mode::Discovering;
        QPointer<QWidget> window;

#ifdef MOSAIC_WAYLAND_CONTROL
        class Extension : public QWaylandClientExtension
        {
        public:
                explicit Extension(Private &owner)
                        : QWaylandClientExtension(3)
                        , owner(owner)
                {}
                const wl_interface *extensionInterface() const override
                {
                        return &mosaic_window_manager_v1_interface;
                }
                void bind(wl_registry *registry, int id, int version) override
                {
                        owner.bind(registry, id, version);
                }
                void discover() { initialize(); }
                Private &owner;
        };

        enum class Action { Lock, Register, Unregister, Activate, Shell, Notification, TopBar };

        struct Request
        {
                Action action;
                quint32 generation = 0;
                bool locked = false;
                QString applicationId{};
                quint64 runId = 0;
                qint64 processId = 0;
                bool sent = false;
                bool accepted = false;
                QElapsedTimer elapsed{};
        };

        std::unique_ptr<Extension> extension;
        mosaic_window_manager_v1 *control = nullptr;
        wl_display *display = nullptr;
        wl_surface *registeredSurface = nullptr;
        wl_callback *barrier = nullptr;
        QTimer retry;
        QElapsedTimer startup;
        quint32 lastSerial = 0;
        quint32 registrationSerial = 0;
        quint32 generation = 0;
        LockState lockState = LockState::AwaitingLockScreen;
        bool capabilitiesKnown = false;
        bool registered = false;
        bool watchingSurface = false;
        QMap<quint32, Request> requests;
        quint32 lockSerial = 0;
        struct ShellSurface
        {
                Action action;
                QPointer<QWidget> widget{};
                QPointer<QWindow> handle{};
                QPointer<QObject> roleSource{};
                quint32 serial = 0;
                bool registered = false;
        };
        ShellSurface notification{Action::Notification};
        ShellSurface topBar{Action::TopBar};

        void forgetSurface(ShellSurface &surface)
        {
                requests.remove(surface.serial);
                surface.serial = 0;
                surface.registered = false;
        }

        void registerSurface(ShellSurface &surface)
        {
                if (surface.widget && surface.widget->isVisible() && !surface.registered
                    && !surface.serial)
                        surface.serial = enqueue(Request{surface.action});
        }

        void watchSurfaceRole(ShellSurface &surface)
        {
                using WaylandWindow = QNativeInterface::Private::QWaylandWindow;
                auto *native = surface.handle->nativeInterface<WaylandWindow>();
                if (!native || surface.roleSource == native)
                        return;
                surface.roleSource = native;
                QObject::connect(native, &WaylandWindow::surfaceRoleCreated, &q, [this, &surface] {
                        registerSurface(surface);
                });
                QObject::connect(native, &WaylandWindow::surfaceRoleDestroyed, &q, [this, &surface] {
                        forgetSurface(surface);
                });
        }

        void startSurface(ShellSurface &surface)
        {
                const bool supported = surface.action == Action::TopBar
                                               ? q.supportsTopBar()
                                               : q.supportsNotificationOverlay();
                if (!surface.widget || !supported)
                        return;
                surface.widget->winId();
                surface.handle = surface.widget->windowHandle();
                if (!surface.handle)
                        return;
                surface.handle->installEventFilter(&q);
                watchSurfaceRole(surface);
                registerSurface(surface);
        }

        void surfaceEvent(ShellSurface &surface, QPlatformSurfaceEvent *event)
        {
                if (event->surfaceEventType() == QPlatformSurfaceEvent::SurfaceCreated) {
                        watchSurfaceRole(surface);
                        registerSurface(surface);
                } else {
                        forgetSurface(surface);
                }
        }

        quint32 nextSerial()
        {
                if (lastSerial == std::numeric_limits<quint32>::max()) {
                        fail(QStringLiteral("Window control request serial exhausted"));
                        return 0;
                }
                return ++lastSerial;
        }

        wl_surface *surface()
        {
                auto *handle = window ? window->windowHandle() : nullptr;
                auto *native = handle ? handle->nativeInterface<
                                                QNativeInterface::Private::QWaylandWindow>()
                                      : nullptr;
                if (!native)
                        return nullptr;
                if (!watchingSurface) {
                        watchingSurface = true;
                        QObject::connect(
                                native,
                                &QNativeInterface::Private::QWaylandWindow::surfaceDestroyed,
                                &q,
                                [this] { fail(QStringLiteral("Shell surface destroyed")); });
                        QObject::connect(
                                native,
                                &QNativeInterface::Private::QWaylandWindow::surfaceRoleDestroyed,
                                &q,
                                [this] { fail(QStringLiteral("Shell surface role destroyed")); });
                }
                return native->surface();
        }

        void cancelLockRequest()
        {
                if (barrier) {
                        wl_callback_destroy(barrier);
                        barrier = nullptr;
                }
                requests.remove(lockSerial);
                lockSerial = 0;
        }

        void cancelRequests()
        {
                cancelLockRequest();
                requests.clear();
        }

        quint32 enqueue(Request request, bool immediate = true)
        {
                if (mode != Mode::Managed)
                        return 0;
                const auto serial = nextSerial();
                if (!serial)
                        return 0;
                if (!request.elapsed.isValid())
                        request.elapsed.start();
                requests.insert(serial, std::move(request));
                retry.start();
                if (immediate)
                        QTimer::singleShot(0, &q, [this] { advance(); });
                return serial;
        }

        void sendRequest(quint32 serial)
        {
                auto request = requests.find(serial);
                if (mode != Mode::Managed || request == requests.end() || request->sent)
                        return;
                request->sent = true;
                const auto high = quint32(request->runId >> 32);
                const auto low = quint32(request->runId);
                switch (request->action) {
                case Action::Lock:
                        mosaic_window_manager_v1_set_locked(
                                control, serial, request->generation, request->locked);
                        break;
                case Action::Notification:
                case Action::TopBar: {
                        auto &surface = request->action == Action::TopBar ? topBar : notification;
                        auto *native = surface.handle
                                               ? surface.handle->nativeInterface<
                                                         QNativeInterface::Private::QWaylandWindow>()
                                               : nullptr;
                        if (!native || !native->surface()) {
                                forgetSurface(surface);
                                return;
                        }
                        if (surface.action == Action::TopBar)
                                mosaic_window_manager_v1_register_top_bar(
                                        control, serial, native->surface());
                        else
                                mosaic_window_manager_v1_register_notification(
                                        control, serial, native->surface());
                        break;
                }
                case Action::Register:
                        mosaic_window_manager_v1_register_application(
                                control,
                                serial,
                                request->applicationId.toUtf8().constData(),
                                high,
                                low,
                                quint32(request->processId));
                        break;
                case Action::Unregister:
                        mosaic_window_manager_v1_unregister_application(control, serial, high, low);
                        break;
                case Action::Activate:
                        mosaic_window_manager_v1_activate_application(control, serial, high, low);
                        break;
                case Action::Shell:
                        mosaic_window_manager_v1_activate_shell(control, serial);
                        break;
                }
                wl_display_flush(display);
        }

        bool commitLockScreen()
        {
                if (!window || !window->isVisible() || surface() != registeredSurface)
                        return false;
                auto *handle = window->windowHandle();
                if (!handle || !handle->handle() || !handle->handle()->isExposed()
                    || handle->surfaceType() != QSurface::RasterSurface)
                        return false;
                window->repaint();
                QCoreApplication::sendPostedEvents(window, QEvent::UpdateRequest);
                auto *store = window->backingStore();
                if (!store || store->size().isEmpty() || !handle->handle()->isExposed())
                        return false;
                store->flush(QRegion(window->rect()), handle);
                return true;
        }

        void advanceRegistration()
        {
                if (startup.hasExpired(10000)) {
                        fail(QStringLiteral("Shell window registration timed out"));
                        return;
                }
                if (!control || !capabilitiesKnown || registrationSerial)
                        return;
                auto *current = surface();
                if (!current)
                        return;
                registeredSurface = current;
                registrationSerial = nextSerial();
                if (!registrationSerial)
                        return;
                mosaic_window_manager_v1_register_shell(control, registrationSerial, current);
                wl_display_flush(display);
        }

        void finishRequest(quint32 serial, Result result)
        {
                const auto request = requests.constFind(serial);
                if (request == requests.cend())
                        return;
                const auto pending = *request;
                if (pending.action == Action::Notification || pending.action == Action::TopBar) {
                        finishSurfaceRegistration(pending, result);
                } else if (pending.action == Action::Lock) {
                        cancelLockRequest();
                        const QString message
                                = result == Result::TimedOut
                                          ? QStringLiteral("Compositor lock transition timed out")
                                          : QStringLiteral(
                                                    "Compositor rejected lock transition (%1)")
                                                    .arg(int(result));
                        emit q.requestFailed(serial, pending.generation, message);
                } else {
                        requests.remove(serial);
                        emit q.requestFinished(serial, result);
                }
        }

        void finishSurfaceRegistration(const Request &pending, Result result)
        {
                auto &surface = pending.action == Action::TopBar ? topBar : notification;
                forgetSurface(surface);
                surface.registered = result == Result::Success;
                if (result == Result::NotReady && !pending.elapsed.hasExpired(5000)) {
                        Request retryRequest{pending.action};
                        retryRequest.elapsed = pending.elapsed;
                        surface.serial = enqueue(std::move(retryRequest), false);
                } else if (!surface.registered) {
                        const auto name = surface.action == Action::TopBar
                                                  ? QStringLiteral("Top bar")
                                                  : QStringLiteral("Notification");
                        if (result == Result::TimedOut || result == Result::NotReady)
                                fail(QStringLiteral("%1 surface registration timed out").arg(name));
                        else
                                fail(QStringLiteral(
                                             "Compositor rejected %1 surface registration (%2)")
                                             .arg(name.toLower())
                                             .arg(int(result)));
                }
        }

        void waitForLockScreenCommit()
        {
                barrier = wl_display_sync(display);
                static const wl_callback_listener listener{
                        [](void *data, wl_callback *callback, quint32) {
                                auto &self = from(data);
                                wl_callback_destroy(callback);
                                self.barrier = nullptr;
                                self.sendRequest(self.lockSerial);
                                self.advanceRequests();
                        }};
                wl_callback_add_listener(barrier, &listener, this);
                wl_display_flush(display);
        }

        void advanceRequests()
        {
                const auto serials = requests.keys();
                for (const auto serial : serials) {
                        auto request = requests.constFind(serial);
                        if (mode != Mode::Managed || request == requests.cend())
                                continue;
                        if (request->elapsed.hasExpired(5000)) {
                                finishRequest(serial, Result::TimedOut);
                                continue;
                        }
                        if (request->sent)
                                continue;
                        if (request->action == Action::Lock && request->locked) {
                                if (!barrier && commitLockScreen())
                                        waitForLockScreenCommit();
                                return;
                        }
                        sendRequest(serial);
                }
                if (requests.isEmpty())
                        retry.stop();
        }

        void advance()
        {
                if (mode == Mode::Failed || mode == Mode::Desktop)
                        return;
                if (!registered)
                        advanceRegistration();
                else
                        advanceRequests();
        }

        void handleRegistrationResult(quint32 status)
        {
                registrationSerial = 0;
                if (status == MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS) {
                        registered = true;
                        changeMode(Mode::Managed);
                        startSurface(notification);
                        startSurface(topBar);
                } else if (
                        status != MOSAIC_WINDOW_MANAGER_V1_STATUS_UNAUTHORIZED
                        && status != MOSAIC_WINDOW_MANAGER_V1_STATUS_REJECTED) {
                        fail(QStringLiteral("Shell window registration rejected"));
                }
        }

        void handleResult(quint32 serial, quint32 status)
        {
                if (serial == registrationSerial) {
                        handleRegistrationResult(status);
                        return;
                }
                if (status > MOSAIC_WINDOW_MANAGER_V1_STATUS_REVOKED) {
                        fail(QStringLiteral("Invalid compositor request result"));
                        return;
                }
                auto request = requests.find(serial);
                if (request == requests.end())
                        return;
                if (request->action == Action::Lock
                    && status == MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS) {
                        request->accepted = true;
                } else {
                        finishRequest(serial, static_cast<Result>(status));
                }
        }

        void handleCapabilities(quint32 flags)
        {
                if (!(flags & MOSAIC_WINDOW_MANAGER_V1_CAPABILITY_LOCK_ENFORCEMENT)) {
                        fail(QStringLiteral("Compositor does not support lock enforcement"));
                        return;
                }
                capabilitiesKnown = true;
                advance();
        }

        void handleAuthorization(wl_array *invocation)
        {
                if (invocation->size != 16)
                        fail(QStringLiteral("Invalid shell invocation identity"));
        }

        void handleLockApplied(quint32 serial, quint32 locked)
        {
                const auto request = requests.constFind(serial);
                if (serial != lockSerial || request == requests.cend() || !request->accepted
                    || locked > 1 || request->locked != bool(locked))
                        return;
                const auto expected = locked ? LockState::Locked : LockState::Unlocked;
                if (lockState != expected)
                        return;
                cancelLockRequest();
                emit q.lockApplied(serial, generation, locked);
        }

        void handleLockState(quint32 nextGeneration, quint32 state)
        {
                if (!nextGeneration || state > MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_UNLOCKED) {
                        fail(QStringLiteral("Invalid compositor lock state"));
                        return;
                }
                if (nextGeneration != generation
                    && state == MOSAIC_WINDOW_MANAGER_V1_LOCK_STATE_AWAITING_LOCK_SCREEN)
                        cancelLockRequest();
                generation = nextGeneration;
                lockState = static_cast<LockState>(state);
                emit q.lockStateChanged(generation, lockState);
        }

        void handleApplicationWindow(quint32 high, quint32 low, quint32 state)
        {
                const auto runId = (quint64(high) << 32) | low;
                if (!runId || state > MOSAIC_WINDOW_MANAGER_V1_WINDOW_STATE_REMOVED) {
                        fail(QStringLiteral("Invalid application window state"));
                        return;
                }
                emit q.applicationWindowChanged(runId, static_cast<WindowState>(state));
        }

        static Private &from(void *data) { return *static_cast<Private *>(data); }

        static const mosaic_window_manager_v1_listener &controlListener()
        {
                static const mosaic_window_manager_v1_listener listener{
                        [](void *data, mosaic_window_manager_v1 *, quint32 flags) {
                                from(data).handleCapabilities(flags);
                        },
                        [](void *data, mosaic_window_manager_v1 *, wl_array *invocation) {
                                from(data).handleAuthorization(invocation);
                        },
                        [](void *data, mosaic_window_manager_v1 *, quint32 serial, quint32 status) {
                                from(data).handleResult(serial, status);
                        },
                        [](void *data,
                           mosaic_window_manager_v1 *,
                           quint32 high,
                           quint32 low,
                           quint32 state) { from(data).handleApplicationWindow(high, low, state); },
                        [](void *data, mosaic_window_manager_v1 *, quint32) {
                                from(data).fail(QStringLiteral("Compositor revoked shell control"));
                        },
                        [](void *data, mosaic_window_manager_v1 *, quint32 serial, quint32 locked) {
                                from(data).handleLockApplied(serial, locked);
                        },
                        [](void *data, mosaic_window_manager_v1 *) {
                                emit from(data).q.homeRequested();
                        },
                        [](void *data, mosaic_window_manager_v1 *) {
                                emit from(data).q.lockRequested();
                        },
                        [](void *data,
                           mosaic_window_manager_v1 *,
                           quint32 generation,
                           quint32 state) { from(data).handleLockState(generation, state); }};
                return listener;
        }

        void bind(wl_registry *registry, int id, int version)
        {
                control = static_cast<mosaic_window_manager_v1 *>(wl_registry_bind(
                        registry, id, &mosaic_window_manager_v1_interface, std::min(version, 3)));
                mosaic_window_manager_v1_add_listener(control, &controlListener(), this);
        }
#endif
};

WindowControlClient::WindowControlClient(QObject *parent)
        : QObject(parent)
        , d(std::make_unique<Private>(*this))
{}

WindowControlClient::~WindowControlClient() = default;

bool WindowControlClient::supportsNotificationOverlay() const
{
#ifdef MOSAIC_WAYLAND_CONTROL
        return d->mode == Mode::Managed && d->control
               && mosaic_window_manager_v1_get_version(d->control) >= 2;
#else
        return false;
#endif
}

bool WindowControlClient::supportsTopBar() const
{
#ifdef MOSAIC_WAYLAND_CONTROL
        return d->mode == Mode::Managed && d->control
               && mosaic_window_manager_v1_get_version(d->control) >= 3;
#else
        return false;
#endif
}

bool WindowControlClient::eventFilter(QObject *object, QEvent *event)
{
#ifdef MOSAIC_WAYLAND_CONTROL
        if (event->type() == QEvent::PlatformSurface) {
                auto *surfaceEvent = static_cast<QPlatformSurfaceEvent *>(event);
                if (object == d->notification.handle)
                        d->surfaceEvent(d->notification, surfaceEvent);
                else if (object == d->topBar.handle)
                        d->surfaceEvent(d->topBar, surfaceEvent);
        }
#endif
        return QObject::eventFilter(object, event);
}

void WindowControlClient::start(QWidget &window, QWidget &notification, QWidget *topBar)
{
#ifdef MOSAIC_WAYLAND_CONTROL
        d->notification.widget = &notification;
        d->topBar.widget = topBar;
#else
        Q_UNUSED(notification);
        Q_UNUSED(topBar);
#endif
        d->window = &window;
        if (!QGuiApplication::platformName().startsWith(QStringLiteral("wayland"))) {
                d->changeMode(Mode::Desktop);
                return;
        }
#ifdef MOSAIC_WAYLAND_CONTROL
        auto *native = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
        if (!native) {
                d->fail(QStringLiteral("Qt Wayland display unavailable"));
                return;
        }
        d->display = native->display();
        d->startup.start();
        d->extension = std::make_unique<Private::Extension>(*d);
        connect(d->extension.get(), &QWaylandClientExtension::activeChanged, this, [this] {
                if (!d->extension->isActive()) {
                        d->fail(QStringLiteral("Window control protocol removed"));
                } else {
                        if (d->mode == Mode::Desktop) {
                                d->changeMode(Mode::Discovering);
                                d->startup.restart();
                        }
                        d->retry.start();
                }
        });
        d->extension->discover();
        if (!d->extension->isActive())
                d->changeMode(Mode::Desktop);
#else
        d->fail(QStringLiteral("This build has no Wayland window control support"));
#endif
}

quint32 WindowControlClient::setLocked(quint32 generation, bool locked)
{
#ifdef MOSAIC_WAYLAND_CONTROL
        if (d->mode != Mode::Managed || generation != d->generation)
                return 0;
        d->cancelLockRequest();
        Private::Request request{Private::Action::Lock};
        request.generation = generation;
        request.locked = locked;
        d->lockSerial = d->enqueue(std::move(request));
        return d->lockSerial;
#else
        Q_UNUSED(generation);
        Q_UNUSED(locked);
        return 0;
#endif
}

quint32 WindowControlClient::registerApplication(const QString &id, quint64 runId, qint64 processId)
{
#ifdef MOSAIC_WAYLAND_CONTROL
        if (id.isEmpty() || id.contains(QChar::Null) || !runId || processId <= 1
            || processId > std::numeric_limits<qint32>::max())
                return 0;
        Private::Request request{Private::Action::Register};
        request.applicationId = id;
        request.runId = runId;
        request.processId = processId;
        return d->enqueue(std::move(request));
#else
        Q_UNUSED(id);
        Q_UNUSED(runId);
        Q_UNUSED(processId);
        return 0;
#endif
}

quint32 WindowControlClient::unregisterApplication(quint64 runId)
{
#ifdef MOSAIC_WAYLAND_CONTROL
        if (!runId)
                return 0;
        Private::Request request{Private::Action::Unregister};
        request.runId = runId;
        return d->enqueue(std::move(request));
#else
        Q_UNUSED(runId);
        return 0;
#endif
}

quint32 WindowControlClient::activateApplication(quint64 runId)
{
#ifdef MOSAIC_WAYLAND_CONTROL
        if (!runId)
                return 0;
        Private::Request request{Private::Action::Activate};
        request.runId = runId;
        return d->enqueue(std::move(request));
#else
        Q_UNUSED(runId);
        return 0;
#endif
}

quint32 WindowControlClient::activateShell()
{
#ifdef MOSAIC_WAYLAND_CONTROL
        return d->enqueue(Private::Request{Private::Action::Shell});
#else
        return 0;
#endif
}

void WindowControlClient::releaseControl()
{
        d->fail(QStringLiteral("Window control session closed"));
}
