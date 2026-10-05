#include <QGuiApplication>
#include <QQmlApplicationEngine>

int main(int argc, char *argv[])
{
        QGuiApplication app(argc, argv);
        QQmlApplicationEngine engine;

        QObject::connect(&engine, &QQmlApplicationEngine::quit, &app, &QGuiApplication::quit);
        QObject::connect(&engine, &QQmlApplicationEngine::quit, &app, &QGuiApplication::quit);

        engine.loadFromModule("Mosaic", "Main");

        return app.exec();
}
