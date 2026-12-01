#include <cerrno>
#include <cstring>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static int connectTo(const char *path)
{
        const int socket = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (socket < 0)
                return -1;
        sockaddr_un address{};
        address.sun_family = AF_UNIX;
        if (std::strlen(path) >= sizeof(address.sun_path)) {
                close(socket);
                return -1;
        }
        std::strcpy(address.sun_path, path);
        if (connect(socket, reinterpret_cast<sockaddr *>(&address), sizeof(address)) < 0) {
                close(socket);
                return -1;
        }
        return socket;
}

int main(int argc, char **argv)
{
        if (argc < 2)
                return 2;
        const int socket = connectTo(argv[1]);
        if (socket < 0)
                return 3;
        pid_t helper = 0;
        if (argc > 2) {
                helper = fork();
                if (helper < 0)
                        return 4;
                if (helper == 0) {
                        close(socket);
                        if (connectTo(argv[1]) < 0)
                                return 5;
                }
        }
        char byte;
        while (read(STDIN_FILENO, &byte, 1) < 0 && errno == EINTR) {
        }
        if (helper > 0) {
                while (waitpid(helper, nullptr, 0) < 0 && errno == EINTR) {
                }
        }
        return 0;
}
