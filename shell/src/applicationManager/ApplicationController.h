#pragma once

#include "ApplicationInfo.h"
#include <optional>
#include <QObject>

class ApplicationCatalog;

class ApplicationController : public QObject
{
        Q_OBJECT

public:
        enum class State { Idle, Starting, Running, Stopping };
        Q_ENUM(State)
        struct ApplicationState
        {
                State state = State::Idle;
                quint64 runId = 0;
        };

        explicit ApplicationController(ApplicationCatalog &catalog, QObject *parent = nullptr);

        [[nodiscard]] ApplicationCatalog *catalog() const;
        // Unknown IDs return nullopt, registered idle applications return {Idle, 0}
        [[nodiscard]] std::optional<ApplicationState> applicationState(const QString &id) const;
        [[nodiscard]] QString desiredApplicationId() const;
        [[nodiscard]] QString foregroundApplicationId() const;

        // Requests and execution reports must run on the controller's owning thread
        bool requestApplication(const QString &id);
        void requestClose();
        bool requestStop(const QString &id);
        // Reports are accepted only after startRequested for the matching run
        void reportStarted(quint64 runId);
        // Completion guarantees the attempt has terminated or can never start later
        void reportFinished(quint64 runId, const QString &errorMessage = {});

signals:
        void stateChanged();
        void startRequested(const ApplicationInfo &application, quint64 runId);
        void stopRequested(quint64 runId);
        void errorOccurred(const QString &applicationId, const QString &message);

private:
        struct Attempt
        {
                QString applicationId;
                State state = State::Starting;
                quint64 runId = 0;
                bool startIssued = false;
                bool stopIssued = false;
                bool terminationRequested = false;
        };

        bool validateApplication(const QString &id);
        bool isCurrentAttempt(quint64 runId) const;
        void reconcileAndNotify();
        void reconcile();
        bool dispatchNextProcessRequest();

        ApplicationCatalog &applicationCatalog;
        std::optional<Attempt> attempt;
        QString desiredId;
        quint64 lastRunId = 0;
};
