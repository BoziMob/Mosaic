#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include "PamAuthenticationBackend.h"
#include "ShellWindow.h"
#include "sessionController.h"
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

        ShellWindow window(catalog);
        QObject::connect(
                &window, &ShellWindow::unlockRequested, &session, &SessionController::requestUnlock);
        QObject::connect(
                &window,
                &ShellWindow::applicationRequested,
                &applicationController,
                [&](const QString &id) {
                        window.setApplicationError({}, {});
                        applicationController.requestApplication(id);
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
        };

        QObject::connect(&session, &SessionController::stateChanged, &window, refreshSession);
        QObject::connect(&session, &SessionController::errorMsgChanged, &window, [&] {
                window.setErrorMessage(session.getErrorMsg());
        });

        refreshSession();
        refreshApplications();

        window.setErrorMessage(session.getErrorMsg());
        window.show();

        return QApplication::exec();
}
