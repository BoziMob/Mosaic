#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include "PamAuthenticationBackend.h"
#include "ShellWindow.h"
#include "sessionController.h"
#include <QApplication>

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
        QApplication::setStyle("Fusion");

        ApplicationCatalog catalog;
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
                &ApplicationController::requestApplication);

        const auto refreshSession = [&] {
                window.setLocked(session.isLocked());
                window.setUnlockEnabled(session.state() == SessionController::State::LOCKED);
        };

        QObject::connect(&session, &SessionController::stateChanged, &window, refreshSession);
        QObject::connect(&session, &SessionController::errorMsgChanged, &window, [&] {
                window.setErrorMessage(session.getErrorMsg());
        });

        refreshSession();

        window.setErrorMessage(session.getErrorMsg());
        window.show();

        return app.exec();
}
