#include "ApplicationProcessRunner.h"

#include "ApplicationController.h"
#include <QThread>
#include <QTimer>

ApplicationProcessRunner::ApplicationProcessRunner(ApplicationController &controller)
        : controller(controller)
{
        Q_ASSERT(QThread::currentThread() == controller.thread());
        connect(&controller,
                &ApplicationController::startRequested,
                this,
                &ApplicationProcessRunner::start);
        connect(&controller,
                &ApplicationController::stopRequested,
                this,
                &ApplicationProcessRunner::stop);
}

void ApplicationProcessRunner::start(const ApplicationInfo &application, quint64 runId)
{
        auto *process = new QProcess(this);
        process->setProgram(application.executable);
        process->setArguments(application.arguments);
        process->setProcessChannelMode(QProcess::ForwardedChannels);
        process->setStandardInputFile(QProcess::nullDevice());
        runs.insert(runId, {process, false});

        connect(process, &QProcess::started, this, [this, runId] {
                controller.reportStarted(runId);
        });
        connect(process,
                &QProcess::errorOccurred,
                this,
                [this, runId, process](QProcess::ProcessError error) {
                        if (error == QProcess::FailedToStart) {
                                finish(runId, process->errorString());
                        }
                });
        connect(process,
                qOverload<int, QProcess::ExitStatus>(&QProcess::finished),
                this,
                [this, runId](int exitCode, QProcess::ExitStatus status) {
                        handleProcessExit(runId, exitCode, status);
                });
        process->start();
}

void ApplicationProcessRunner::stop(quint64 runId)
{
        constexpr int terminationGracePeriodMs = 1000;

        auto it = runs.find(runId);
        if (it == runs.end() || it->expectedStop) {
                return;
        }
        it->expectedStop = true;
        QProcess *process = it->process;
        QTimer::singleShot(terminationGracePeriodMs, process, [process] {
                if (process->state() != QProcess::NotRunning) {
                        process->kill();
                }
        });
        process->terminate();
}

void ApplicationProcessRunner::handleProcessExit(
        quint64 runId, int exitCode, QProcess::ExitStatus status)
{
        QString error;
        if (!runs.value(runId).expectedStop) {
                if (status == QProcess::CrashExit) {
                        error = QStringLiteral("Application crashed");
                } else if (exitCode != 0) {
                        error = QStringLiteral("Application exited with code %1").arg(exitCode);
                }
        }
        finish(runId, error);
}

void ApplicationProcessRunner::finish(quint64 runId, const QString &error)
{
        auto it = runs.find(runId);
        if (it == runs.end()) {
                return;
        }
        auto run = it.value();
        runs.erase(it);
        run.process->deleteLater();
        controller.reportFinished(runId, error);
}
