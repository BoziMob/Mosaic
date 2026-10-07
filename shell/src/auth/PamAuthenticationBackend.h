#pragma once

#include "AuthenticationBackend.h"

#include <QByteArray>
#include <QObject>
#include <QString>

struct pam_message;
struct pam_response;

class PamAuthenticationBackend : public AuthenticationBackend
{
public:
        explicit PamAuthenticationBackend(QObject *parent = nullptr)
                : AuthenticationBackend(parent)
        {}

        void authenticate(quint64 request_id, QString password) override;

private:
        struct ConversationContext
        {
                QByteArray username;
                QByteArray password;
        };

        static Result authenticateBlocking(QString password);

        static QByteArray getCurrentUsername();

        static Result resolveResultFromPamStatus(int status);

        static int conversationCallback(
                int messageCount,
                const pam_message **messages,
                pam_response **responses,
                void *appdata);
};
