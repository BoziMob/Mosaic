#pragma once

#include <QHash>
#include <QObject>
#include <QProcess>

class ApplicationController;
struct ApplicationInfo;

class ApplicationProcessRunner : public QObject
{
        Q_OBJECT

public:
        explicit ApplicationProcessRunner(ApplicationController &controller);

private:
        struct Run
        {
                QProcess *process = nullptr;
                bool expectedStop = false;
        };

private slots:
        void start(const ApplicationInfo &application, quint64 runId);
        void stop(quint64 runId);

private:
        void handleProcessExit(quint64 runId, int exitCode, QProcess::ExitStatus status);
        void finish(quint64 runId, const QString &error = {});

        ApplicationController &controller;
        QHash<quint64, Run> runs;
};
