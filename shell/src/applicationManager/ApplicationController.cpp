#include "ApplicationController.h"
#include "ApplicationCatalog.h"
#include <QThread>

ApplicationController::ApplicationController(ApplicationCatalog &catalog, QObject *parent)
        : QObject(parent)
        , applicationCatalog(catalog)
{}

ApplicationCatalog *ApplicationController::catalog() const
{
        return &applicationCatalog;
}

std::optional<ApplicationController::ApplicationState> ApplicationController::applicationState(
        const QString &id) const
{
        if (!applicationCatalog.findById(id))
                return std::nullopt;
        if (attempt && attempt->applicationId == id)
                return ApplicationState{attempt->state, attempt->runId};
        return ApplicationState{};
}

QString ApplicationController::desiredApplicationId() const
{
        return desiredId;
}

QString ApplicationController::foregroundApplicationId() const
{
        return attempt && attempt->state == State::Running ? attempt->applicationId : QString{};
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
        if (!validateApplication(id))
                return false;
        if (desiredId == id)
                return true;
        desiredId = id;
        reconcileAndNotify();
        return true;
}

void ApplicationController::requestClose()
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (desiredId.isEmpty())
                return;
        desiredId.clear();
        if (attempt)
                attempt->terminationRequested = true;
        reconcileAndNotify();
}

bool ApplicationController::requestStop(const QString &id)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (!validateApplication(id))
                return false;
        const bool shouldRequestTermination =
                attempt && attempt->applicationId == id && !attempt->terminationRequested;
        const bool shouldClearSelection = desiredId == id;
        if (shouldRequestTermination)
                attempt->terminationRequested = true;
        if (shouldClearSelection)
                desiredId.clear();
        if (shouldRequestTermination || shouldClearSelection)
                reconcileAndNotify();
        return true;
}

bool ApplicationController::isCurrentAttempt(const quint64 runId) const
{
        return attempt && attempt->runId == runId;
}

void ApplicationController::reportStarted(const quint64 runId)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (!isCurrentAttempt(runId) || !attempt->startIssued || attempt->state != State::Starting) {
                return;
        }
        attempt->state = State::Running;
        reconcileAndNotify();
}

void ApplicationController::reportFinished(const quint64 runId, const QString &errorMessage)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (!isCurrentAttempt(runId) || !attempt->startIssued)
                return;
        const QString id = attempt->applicationId;
        if (desiredId == id && !attempt->terminationRequested)
                desiredId.clear();
        attempt.reset();
        reconcileAndNotify();
        if (!errorMessage.isEmpty())
                emit errorOccurred(id, errorMessage);
}

void ApplicationController::reconcile()
{
        if (attempt && attempt->state == State::Running) {
                if (attempt->applicationId != desiredId)
                        attempt->terminationRequested = true;
                if (attempt->terminationRequested)
                        attempt->state = State::Stopping;
        }
        if (attempt || desiredId.isEmpty())
                return;

        attempt = Attempt{desiredId, State::Starting, ++lastRunId};
}

void ApplicationController::reconcileAndNotify()
{
        reconcile();
        emit stateChanged();

        // Recheck after every signal because direct handlers can replace attempts
        while (true) {
                if (const bool dispatched = dispatchNextProcessRequest(); !dispatched)
                        return;
        }
}

bool ApplicationController::dispatchNextProcessRequest()
{
        if (!attempt)
                return false;
        const quint64 runId = attempt->runId;
        if (attempt->state == State::Starting && !attempt->startIssued) {
                attempt->startIssued = true;
                const auto application = *applicationCatalog.findById(attempt->applicationId);
                emit startRequested(application, runId);
                return true;
        }
        if (attempt->state == State::Stopping && !attempt->stopIssued) {
                attempt->stopIssued = true;
                emit stopRequested(runId);
                return true;
        }
        return false;
}
