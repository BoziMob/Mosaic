#pragma once

#include <QObject>
#include <QString>

class AuthenticationBackend : public QObject
{
        Q_OBJECT

public:
        enum class Result { SUCCESS, REJECTED, BACKENDFAILURE };
        Q_ENUM(Result)

        explicit AuthenticationBackend(QObject *parent = nullptr)
                : QObject(parent)
        {}

        virtual void authenticate(quint64 request_id, QString password) = 0;

signals:
        void authenticationFinished(quint64 request_id, Result result);
};
