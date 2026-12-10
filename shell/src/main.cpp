#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include "BatteryStatus.h"
#include "NotificationCard.h"
#include "NotificationController.h"
#include "NotificationService.h"
#include "PamAuthenticationBackend.h"
#include "ShellWindow.h"
#include "TopBar.h"
#include "WifiStatus.h"
#include "WindowControlClient.h"
#include "WindowController.h"
#include "sessionController.h"
#include <cstdlib>
#include <QApplication>
#include <QDebug>

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
        QApplication::setDesktopFileName(QStringLiteral("org.mosaic.shell"));
        QApplication::setStyle("Fusion");

        ApplicationCatalog catalog(QStringLiteral(MOSAIC_APP_METADATA_DIR));
        ApplicationController
                applicationController(catalog, ApplicationController::Policy::MOSAIC_APP_POLICY);
        ApplicationProcessRunner processRunner(applicationController);

        PamAuthenticationBackend backend;
        SessionController session(backend);
        NotificationController notifications;

        ShellWindow window(catalog);
        TopBar topBar;
        WifiStatus wifi;
        QObject::connect(&wifi, &WifiStatus::connectedChanged, &topBar, &TopBar::setWifiConnected);
        topBar.setWifiConnected(wifi.isConnected());
        BatteryStatus battery;
        QObject::connect(&battery, &BatteryStatus::statusChanged, &topBar, &TopBar::setBatteryStatus);
        topBar.setBatteryStatus(battery.percentage(), battery.isCharging());
        NotificationCard overlay;
        overlay.setWindowFlags(Qt::Window | Qt::FramelessWindowHint);
        overlay.setAttribute(Qt::WA_ShowWithoutActivating);
        WindowControlClient windowClient;
        WindowController windowController(session, applicationController, windowClient);
        QObject::connect(
                &windowController,
                &WindowController::recoveryRequested,
                &app,
                [] { QCoreApplication::exit(EXIT_FAILURE); },
                Qt::QueuedConnection);
        QObject::connect(
                &processRunner,
                &ApplicationProcessRunner::processStarted,
                &windowController,
                &WindowController::reportProcessStarted);
        QObject::connect(
                &window,
                &ShellWindow::unlockRequested,
                &windowController,
                &WindowController::requestUnlock);
        QObject::connect(
                &topBar,
                &TopBar::logoutRequested,
                &windowController,
                &WindowController::requestLock);
        QObject::connect(
                &topBar, &TopBar::homeRequested, &windowController, &WindowController::requestHome);
        const auto selectApplication = [&](const QString &id) {
                if (!windowController.canLaunchApplications())
                        return;
                window.setApplicationError({}, {});
                windowController.requestApplication(id);
        };
        QObject::connect(&window, &ShellWindow::applicationRequested, &windowController,
                         selectApplication);
        QObject::connect(&notifications, &NotificationController::applicationRequested,
                         &windowController, selectApplication);
        QObject::connect(&window, &ShellWindow::notificationCloseRequested,
                         &notifications, &NotificationController::close);
        QObject::connect(&window, &ShellWindow::notificationHandleRequested,
                         &notifications, &NotificationController::handle);
        QObject::connect(&overlay, &NotificationCard::closeRequested,
                         &notifications, &NotificationController::close);
        QObject::connect(&overlay, &NotificationCard::handleRequested,
                         &notifications, &NotificationController::handle);
        QObject::connect(&notifications, &NotificationController::passwordFocusRequested,
                         &window, &ShellWindow::focusPassword);
        const auto presentNotification = [&] {
                const auto alert = notifications.current();
                if (!alert) {
                        overlay.hide();
                        window.clearNotification();
                        return;
                }
                const bool critical = alert->priority == NotificationController::Priority::Critical;
                if (session.isLocked() || !windowClient.supportsNotificationOverlay()) {
                        overlay.hide();
                        window.showNotification(alert->title, alert->description, critical);
                        return;
                }
                window.clearNotification();
                overlay.setContent(alert->title, alert->description, critical);
                const int width = qBound(1, window.width() - 24, 400);
                overlay.resize(width, qMin(overlay.preferredHeight(width), qMax(1, window.height() - 24)));
                if (overlay.isHidden()) {
                        overlay.setFocus(Qt::OtherFocusReason);
                        overlay.show();
                }
        };
        QObject::connect(&notifications, &NotificationController::currentChanged,
                         &window, presentNotification);
        QObject::connect(&windowClient, &WindowControlClient::modeChanged,
                         &window, presentNotification);
        QObject::connect(
                &window,
                &ShellWindow::homeRequested,
                &windowController,
                &WindowController::requestHome);
        QObject::connect(
                &window,
                &ShellWindow::applicationStopRequested,
                &windowController,
                &WindowController::requestStop);

        const auto refreshApplications = [&] {
                QList<ApplicationPresentationState> states;
                for (int row = 0; row < catalog.rowCount(); ++row) {
                        const auto index = catalog.index(row);
                        const QString id = index.data(ApplicationCatalog::IdRole).toString();
                        const auto application = applicationController.applicationState(id);
                        if (!application)
                                continue;
                        ApplicationPresentationState presentation;
                        presentation.id = id;
                        presentation.name = index.data(Qt::DisplayRole).toString();
                        switch (application->state) {
                        case ApplicationController::State::Starting:
                                presentation.state = ApplicationPresentationState::State::Starting;
                                break;
                        case ApplicationController::State::Running:
                                presentation.state = ApplicationPresentationState::State::Running;
                                break;
                        case ApplicationController::State::Stopping:
                                presentation.state = ApplicationPresentationState::State::Stopping;
                                break;
                        case ApplicationController::State::Idle:
                                break;
                        }
                        states.append(presentation);
                }
                window.setApplicationStates(states);
        };
        QObject::connect(
                &applicationController,
                &ApplicationController::stateChanged,
                &window,
                refreshApplications);
        const auto showApplicationError = [&](const QString &id, const QString &message) {
                qWarning().noquote() << "Application" << id << "failed:" << message;
                const auto application = catalog.findById(id);
                window.setApplicationError(application ? application->name : id, message);
        };
        QObject::connect(
                &applicationController,
                &ApplicationController::errorOccurred,
                &window,
                showApplicationError);
        QObject::connect(
                &windowController,
                &WindowController::applicationError,
                &window,
                showApplicationError);

        const auto refreshSession = [&] {
                window.setLocked(session.isLocked());
                window.setUnlockEnabled(windowController.canUnlock());
                notifications.setLocked(session.isLocked());
                topBar.setApplicationVisible(windowController.isApplicationVisible());
                topBar.setVisible(
                        windowClient.supportsTopBar() && windowController.canLaunchApplications());
        };

        QObject::connect(&session, &SessionController::stateChanged, &window, refreshSession);
        QObject::connect(&windowController, &WindowController::stateChanged, &window, refreshSession);
        QObject::connect(&windowClient, &WindowControlClient::modeChanged, &topBar, refreshSession);
        QObject::connect(&windowController, &WindowController::lockScreenRequested, &window, [&] {
                window.setLocked(true);
                topBar.hide();
        });
        QObject::connect(&session, &SessionController::errorMsgChanged, &window, [&] {
                window.setErrorMessage(session.getErrorMsg());
        });

        refreshSession();
        refreshApplications();

        window.setErrorMessage(session.getErrorMsg());
        window.show();
        windowClient.start(window, overlay, &topBar);

        NotificationService notificationService(catalog, notifications);

        return QApplication::exec();
}
