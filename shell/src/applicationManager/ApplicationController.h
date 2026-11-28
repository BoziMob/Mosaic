#pragma once

#include "ApplicationInfo.h"
#include <optional>
#include <QMap>
#include <QObject>

class ApplicationCatalog;

class ApplicationController : public QObject
{
        Q_OBJECT

public:
        enum class Policy { Terminate, Background };
        Q_ENUM(Policy)
        enum class State { Idle, Starting, Running, Stopping };
        Q_ENUM(State)
        struct ApplicationState
        {
                State state = State::Idle;
                quint64 runId = 0;
        };

        explicit ApplicationController(
                ApplicationCatalog &catalog,
                Policy policy = Policy::Terminate,
                QObject *parent = nullptr);

        [[nodiscard]] ApplicationCatalog *catalog() const;
        [[nodiscard]] Policy policy() const;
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
                State state = State::Starting;
                quint64 runId = 0;
                bool startIssued = false;
                bool stopIssued = false;
                bool terminationRequested = false;
        };

        bool validateApplication(const QString &id);
        QMap<QString, Attempt>::iterator findAttemptByRunId(quint64 runId);
        void reconcileAndNotify();
        void reconcile();
        bool dispatchNextProcessRequest();

        ApplicationCatalog &applicationCatalog;
        const Policy lifecyclePolicy;
        QMap<QString, Attempt> attempts;
        QString desiredId;
        QString foregroundId;
        quint64 lastRunId = 0;
};
