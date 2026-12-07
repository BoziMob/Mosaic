#pragma once

#include "AuthenticationBackend.h"
#include <QObject>
#include <QString>

class SessionController : public QObject
{
        Q_OBJECT

        Q_PROPERTY(bool locked READ isLocked NOTIFY stateChanged)
        Q_PROPERTY(QString error_msg READ getErrorMsg NOTIFY errorMsgChanged)

public:
        enum class State { LOCKED, AUTHENTICATING, UNLOCKING, UNLOCKED };
        Q_ENUM(State)

        explicit SessionController(AuthenticationBackend &backend, QObject *parent = nullptr);

        [[nodiscard]] QString getErrorMsg() const;
        [[nodiscard]] bool isLocked() const;
        [[nodiscard]] State state() const { return m_state; }

        void lock(const QString &message = {});
        void requestUnlock(const QString &password);
        void setUnlockConfirmationRequired(bool required);
        void confirmUnlock();

signals:
        void stateChanged();
        void errorMsgChanged();

private:
        AuthenticationBackend &authenticationBackend;
        quint64 m_requestId = 0;
        bool unlockConfirmationRequired = false;
        
        State m_state = State::LOCKED;
        QString error_msg;

        void setState(State state);
        void setErrorMsg(const QString &msg);
};
