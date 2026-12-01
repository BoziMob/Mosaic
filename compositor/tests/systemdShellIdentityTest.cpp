#include "SystemdShellIdentity.h"
#include "ClientFixture.h"

#include <atomic>
#include <cerrno>
#include <cstring>
#include <sys/stat.h>
#include <systemd/sd-bus.h>
#include <thread>
#include <QTest>

using namespace mosaic;

class SystemdFixture
{
public:
        explicit SystemdFixture(pid_t pid)
                : mainPid(pid)
        {
                invocation[0] = 1;
        }

        ~SystemdFixture()
        {
                stopping = true;
                if (worker.joinable())
                        worker.join();
                sd_bus_unref(bus);
                if (environmentChanged) {
                        if (hadAddress)
                                qputenv("DBUS_SYSTEM_BUS_ADDRESS", previousAddress);
                        else
                                qunsetenv("DBUS_SYSTEM_BUS_ADDRESS");
                }
                daemon.terminate();
                if (!daemon.waitForFinished(3000)) {
                        daemon.kill();
                        daemon.waitForFinished(3000);
                }
        }

        bool start()
        {
                daemon.start("dbus-daemon", {"--session", "--nofork", "--print-address=1"});
                if (!daemon.waitForStarted(3000))
                        return false;
                QByteArray address;
                while (!address.contains('\n')) {
                        if (!daemon.waitForReadyRead(3000))
                                return false;
                        address += daemon.readAllStandardOutput();
                }
                address = address.left(address.indexOf('\n'));
                if (sd_bus_new(&bus) < 0 || sd_bus_set_address(bus, address.constData()) < 0
                    || sd_bus_set_bus_client(bus, 1) < 0 || sd_bus_start(bus) < 0
                    || sd_bus_request_name(bus, "org.freedesktop.systemd1", 0) < 0)
                        return false;
                static const sd_bus_vtable manager[]
                        = {SD_BUS_VTABLE_START(0),
                           SD_BUS_METHOD("GetUnit", "s", "o", getUnit, SD_BUS_VTABLE_UNPRIVILEGED),
                           SD_BUS_METHOD(
                                   "GetUnitByPIDFD",
                                   "h",
                                   "osay",
                                   getMembership,
                                   SD_BUS_VTABLE_UNPRIVILEGED),
                           SD_BUS_VTABLE_END};
                static const sd_bus_vtable service[]
                        = {SD_BUS_VTABLE_START(0),
                           SD_BUS_PROPERTY("MainPID", "u", getPid, 0, 0),
                           SD_BUS_VTABLE_END};
                static const sd_bus_vtable unit[]
                        = {SD_BUS_VTABLE_START(0),
                           SD_BUS_PROPERTY("InvocationID", "ay", getInvocation, 0, 0),
                           SD_BUS_VTABLE_END};
                if (sd_bus_add_object_vtable(
                            bus,
                            nullptr,
                            "/org/freedesktop/systemd1",
                            "org.freedesktop.systemd1.Manager",
                            manager,
                            this)
                            < 0
                    || sd_bus_add_object_vtable(
                               bus,
                               nullptr,
                               unitPath,
                               "org.freedesktop.systemd1.Service",
                               service,
                               this)
                               < 0
                    || sd_bus_add_object_vtable(
                               bus, nullptr, unitPath, "org.freedesktop.systemd1.Unit", unit, this)
                               < 0)
                        return false;
                previousAddress = qgetenv("DBUS_SYSTEM_BUS_ADDRESS");
                hadAddress = qEnvironmentVariableIsSet("DBUS_SYSTEM_BUS_ADDRESS");
                qputenv("DBUS_SYSTEM_BUS_ADDRESS", address);
                environmentChanged = true;
                worker = std::thread([this] {
                        while (!stopping) {
                                const int result = sd_bus_process(bus, nullptr);
                                if (result < 0)
                                        break;
                                if (result == 0)
                                        sd_bus_wait(bus, 10000);
                        }
                });
                return true;
        }

        bool wrongUnit = false;
        bool changeInvocation = false;
        bool changeMainPid = false;
        bool unavailable = false;

private:
        static constexpr auto unitPath = "/org/freedesktop/systemd1/unit/mosaic_2dshell_2eservice";

        static int getUnit(sd_bus_message *request, void *data, sd_bus_error *)
        {
                auto &fixture = *static_cast<SystemdFixture *>(data);
                const char *name = nullptr;
                if (fixture.unavailable || sd_bus_message_read(request, "s", &name) < 0
                    || std::strcmp(name, "mosaic-shell.service") != 0)
                        return -ENOENT;
                return sd_bus_reply_method_return(request, "o", unitPath);
        }

        static int getMembership(sd_bus_message *request, void *data, sd_bus_error *)
        {
                auto &fixture = *static_cast<SystemdFixture *>(data);
                int fd;
                if (sd_bus_message_read(request, "h", &fd) < 0)
                        return -EINVAL;
                const auto process = ProcessIdentity::fromPid(fixture.mainPid);
                struct stat received
                {
                }, expected{};
                if (!process || fstat(fd, &received) < 0 || fstat(process->pidfd(), &expected) < 0
                    || received.st_ino != expected.st_ino)
                        return -EINVAL;
                sd_bus_message *reply = nullptr;
                int status = sd_bus_message_new_method_return(request, &reply);
                if (status >= 0)
                        status = sd_bus_message_append(
                                reply,
                                "os",
                                unitPath,
                                fixture.wrongUnit ? "other.service" : "mosaic-shell.service");
                if (status >= 0)
                        status = sd_bus_message_append_array(
                                reply, 'y', fixture.invocation.data(), fixture.invocation.size());
                if (status >= 0)
                        status = sd_bus_send(sd_bus_message_get_bus(request), reply, nullptr);
                sd_bus_message_unref(reply);
                return status;
        }

        static int getPid(
                sd_bus *,
                const char *,
                const char *,
                const char *,
                sd_bus_message *reply,
                void *data,
                sd_bus_error *)
        {
                auto &fixture = *static_cast<SystemdFixture *>(data);
                const auto pid = fixture.mainPid
                                 + (fixture.changeMainPid && fixture.pidReads++ > 0 ? 1 : 0);
                return sd_bus_message_append(reply, "u", pid);
        }

        static int getInvocation(
                sd_bus *,
                const char *,
                const char *,
                const char *,
                sd_bus_message *reply,
                void *data,
                sd_bus_error *)
        {
                auto &fixture = *static_cast<SystemdFixture *>(data);
                auto invocation = fixture.invocation;
                if (fixture.changeInvocation)
                        ++invocation[0];
                return sd_bus_message_append_array(reply, 'y', invocation.data(), invocation.size());
        }

        std::uint32_t mainPid;
        InvocationId invocation{};
        int pidReads = 0;
        QProcess daemon;
        sd_bus *bus = nullptr;
        std::atomic_bool stopping = false;
        std::thread worker;
        bool environmentChanged = false;
        bool hadAddress = false;
        QByteArray previousAddress;
};

class SystemdShellIdentityTest : public QObject
{
        Q_OBJECT

private slots:
        void authoritativeMainProcessIsResolvedUsingItsPidfd()
        {
                ClientFixture shell;
                QVERIFY(shell.start());
                SystemdFixture systemd(shell.pid());
                QVERIFY(systemd.start());
                const auto identity = readSystemdShellIdentity();
                QVERIFY(identity);
                QCOMPARE(identity->process.pid(), shell.pid());
                QCOMPARE(identity->invocation[0], std::uint8_t(1));
                const auto peer = ProcessIdentity::fromSocket(shell.connection());
                QVERIFY(peer);
                QVERIFY(identity->process.sameProcess(*peer));
        }

        void failuresAndRestartsFailClosed_data()
        {
                QTest::addColumn<int>("scenario");
                QTest::newRow("wrong-unit") << 0;
                QTest::newRow("invocation-changed") << 1;
                QTest::newRow("main-pid-changed") << 2;
                QTest::newRow("service-unavailable") << 3;
        }

        void failuresAndRestartsFailClosed()
        {
                QFETCH(int, scenario);
                ClientFixture shell;
                QVERIFY(shell.start());
                SystemdFixture systemd(shell.pid());
                systemd.wrongUnit = scenario == 0;
                systemd.changeInvocation = scenario == 1;
                systemd.changeMainPid = scenario == 2;
                systemd.unavailable = scenario == 3;
                QVERIFY(systemd.start());
                QVERIFY(!readSystemdShellIdentity());
        }
};

QTEST_GUILESS_MAIN(SystemdShellIdentityTest)
#include "systemdShellIdentityTest.moc"
