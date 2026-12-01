#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <sys/types.h>

namespace mosaic {

class ProcessIdentity
{
public:
        static std::optional<ProcessIdentity> fromPid(pid_t pid);
        static std::optional<ProcessIdentity> fromSocket(int socket);

        [[nodiscard]] pid_t pid() const { return processId; }
        [[nodiscard]] uid_t uid() const { return userId; }
        [[nodiscard]] pid_t processGroup() const { return groupId; }
        [[nodiscard]] pid_t session() const { return sessionId; }
        [[nodiscard]] int pidfd() const { return *descriptor; }
        [[nodiscard]] bool alive() const;
        [[nodiscard]] bool sameProcess(const ProcessIdentity &other) const;
        [[nodiscard]] bool belongsTo(const ProcessIdentity &leader) const;

private:
        ProcessIdentity() = default;
        static std::optional<ProcessIdentity> capture(int pidfd, pid_t pid);

        std::shared_ptr<int> descriptor;
        pid_t processId = 0;
        uid_t userId = 0;
        pid_t groupId = 0;
        pid_t sessionId = 0;
        std::uint64_t startTime = 0;
};

}
