#include "sessionController.h"

SessionController::SessionController(QObject *parent)
        : QObject(parent)
{}

QString SessionController::getErrorMsg() const
{
        return error_msg;
}

bool SessionController::isLocked() const
{
        return m_state != State::UNLOCKED;
}

void SessionController::lock()
{
        setState(State::LOCKED);
}

void SessionController::requestUnlock(const QString &password)
{
        if (password.isEmpty()) {
                setErrorMsg("Password cannot be empty");
                return;
        }

        setState(State::AUTHENTICATING);

        // TODO Implement logic for checking password
        if (password == "root") {
                setState(State::UNLOCKED);
        } else {
                setState(State::LOCKED);
                setErrorMsg("Incorrect Password");
        }
}

void SessionController::setState(const State state)
{
        if (m_state == state)
                return;

        m_state = state;
        emit stateChanged();
}

void SessionController::setErrorMsg(const QString &msg)
{
        if (error_msg == msg)
                return;

        error_msg = msg;
        emit errorMsgChanged();
}
