#include "ApplicationProcessRunner.h"

#include "ApplicationController.h"
#include <QThread>
#include <QTimer>

#include <cerrno>
#include <csignal>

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

ApplicationProcessRunner::~ApplicationProcessRunner()
{
        for (auto &run : runs)
                signalGroup(run, SIGKILL);
}

void ApplicationProcessRunner::start(const ApplicationInfo &application, quint64 runId)
{
        auto *process = new QProcess(this);
        process->setProgram(application.executable);
        process->setArguments(application.arguments);
        process->setProcessChannelMode(QProcess::ForwardedChannels);
        process->setStandardInputFile(QProcess::nullDevice());
        process->setUnixProcessParameters(QProcess::UnixProcessFlag::CreateNewSession);
        runs.insert(runId, {process});

        connect(process, &QProcess::started, this, [this, runId, process] {
                runs[runId].processGroup = static_cast<pid_t>(process->processId());
                controller.reportStarted(runId);
        });
        connect(process,
                &QProcess::errorOccurred,
                this,
                [this, runId, process](const QProcess::ProcessError error) {
                        if (error == QProcess::FailedToStart) {
                                finish(runId, process->errorString());
                        }
                });
        connect(process,
                qOverload<int, QProcess::ExitStatus>(&QProcess::finished),
                this,
                [this, runId](const int exitCode, const QProcess::ExitStatus status) {
                        handleProcessExit(runId, exitCode, status);
                });
        process->start();
}

void ApplicationProcessRunner::stop(const quint64 runId)
{
        const auto it = runs.find(runId);
        if (it == runs.end() || it->expectedStop) {
                return;
        }
        it->expectedStop = true;
        stopGroup(runId, *it);
}

bool ApplicationProcessRunner::signalGroup(Run &run, const int signal)
{
        if (run.processGroup <= 1) {
                return false;
        }
        if (kill(-run.processGroup, signal) == 0) {
                return true;
        }
        const int error = errno;
        if (error == ESRCH) {
                run.processGroup = 0;
                return false;
        }
        if (signal != 0) {
                qWarning("Could not send signal %d to application process group %d (errno %d)",
                         signal, static_cast<int>(run.processGroup), error);
        }
        return true;
}

void ApplicationProcessRunner::stopGroup(quint64 runId, Run &run)
{
        constexpr int terminationGracePeriodMs = 1000;
        if (run.groupShutdownStarted || !signalGroup(run, SIGTERM)) {
                return;
        }
        run.groupShutdownStarted = true;
        QTimer::singleShot(terminationGracePeriodMs, run.process, [this, runId] {
                if (const auto it = runs.find(runId); it != runs.end()) {
                        signalGroup(*it, SIGKILL);
                }
        });
}

void ApplicationProcessRunner::handleProcessExit(
        const quint64 runId, const int exitCode, const QProcess::ExitStatus status)
{
        const auto it = runs.find(runId);
        if (it == runs.end()) {
                return;
        }
        QString error;
        if (!it->expectedStop) {
                if (status == QProcess::CrashExit) {
                        error = QStringLiteral("Application crashed");
                } else if (exitCode != 0) {
                        error = QStringLiteral("Application exited with code %1").arg(exitCode);
                }
        }
        stopGroup(runId, *it);
        waitForGroupExit(runId, error);
}

void ApplicationProcessRunner::waitForGroupExit(quint64 runId, const QString &error)
{
        const auto it = runs.find(runId);
        if (it == runs.end()) {
                return;
        }
        // QProcess reaps the leader before emitting finished, but helpers may still exist
        if (signalGroup(*it, 0)) {
                constexpr int groupPollIntervalMs = 25;
                QTimer::singleShot(groupPollIntervalMs, it->process,
                                   [this, runId, error] { waitForGroupExit(runId, error); });
                return;
        }
        finish(runId, error);
}

void ApplicationProcessRunner::finish(const quint64 runId, const QString &error)
{
        const auto it = runs.find(runId);
        if (it == runs.end()) {
                return;
        }
        const auto run = it.value();
        runs.erase(it);
        run.process->deleteLater();
        controller.reportFinished(runId, error);
}
