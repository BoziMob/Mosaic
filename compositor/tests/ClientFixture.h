#pragma once

#include <cstring>
#include <poll.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <vector>
#include <QCoreApplication>
#include <QProcess>
#include <QTemporaryDir>

class ClientFixture
{
public:
        ~ClientFixture()
        {
                stop();
                for (const int socket : sockets)
                        close(socket);
                if (listener >= 0)
                        close(listener);
        }

        bool start(bool helper = false)
        {
                const auto path = directory.filePath("wayland-test").toLocal8Bit();
                listener = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
                sockaddr_un address{};
                address.sun_family = AF_UNIX;
                if (!directory.isValid() || listener < 0
                    || static_cast<std::size_t>(path.size()) >= sizeof(address.sun_path))
                        return false;
                std::strcpy(address.sun_path, path.constData());
                if (bind(listener, reinterpret_cast<sockaddr *>(&address), sizeof(address)) < 0
                    || listen(listener, 4) < 0)
                        return false;
                process.setUnixProcessParameters(QProcess::UnixProcessFlag::CreateNewSession);
                QStringList arguments{QString::fromLocal8Bit(path)};
                if (helper)
                        arguments.append("helper");
                process.start(QCoreApplication::applicationDirPath() + "/identity-client", arguments);
                if (!process.waitForStarted(3000))
                        return false;
                for (int i = 0; i < (helper ? 2 : 1); ++i) {
                        pollfd ready{listener, POLLIN, 0};
                        if (poll(&ready, 1, 3000) != 1)
                                return false;
                        const int accepted = accept4(listener, nullptr, nullptr, SOCK_CLOEXEC);
                        if (accepted < 0)
                                return false;
                        sockets.push_back(accepted);
                }
                return true;
        }

        void stop()
        {
                if (process.state() == QProcess::NotRunning)
                        return;
                process.closeWriteChannel();
                if (!process.waitForFinished(3000)) {
                        process.kill();
                        process.waitForFinished(3000);
                }
        }

        pid_t pid() const { return static_cast<pid_t>(process.processId()); }
        int connection(std::size_t index = 0) const { return sockets.at(index); }

private:
        QTemporaryDir directory;
        QProcess process;
        int listener = -1;
        std::vector<int> sockets;
};
