#include "WindowController.h"
#include "sessionController.h"
#include <QDebug>

WindowController::WindowController(
        SessionController &session, WindowControlClient &client, QObject *parent)
        : QObject(parent)
        , session(session)
        , client(client)
{
        session.setUnlockConfirmationRequired(true);
        connect(&client, &WindowControlClient::modeChanged, this, &WindowController::changeMode);
        connect(&client,
                &WindowControlClient::lockStateChanged,
                this,
                &WindowController::changeLockState);
        connect(&client, &WindowControlClient::lockApplied, this, &WindowController::applyLock);
        connect(&client, &WindowControlClient::lockRequested, this, [this] {
                if (mode == WindowControlClient::Mode::Managed && !pendingSerial
                    && compositorState == WindowControlClient::LockState::AwaitingLockScreen)
                        prepareLockScreen();
        });
        connect(&client,
                &WindowControlClient::requestFailed,
                this,
                [this](quint32 serial, quint32 requestGeneration, const QString &message) {
                        if (serial == pendingSerial && requestGeneration == pendingGeneration)
                                fail(message);
                });
        connect(&client, &WindowControlClient::errorOccurred, this, &WindowController::fail);
        connect(&session, &SessionController::stateChanged, this, &WindowController::sessionChanged);
}

bool WindowController::canUnlock() const
{
        return session.state() == SessionController::State::LOCKED
               && (mode == WindowControlClient::Mode::Desktop
                   || (mode == WindowControlClient::Mode::Managed && lockConfirmed && !pendingSerial
                       && compositorState == WindowControlClient::LockState::Locked));
}

bool WindowController::canLaunchApplications() const
{
        return session.state() == SessionController::State::UNLOCKED
               && (mode == WindowControlClient::Mode::Desktop
                   || (mode == WindowControlClient::Mode::Managed && !pendingSerial
                       && compositorState == WindowControlClient::LockState::Unlocked));
}

void WindowController::requestUnlock(const QString &password)
{
        if (canUnlock())
                session.requestUnlock(password);
}

void WindowController::requestLock()
{
        session.lock();
}

void WindowController::changeMode(WindowControlClient::Mode next)
{
        if (mode == WindowControlClient::Mode::Failed)
                return;
        if (next == WindowControlClient::Mode::Failed) {
                fail(QStringLiteral("Window control connection failed"));
                return;
        }
        if (mode == WindowControlClient::Mode::Managed && next != mode) {
                fail(QStringLiteral("Window control connection lost"));
                return;
        }
        mode = next;
        if (mode == WindowControlClient::Mode::Desktop) {
                session.setUnlockConfirmationRequired(false);
        } else {
                session.setUnlockConfirmationRequired(true);
                session.lock();
                lockConfirmed = false;
                pendingSerial = 0;
        }
        emit stateChanged();
}

void WindowController::changeLockState(quint32 nextGeneration, WindowControlClient::LockState state)
{
        if (mode != WindowControlClient::Mode::Managed)
                return;
        if (nextGeneration == 0) {
                fail(QStringLiteral("Compositor lock generation exhausted"));
                return;
        }
        const bool changed = nextGeneration != generation;
        generation = nextGeneration;
        compositorState = state;
        if (state == WindowControlClient::LockState::AwaitingLockScreen) {
                if (changed || !pendingSerial)
                        prepareLockScreen();
        } else if (
                changed && pendingSerial && pendingLocked
                && state == WindowControlClient::LockState::Locked) {
                pendingGeneration = generation;
        } else if (
                changed
                || (state == WindowControlClient::LockState::Unlocked && session.isLocked()
                    && !pendingSerial)) {
                prepareLockScreen();
        }
        emit stateChanged();
}

void WindowController::prepareLockScreen()
{
        pendingSerial = 0;
        lockConfirmed = false;
        compositorState = WindowControlClient::LockState::AwaitingLockScreen;
        session.lock();
        emit lockScreenRequested();
        sendLock(true);
}

void WindowController::sendLock(bool locked)
{
        pendingGeneration = generation;
        pendingLocked = locked;
        pendingSerial = client.setLocked(generation, locked);
        if (!pendingSerial)
                fail(QStringLiteral("Could not request compositor lock transition"));
}

void WindowController::applyLock(quint32 serial, quint32 appliedGeneration, bool locked)
{
        if (mode != WindowControlClient::Mode::Managed || !pendingSerial || serial != pendingSerial
            || appliedGeneration != generation || appliedGeneration != pendingGeneration
            || locked != pendingLocked)
                return;
        pendingSerial = 0;
        lockConfirmed = locked;
        if (locked) {
                compositorState = WindowControlClient::LockState::Locked;
        } else {
                compositorState = WindowControlClient::LockState::Unlocked;
                session.confirmUnlock();
        }
        emit stateChanged();
}

void WindowController::sessionChanged()
{
        if (mode == WindowControlClient::Mode::Managed) {
                if (session.state() == SessionController::State::UNLOCKING) {
                        if (lockConfirmed
                            && compositorState == WindowControlClient::LockState::Locked)
                                sendLock(false);
                        else
                                fail(QStringLiteral(
                                        "Unlock requested without an enforced lock screen"));
                } else if (
                        session.state() == SessionController::State::LOCKED
                        && (compositorState == WindowControlClient::LockState::Unlocked
                            || (pendingSerial && !pendingLocked))) {
                        prepareLockScreen();
                }
        }
        emit stateChanged();
}

void WindowController::fail(const QString &message)
{
        qWarning().noquote() << "Window control:" << message;
        if (mode == WindowControlClient::Mode::Failed)
                return;
        mode = WindowControlClient::Mode::Failed;
        pendingSerial = 0;
        lockConfirmed = false;
        session.setUnlockConfirmationRequired(true);
        session.lock(QStringLiteral("Display session unavailable"));
        emit stateChanged();
}
