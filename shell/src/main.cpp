#include "PamAuthenticationBackend.h"
#include "sessionController.h"
#include "ShellWindow.h"
#include <QApplication>

int main(int argc, char *argv[])
{
        QApplication app(argc, argv);
        QApplication::setStyle("Fusion");
        PamAuthenticationBackend backend;
        SessionController session(backend);
        ShellWindow window(session);
        window.show();
        return app.exec();
}
