#pragma once

#include "WindowControlClient.h"

class SessionController;

class WindowController : public QObject
{
        Q_OBJECT

public:
        WindowController(
                SessionController &session, WindowControlClient &client, QObject *parent = nullptr);
        [[nodiscard]] bool canUnlock() const;
        [[nodiscard]] bool canLaunchApplications() const;
        void requestUnlock(const QString &password);
        void requestLock();

signals:
        void stateChanged();
        void lockScreenRequested();

private:
        void changeMode(WindowControlClient::Mode mode);
        void changeLockState(quint32 generation, WindowControlClient::LockState state);
        void applyLock(quint32 serial, quint32 generation, bool locked);
        void sessionChanged();
        void prepareLockScreen();
        void sendLock(bool locked);
        void fail(const QString &message);

        SessionController &session;
        WindowControlClient &client;
        WindowControlClient::Mode mode = WindowControlClient::Mode::Discovering;
        WindowControlClient::LockState compositorState
                = WindowControlClient::LockState::AwaitingLockScreen;
        quint32 generation = 0;
        quint32 pendingSerial = 0;
        quint32 pendingGeneration = 0;
        bool pendingLocked = true;
        bool lockConfirmed = false;
};
