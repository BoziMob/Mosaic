#pragma once

#include "PamAuthenticationBackend.h"
#include <QObject>
#include <QString>
#include <QtQml/qqmlregistration.h>

class SessionController : public QObject
{
        Q_OBJECT
        QML_ELEMENT
        QML_SINGLETON

        Q_PROPERTY(bool locked READ isLocked NOTIFY stateChanged)
        Q_PROPERTY(QString error_msg READ getErrorMsg NOTIFY errorMsgChanged)

public:
        enum class State { LOCKED, AUTHENTICATING, UNLOCKED };
        Q_ENUM(State)

        explicit SessionController(QObject *parent = nullptr);

        QString getErrorMsg() const;
        bool isLocked() const;

        Q_INVOKABLE void lock();
        Q_INVOKABLE void requestUnlock(const QString &password);

signals:
        void stateChanged();
        void errorMsgChanged();

private:
        PamAuthenticationBackend authenticationBackend;
        quint64 m_requestId = 0;
        
        State m_state = State::LOCKED;
        QString error_msg;

        void setState(const State state);
        void setErrorMsg(const QString &msg);
};
