#include "PamAuthenticationBackend.h"
#include <cerrno>
#include <cstdlib>
#include <cstring>
#include <pwd.h>
#include <security/pam_appl.h>
#include <stdexcept>
#include <unistd.h>
#include <utility>
#include <vector>
#include <QByteArray>
#include <QFutureWatcher>
#include <QtConcurrentRun>

int PamAuthenticationBackend::conversationCallback(
        int messageCount, const pam_message **messages, pam_response **responses, void *appdata)
{
        if (responses == nullptr)
                return PAM_CONV_ERR;

        *responses = nullptr;
        if (messageCount <= 0 || messageCount > PAM_MAX_NUM_MSG || messages == nullptr
            || appdata == nullptr)
                return PAM_CONV_ERR;

        const auto *context = static_cast<const ConversationContext *>(appdata);
        auto *replies = static_cast<pam_response *>(
                std::calloc(static_cast<std::size_t>(messageCount), sizeof(pam_response)));
        if (replies == nullptr)
                return PAM_BUF_ERR;

        const auto fail = [replies, messageCount](int status) {
                for (int i = 0; i < messageCount; ++i)
                        std::free(replies[i].resp);
                std::free(replies);
                return status;
        };

        for (int i = 0; i < messageCount; ++i) {
                if (messages[i] == nullptr)
                        return fail(PAM_CONV_ERR);

                const QByteArray *answer = nullptr;
                switch (messages[i]->msg_style) {
                case PAM_PROMPT_ECHO_OFF:
                        answer = &context->password;
                        break;
                case PAM_PROMPT_ECHO_ON:
                        answer = &context->username;
                        break;
                case PAM_TEXT_INFO:
                case PAM_ERROR_MSG:
                        continue;
                default:
                        return fail(PAM_CONV_ERR);
                }

                const auto length = static_cast<std::size_t>(answer->size());
                if (std::memchr(answer->constData(), '\0', length) != nullptr)
                        return fail(PAM_CONV_ERR);

                replies[i].resp = static_cast<char *>(std::malloc(length + 1));
                if (replies[i].resp == nullptr)
                        return fail(PAM_BUF_ERR);

                std::memcpy(replies[i].resp, answer->constData(), length);
                replies[i].resp[length] = '\0';
        }

        *responses = replies;
        return PAM_SUCCESS;
}

void PamAuthenticationBackend::authenticate(quint64 request_id, QString password)
{
        auto *watcher = new QFutureWatcher<Result>(this);
        connect(watcher, &QFutureWatcher<Result>::finished, this, [this, watcher, request_id] {
                const Result result = watcher->result();
                watcher->deleteLater();
                emit authenticationFinished(request_id, result);
        });

        // The worker owns its input and does not access the backend object.
        watcher->setFuture(QtConcurrent::run([password = std::move(password)]() mutable {
                try {
                        return authenticateBlocking(std::move(password));
                } catch (...) {
                        return Result::BACKENDFAILURE;
                }
        }));
}

AuthenticationBackend::Result PamAuthenticationBackend::authenticateBlocking(QString password)
{
        const QByteArray username = getCurrentUsername();

        struct ConversationContext context
        {
                username, password.toUtf8()
        };

        pam_conv conversation{conversationCallback, &context};

        pam_handle_t *handle = nullptr;

        int status = pam_start("mosaic-shell", context.username.constData(), &conversation, &handle);
        if (status != PAM_SUCCESS)
                return Result::BACKENDFAILURE;

        status = pam_authenticate(handle, PAM_DISALLOW_NULL_AUTHTOK);
        if (status != PAM_SUCCESS) {
                pam_end(handle, status);
                return resolveResultFromPamStatus(status);
        }

        status = pam_acct_mgmt(handle, 0);
        if (status != PAM_SUCCESS) {
                pam_end(handle, status);
                return resolveResultFromPamStatus(status);
        }

        status = pam_end(handle, status);
        return resolveResultFromPamStatus(status);
}

QByteArray PamAuthenticationBackend::getCurrentUsername()
{
        passwd entry{};
        passwd *result = nullptr;
        std::vector<char> buffer(4096);

        int status;
        while (true) {
                status = getpwuid_r(getuid(), &entry, buffer.data(), buffer.size(), &result);

                if (status != ERANGE)
                        break;

                buffer.resize(buffer.size() * 2);
        }

        if (status != 0 || result == nullptr)
                throw std::runtime_error("Unable to resolve current user");

        return QByteArray(entry.pw_name);
}

AuthenticationBackend::Result PamAuthenticationBackend::resolveResultFromPamStatus(int status)
{
        switch (status) {
        case PAM_AUTH_ERR:
        case PAM_USER_UNKNOWN:
        case PAM_MAXTRIES:
        case PAM_PERM_DENIED:
        case PAM_ACCT_EXPIRED:
        case PAM_NEW_AUTHTOK_REQD:
        case PAM_AUTHTOK_EXPIRED:
                return Result::REJECTED;
        case PAM_SUCCESS:
                return Result::SUCCESS;
        default:
                return Result::BACKENDFAILURE;
        }
}
