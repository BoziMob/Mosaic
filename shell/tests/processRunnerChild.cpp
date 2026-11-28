#include <QCoreApplication>
#include <QFile>
#include <QProcess>
#include <QSaveFile>
#include <QTimer>

#ifdef Q_OS_UNIX
#include <csignal>
#include <unistd.h>
#endif

int main(int argc, char *argv[])
{
        QCoreApplication app(argc, argv);
        const auto args = app.arguments();
        if (args.size() < 4) {
                return 2;
        }
#ifdef Q_OS_UNIX
        if (args.at(2) == "ignore-term" || args.at(2) == "helper") {
                std::signal(SIGTERM, SIG_IGN);
        }
#endif
        QProcess helper;
        if (args.at(2) == "run-with-helper") {
                helper.start(QCoreApplication::applicationFilePath(),
                             {args.at(1) + ".helper", "helper", "0"});
                if (!helper.waitForStarted()) {
                        return 5;
                }
        }
        QSaveFile ready(args.at(1));
        if (!ready.open(QIODevice::WriteOnly)) {
                return 3;
        }
#ifdef Q_OS_UNIX
        if (args.at(2) == "helper") {
                ready.write(QByteArray::number(::getpid()));
        }
#endif
        for (int i = 4; i < args.size(); ++i) {
                ready.write(args.at(i).toUtf8() + '\n');
        }
        if (!ready.commit()) {
                return 3;
        }
        const int exitCode = args.at(3).toInt();
        if (args.at(2) == "exit") {
                return exitCode;
        }
        if (args.at(2) == "crash") {
#ifdef Q_OS_UNIX
                ::raise(SIGKILL);
#else
                std::abort();
#endif
        }
        QTimer::singleShot(30000, &app, &QCoreApplication::quit);
        return app.exec() == 0 ? exitCode : 4;
}
