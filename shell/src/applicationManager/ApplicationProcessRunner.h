#pragma once

#include <QHash>
#include <QObject>
#include <QProcess>

#include <sys/types.h>

class ApplicationController;
struct ApplicationInfo;

class ApplicationProcessRunner : public QObject
{
        Q_OBJECT

public:
        explicit ApplicationProcessRunner(ApplicationController &controller);
        ~ApplicationProcessRunner() override;

signals:
        void processStarted(quint64 runId, qint64 processId);

private:
        struct Run
        {
                QProcess *process = nullptr;
                pid_t processGroup = 0;
                bool expectedStop = false;
                bool groupShutdownStarted = false;
        };

private slots:
        void start(const ApplicationInfo &application, quint64 runId);
        void stop(quint64 runId);

private:
        static bool signalGroup(Run &run, int signal);
        void stopGroup(quint64 runId, Run &run);
        void handleProcessExit(quint64 runId, int exitCode, QProcess::ExitStatus status);
        void waitForGroupExit(quint64 runId, const QString &error);
        void finish(quint64 runId, const QString &error);

        ApplicationController &controller;
        QHash<quint64, Run> runs;
};
