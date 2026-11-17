#pragma once

#include "ApplicationInfo.h"
#include <QObject>

class ApplicationCatalog;

class ApplicationController : public QObject
{
        Q_OBJECT

public:
        enum class State { Idle, Starting, Running, Stopping };
        Q_ENUM(State)

        explicit ApplicationController(ApplicationCatalog &catalog, QObject *parent = nullptr);

        ApplicationCatalog *catalog() const;
        State state() const;
        QString activeApplicationId() const;
        QString desiredApplicationId() const;
        quint64 runId() const;

        bool requestApplication(const QString &id);
        void requestStop();
        void reportStarted(quint64 runId);
        void reportFinished(quint64 runId, const QString &errorMessage = {});

signals:
        void stateChanged();
        void startRequested(const ApplicationInfo &application, quint64 runId);
        void stopRequested(quint64 runId);
        void errorOccurred(const QString &applicationId, const QString &message);

private:
        void beginStart(const ApplicationInfo &application);
        void notifyStateChanged();

        ApplicationCatalog &applicationCatalog;
        State lifecycleState = State::Idle;
        ApplicationInfo activeApplication;
        QString desiredId;
        quint64 currentRunId = 0;
        quint64 lastRunId = 0;
        bool startIssued = false;
        bool stopIssued = false;
};
