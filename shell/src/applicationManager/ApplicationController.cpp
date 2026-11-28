#include "ApplicationController.h"
#include "ApplicationCatalog.h"
#include <QThread>

ApplicationController::ApplicationController(
        ApplicationCatalog &catalog, const Policy policy, QObject *parent)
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
        reconcileAndNotify();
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
        reconcileAndNotify();
}

bool ApplicationController::requestStop(const QString &id)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (!validateApplication(id)) {
                return false;
        }
        const auto attempt = attempts.find(id);
        const bool shouldRequestTermination = attempt != attempts.end()
                                              && !attempt->terminationRequested;
        const bool shouldClearSelection = desiredId == id;
        if (shouldRequestTermination) {
                attempt->terminationRequested = true;
        }
        if (shouldClearSelection) {
                desiredId.clear();
        }
        if (shouldRequestTermination || shouldClearSelection) {
                reconcileAndNotify();
        }
        return true;
}

QMap<QString, ApplicationController::Attempt>::iterator ApplicationController::findAttemptByRunId(
        const quint64 runId)
{
        for (auto attempt = attempts.begin(); attempt != attempts.end(); ++attempt) {
                if (attempt->runId == runId) {
                        return attempt;
                }
        }
        return attempts.end();
}

void ApplicationController::reportStarted(const quint64 runId)
{
        Q_ASSERT(QThread::currentThread() == thread());
        const auto attempt = findAttemptByRunId(runId);
        if (attempt == attempts.end() || !attempt->startIssued
            || attempt->state != State::Starting) {
                return;
        }
        attempt->state = State::Running;
        reconcileAndNotify();
}

void ApplicationController::reportFinished(const quint64 runId, const QString &errorMessage)
{
        Q_ASSERT(QThread::currentThread() == thread());
        const auto attempt = findAttemptByRunId(runId);
        if (attempt == attempts.end() || !attempt->startIssued) {
                return;
        }
        // Keep the ID after erasing the attempt
        const QString id = attempt.key();
        if (desiredId == id && !attempt->terminationRequested) {
                desiredId.clear();
        }
        attempts.erase(attempt);
        reconcileAndNotify();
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

void ApplicationController::reconcileAndNotify()
{
        reconcile();
        emit stateChanged();

        // Recheck after every signal because direct handlers can replace attempts
        while (true) {
                if (const bool dispatched = dispatchNextProcessRequest(); !dispatched) {
                        return;
                }
        }
}

bool ApplicationController::dispatchNextProcessRequest()
{
        for (auto attempt = attempts.begin(); attempt != attempts.end(); ++attempt) {
                const quint64 runId = attempt->runId;
                if (attempt->state == State::Starting && !attempt->startIssued) {
                        attempt->startIssued = true;
                        const auto application = *applicationCatalog.findById(attempt.key());
                        emit startRequested(application, runId);
                        return true;
                }
                if (attempt->state == State::Stopping && !attempt->stopIssued) {
                        attempt->stopIssued = true;
                        emit stopRequested(runId);
                        return true;
                }
        }
        return false;
}
