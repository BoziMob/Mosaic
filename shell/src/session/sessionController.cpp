#include "sessionController.h"

SessionController::SessionController(AuthenticationBackend &backend, QObject *parent)
        : QObject(parent), authenticationBackend(backend)
{
        connect(&authenticationBackend, 
                &AuthenticationBackend::authenticationFinished, 
                this,
                [this](const quint64 requestId, AuthenticationBackend::Result result) {
                if (requestId != m_requestId || m_state != State::AUTHENTICATING) {
                        return;
                }
                
                switch(result) {
                case AuthenticationBackend::Result::SUCCESS:
                        setErrorMsg("");
                        setState(State::UNLOCKED);
                        break;
                case AuthenticationBackend::Result::REJECTED:
                        setErrorMsg("Authentication rejected");
                        setState(State::LOCKED);
                        break;
                case AuthenticationBackend::Result::BACKENDFAILURE:
                        setErrorMsg("Authentication unavailable");
                        setState(State::LOCKED);
                        break;
                }
        });
}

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
        ++m_requestId;
        setErrorMsg("");
        setState(State::LOCKED);
}

void SessionController::requestUnlock(const QString &password)
{
        if (m_state != State::LOCKED) {
                return;
        }  
        
        setErrorMsg("");

        if (password.isEmpty()) {
                setErrorMsg("Password cannot be empty");
                return;
        }
        
        ++m_requestId;
        setState(State::AUTHENTICATING);
        authenticationBackend.authenticate(m_requestId, password);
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
