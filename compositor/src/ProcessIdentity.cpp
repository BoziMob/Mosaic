#include "ProcessIdentity.h"

#include <cerrno>
#include <fcntl.h>
#include <fstream>
#include <poll.h>
#include <sstream>
#include <string>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

namespace mosaic {

bool ProcessIdentity::alive() const
{
        pollfd event{pidfd(), POLLIN, 0};
        int result;
        do {
                result = poll(&event, 1, 0);
        } while (result < 0 && errno == EINTR);
        return result == 0;
}

std::optional<ProcessIdentity> ProcessIdentity::capture(int fd, pid_t pid)
{
        if (fd < 0)
                return std::nullopt;
        ProcessIdentity process;
        process.descriptor = std::shared_ptr<int>(new int(fd), [](int *descriptor) {
                close(*descriptor);
                delete descriptor;
        });
        if (pid <= 0 || !process.alive() || fcntl(fd, F_SETFD, FD_CLOEXEC) < 0)
                return std::nullopt;

        const auto base = "/proc/" + std::to_string(pid);
        std::ifstream stat(base + "/stat");
        std::string line;
        if (!std::getline(stat, line))
                return std::nullopt;
        const auto end = line.rfind(')');
        if (end == std::string::npos)
                return std::nullopt;
        std::istringstream fields(line.substr(end + 1));
        char state;
        pid_t parent;
        if (!(fields >> state >> parent >> process.groupId >> process.sessionId))
                return std::nullopt;
        std::string ignored;
        for (int field = 7; field < 22; ++field) {
                if (!(fields >> ignored))
                        return std::nullopt;
        }
        if (!(fields >> process.startTime))
                return std::nullopt;

        std::ifstream status(base + "/status");
        bool foundUser = false;
        while (std::getline(status, line)) {
                if (line.compare(0, 4, "Uid:") != 0)
                        continue;
                std::istringstream users(line.substr(4));
                uid_t realUser;
                foundUser = static_cast<bool>(users >> realUser >> process.userId);
                break;
        }
        if (!foundUser || !process.alive())
                return std::nullopt;
        process.processId = pid;
        return process;
}

std::optional<ProcessIdentity> ProcessIdentity::fromPid(pid_t pid)
{
        if (pid <= 0)
                return std::nullopt;
        return capture(static_cast<int>(syscall(SYS_pidfd_open, pid, 0)), pid);
}

std::optional<ProcessIdentity> ProcessIdentity::fromSocket(int socket)
{
        ucred credentials{};
        socklen_t size = sizeof(credentials);
        if (getsockopt(socket, SOL_SOCKET, SO_PEERCRED, &credentials, &size) < 0
            || size != sizeof(credentials))
                return std::nullopt;
        int fd = -1;
        size = sizeof(fd);
        if (getsockopt(socket, SOL_SOCKET, SO_PEERPIDFD, &fd, &size) < 0)
                return std::nullopt;
        auto process = capture(fd, credentials.pid);
        if (!process || process->uid() != credentials.uid)
                return std::nullopt;
        return process;
}

bool ProcessIdentity::sameProcess(const ProcessIdentity &other) const
{
        return processId == other.processId && userId == other.userId
               && startTime == other.startTime && alive() && other.alive();
}

bool ProcessIdentity::belongsTo(const ProcessIdentity &leader) const
{
        return userId == leader.userId && groupId == leader.processId
               && sessionId == leader.processId && alive() && leader.alive();
}

}
