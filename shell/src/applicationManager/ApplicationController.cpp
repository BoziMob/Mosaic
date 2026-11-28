#include "ApplicationController.h"
#include "ApplicationCatalog.h"
#include <QThread>

ApplicationController::ApplicationController(
        ApplicationCatalog &catalog, Policy policy, QObject *parent)
        : QObject(parent)
        , applicationCatalog(catalog)
        , lifecyclePolicy(policy)
{}

ApplicationCatalog *ApplicationController::catalog() const
{
        return &applicationCatalog;
}

ApplicationController::Policy ApplicationController::policy() const
{
        return lifecyclePolicy;
}

std::optional<ApplicationController::ApplicationState> ApplicationController::applicationState(
        const QString &id) const
{
        if (!applicationCatalog.findById(id)) {
                return std::nullopt;
        }
        const auto attempt = attempts.constFind(id);
        return attempt == attempts.cend() ? ApplicationState{}
                                          : ApplicationState{attempt->state, attempt->runId};
}

QString ApplicationController::desiredApplicationId() const
{
        return desiredId;
}

QString ApplicationController::foregroundApplicationId() const
{
        return foregroundId;
}

bool ApplicationController::validateApplication(const QString &id)
{
        if (id.isEmpty() || !applicationCatalog.findById(id)) {
                emit errorOccurred(id, QStringLiteral("Unknown application ID: ") + id);
                return false;
        }
        return true;
}

bool ApplicationController::requestApplication(const QString &id)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (!validateApplication(id)) {
                return false;
        }
        if (desiredId == id) {
                return true;
        }
        desiredId = id;
        reconcile();
        notifyStateChanged();
        return true;
}

void ApplicationController::requestClose()
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (desiredId.isEmpty() && foregroundId.isEmpty()) {
                return;
        }
        desiredId.clear();
        if (lifecyclePolicy == Policy::Terminate) {
                for (auto &attempt : attempts) {
                        attempt.terminationRequested = true;
                }
        }
        reconcile();
        notifyStateChanged();
}

bool ApplicationController::requestStop(const QString &id)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (!validateApplication(id)) {
                return false;
        }
        bool changed = false;
        {
                auto attempt = attempts.find(id);
                if (attempt != attempts.end() && !attempt->terminationRequested) {
                        attempt->terminationRequested = true;
                        changed = true;
                }
        }
        if (desiredId == id) {
                desiredId.clear();
                changed = true;
        }
        if (changed) {
                reconcile();
                notifyStateChanged();
        }
        return true;
}

QString ApplicationController::applicationIdForRun(quint64 runId) const
{
        for (auto attempt = attempts.cbegin(); attempt != attempts.cend(); ++attempt) {
                if (attempt->runId == runId) {
                        return attempt.key();
                }
        }
        return {};
}

void ApplicationController::reportStarted(quint64 runId)
{
        Q_ASSERT(QThread::currentThread() == thread());
        const QString id = applicationIdForRun(runId);
        const auto attempt = attempts.value(id);
        if (id.isEmpty() || !attempt.startIssued || attempt.state != State::Starting) {
                return;
        }
        attempts[id].state = State::Running;
        reconcile();
        notifyStateChanged();
}

void ApplicationController::reportFinished(quint64 runId, const QString &errorMessage)
{
        Q_ASSERT(QThread::currentThread() == thread());
        const QString id = applicationIdForRun(runId);
        const auto attempt = attempts.value(id);
        if (id.isEmpty() || !attempt.startIssued) {
                return;
        }
        if (desiredId == id && !attempt.terminationRequested) {
                desiredId.clear();
        }
        attempts.remove(id);
        reconcile();
        notifyStateChanged();
        if (!errorMessage.isEmpty()) {
                emit errorOccurred(id, errorMessage);
        }
}

void ApplicationController::reconcile()
{
        foregroundId.clear();
        for (auto attempt = attempts.begin(); attempt != attempts.end(); ++attempt) {
                if (attempt->state != State::Running) {
                        continue;
                }

                const bool isDesired = attempt.key() == desiredId;
                if (lifecyclePolicy == Policy::Terminate && !isDesired) {
                        attempt->terminationRequested = true;
                }
                if (attempt->terminationRequested) {
                        attempt->state = State::Stopping;
                } else if (isDesired) {
                        foregroundId = desiredId;
                }
        }
        const bool canStartAnotherAttempt = lifecyclePolicy == Policy::Background
                                            || attempts.isEmpty();
        if (!canStartAnotherAttempt || desiredId.isEmpty() || attempts.contains(desiredId)) {
                return;
        }

        Attempt attempt;
        attempt.runId = ++lastRunId;
        attempts.insert(desiredId, attempt);
}

void ApplicationController::notifyStateChanged()
{
        emit stateChanged();
        // Recheck after every signal because direct handlers can replace attempts
        while (true) {
                QString id;
                quint64 runId = 0;
                bool start = false;
                for (auto attempt = attempts.begin(); attempt != attempts.end(); ++attempt) {
                        if (attempt->state == State::Starting && !attempt->startIssued) {
                                attempt->startIssued = true;
                                start = true;
                        } else if (attempt->state == State::Stopping && !attempt->stopIssued) {
                                attempt->stopIssued = true;
                        } else {
                                continue;
                        }
                        id = attempt.key();
                        runId = attempt->runId;
                        break;
                }
                if (id.isEmpty()) {
                        return;
                }
                if (start) {
                        const auto application = *applicationCatalog.findById(id);
                        emit startRequested(application, runId);
                } else {
                        emit stopRequested(runId);
                }
        }
}
