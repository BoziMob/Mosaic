#include "WindowControlClient.h"

#include <limits>
#include <optional>
#include <QApplication>
#include <QBackingStore>
#include <QElapsedTimer>
#include <QPointer>
#include <QTimer>
#include <QWidget>
#include <QWindow>

#ifdef MOSAIC_WAYLAND_CONTROL
#include "mosaic-window-manager-v1-client-protocol.h"
#include <wayland-client.h>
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
                cancelOperation();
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
                cancelOperation();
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
                        : QWaylandClientExtension(1)
                        , owner(owner)
                {}
                const wl_interface *extensionInterface() const override
                {
                        return &mosaic_window_manager_v1_interface;
                }
                void bind(wl_registry *registry, int id, int) override { owner.bind(registry, id); }
                void discover() { initialize(); }
                Private &owner;
        };

        struct Operation
        {
                quint32 serial;
                quint32 generation;
                bool locked;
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
        std::optional<Operation> operation;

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

        void cancelOperation()
        {
                if (barrier) {
                        wl_callback_destroy(barrier);
                        barrier = nullptr;
                }
                operation.reset();
        }

        void sendOperation()
        {
                if (!operation || operation->generation != generation || mode != Mode::Managed)
                        return;
                operation->sent = true;
                mosaic_window_manager_v1_set_locked(
                        control, operation->serial, operation->generation, operation->locked);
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

        void failOperation(const QString &message)
        {
                const auto pending = *operation;
                cancelOperation();
                emit q.requestFailed(pending.serial, pending.generation, message);
        }

        void waitForLockScreenCommit()
        {
                barrier = wl_display_sync(display);
                static const wl_callback_listener listener{
                        [](void *data, wl_callback *callback, quint32) {
                                auto &self = from(data);
                                wl_callback_destroy(callback);
                                self.barrier = nullptr;
                                self.sendOperation();
                        }};
                wl_callback_add_listener(barrier, &listener, this);
                wl_display_flush(display);
        }

        void advanceOperation()
        {
                if (!operation) {
                        retry.stop();
                        return;
                }
                if (operation->elapsed.hasExpired(5000)) {
                        failOperation(QStringLiteral("Compositor lock transition timed out"));
                        return;
                }
                if (operation->sent || barrier)
                        return;
                if (!operation->locked)
                        sendOperation();
                else if (commitLockScreen())
                        waitForLockScreenCommit();
        }

        void advance()
        {
                if (mode == Mode::Failed || mode == Mode::Desktop)
                        return;
                if (!registered)
                        advanceRegistration();
                else
                        advanceOperation();
        }

        void handleRegistrationResult(quint32 status)
        {
                registrationSerial = 0;
                if (status == MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS) {
                        registered = true;
                        changeMode(Mode::Managed);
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
                if (!operation || operation->serial != serial)
                        return;
                if (status == MOSAIC_WINDOW_MANAGER_V1_STATUS_SUCCESS) {
                        operation->accepted = true;
                } else {
                        failOperation(QStringLiteral("Compositor rejected lock transition (%1)")
                                              .arg(status));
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
                if (!operation || operation->serial != serial || !operation->accepted || locked > 1
                    || operation->locked != bool(locked))
                        return;
                const auto expected = locked ? LockState::Locked : LockState::Unlocked;
                if (lockState != expected)
                        return;
                cancelOperation();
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
                        cancelOperation();
                generation = nextGeneration;
                lockState = static_cast<LockState>(state);
                emit q.lockStateChanged(generation, lockState);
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
                        [](void *, mosaic_window_manager_v1 *, quint32, quint32, quint32) {},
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

        void bind(wl_registry *registry, int id)
        {
                control = static_cast<mosaic_window_manager_v1 *>(
                        wl_registry_bind(registry, id, &mosaic_window_manager_v1_interface, 1));
                mosaic_window_manager_v1_add_listener(control, &controlListener(), this);
        }
#endif
};

WindowControlClient::WindowControlClient(QObject *parent)
        : QObject(parent)
        , d(std::make_unique<Private>(*this))
{}

WindowControlClient::~WindowControlClient() = default;

void WindowControlClient::start(QWidget &window)
{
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
        d->cancelOperation();
        const auto serial = d->nextSerial();
        if (!serial)
                return 0;
        d->operation.emplace(Private::Operation{serial, generation, locked});
        d->operation->elapsed.start();
        d->retry.start();
        QTimer::singleShot(0, this, [this] { d->advance(); });
        return serial;
#else
        Q_UNUSED(generation);
        Q_UNUSED(locked);
        return 0;
#endif
}
