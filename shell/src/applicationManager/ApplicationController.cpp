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

ApplicationController::State ApplicationController::state() const
{
        return lifecycleState;
}

QString ApplicationController::activeApplicationId() const
{
        return activeApplication.id;
}

QString ApplicationController::desiredApplicationId() const
{
        return desiredId;
}

quint64 ApplicationController::runId() const
{
        return currentRunId;
}

bool ApplicationController::requestApplication(const QString &id)
{
        Q_ASSERT(QThread::currentThread() == thread());
        const auto application = applicationCatalog.findById(id);
        if (id.isEmpty() || !application) {
                emit errorOccurred(id, QStringLiteral("Unknown application ID: ") + id);
                return false;
        }
        if (desiredId == id) {
                return true;
        }
        desiredId = id;
        if (lifecycleState == State::Idle) {
                beginStart(*application);
        } else if (lifecycleState == State::Running && activeApplication.id != desiredId) {
                lifecycleState = State::Stopping;
        }
        notifyStateChanged();
        return true;
}

void ApplicationController::requestStop()
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (desiredId.isEmpty()) {
                return;
        }
        desiredId.clear();
        if (lifecycleState == State::Running) {
                lifecycleState = State::Stopping;
        }
        notifyStateChanged();
}

void ApplicationController::reportStarted(quint64 runId)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (runId != currentRunId || !startIssued || lifecycleState != State::Starting) {
                return;
        }
        lifecycleState = desiredId == activeApplication.id ? State::Running : State::Stopping;
        notifyStateChanged();
}

void ApplicationController::reportFinished(quint64 runId, const QString &errorMessage)
{
        Q_ASSERT(QThread::currentThread() == thread());
        if (runId != currentRunId || !startIssued || lifecycleState == State::Idle) {
                return;
        }
        const QString finishedId = activeApplication.id;
        if (lifecycleState != State::Stopping && desiredId == finishedId) {
                desiredId.clear();
        }
        lifecycleState = State::Idle;
        activeApplication = {};
        currentRunId = 0;
        startIssued = false;
        stopIssued = false;
        if (!desiredId.isEmpty()) {
                beginStart(*applicationCatalog.findById(desiredId));
        }
        notifyStateChanged();
        if (!errorMessage.isEmpty()) {
                emit errorOccurred(finishedId, errorMessage);
        }
}

void ApplicationController::beginStart(const ApplicationInfo &application)
{
        activeApplication = application;
        currentRunId = ++lastRunId;
        lifecycleState = State::Starting;
        startIssued = false;
        stopIssued = false;
}

void ApplicationController::notifyStateChanged()
{
        emit stateChanged();
        // A direct signal handler may have changed the run or dispatched its action
        if (lifecycleState == State::Starting && !startIssued) {
                startIssued = true;
                const auto application = activeApplication;
                emit startRequested(application, currentRunId);
        } else if (lifecycleState == State::Stopping && !stopIssued) {
                stopIssued = true;
                emit stopRequested(currentRunId);
        }
}
