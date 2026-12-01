#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include "NotificationController.h"
#include "NotificationService.h"
#include "PamAuthenticationBackend.h"
#include "ShellWindow.h"
#include "sessionController.h"
#include <QApplication>
#include <QDBusConnection>
#include <QDebug>

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
        QApplication::setStyle("Fusion");

        ApplicationCatalog catalog(QStringLiteral(MOSAIC_APP_METADATA_DIR));
        ApplicationController
                applicationController(catalog, ApplicationController::Policy::MOSAIC_APP_POLICY);
        ApplicationProcessRunner processRunner(applicationController);

        PamAuthenticationBackend backend;
        SessionController session(backend);
        NotificationController notifications;

        ShellWindow window(catalog);
        QObject::connect(
                &window, &ShellWindow::unlockRequested, &session, &SessionController::requestUnlock);
        const auto selectApplication = [&](const QString &id) {
                if (session.isLocked())
                        return;
                window.setApplicationError({}, {});
                applicationController.requestApplication(id);
        };
        QObject::connect(&window, &ShellWindow::applicationRequested, &applicationController,
                         selectApplication);
        QObject::connect(&notifications, &NotificationController::applicationRequested,
                         &applicationController, selectApplication);
        QObject::connect(&window, &ShellWindow::notificationCloseRequested,
                         &notifications, &NotificationController::close);
        QObject::connect(&window, &ShellWindow::notificationHandleRequested,
                         &notifications, &NotificationController::handle);
        QObject::connect(&notifications, &NotificationController::authenticationRequested,
                         &window, &ShellWindow::focusPassword);
        QObject::connect(&notifications, &NotificationController::currentChanged, &window, [&] {
                if (const auto alert = notifications.current()) {
                        window.showNotification(alert->title, alert->description,
                                                alert->priority == NotificationController::Priority::Critical);
                } else {
                        window.clearNotification();
                }
        });
        QObject::connect(
                &window,
                &ShellWindow::homeRequested,
                &applicationController,
                &ApplicationController::requestClose);
        QObject::connect(
                &window,
                &ShellWindow::applicationStopRequested,
                &applicationController,
                &ApplicationController::requestStop);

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
        QObject::connect(
                &applicationController,
                &ApplicationController::errorOccurred,
                &window,
                [&](const QString &id, const QString &message) {
                        qWarning().noquote() << "Application" << id << "failed:" << message;
                        const auto application = catalog.findById(id);
                        window.setApplicationError(application ? application->name : id, message);
                });

        const auto refreshSession = [&] {
                window.setLocked(session.isLocked());
                window.setUnlockEnabled(session.state() == SessionController::State::LOCKED);
                notifications.setLocked(session.isLocked());
        };

        QObject::connect(&session, &SessionController::stateChanged, &window, refreshSession);
        QObject::connect(&session, &SessionController::errorMsgChanged, &window, [&] {
                window.setErrorMessage(session.getErrorMsg());
        });

        refreshSession();
        refreshApplications();

        window.setErrorMessage(session.getErrorMsg());
        window.show();

        NotificationService notificationService(catalog, notifications);
        if (!notificationService.registerOnBus(QDBusConnection::systemBus()))
                qWarning("Could not register org.mosaic.Notifications on the system bus");

        return QApplication::exec();
}
