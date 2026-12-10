#include "ClientFixture.h"
#include "WindowIdentityRegistry.h"

#include <fcntl.h>
#include <unistd.h>
#include <QTest>

using namespace mosaic;

class WindowIdentityTest : public QObject
{
        Q_OBJECT

        static ShellIdentity service(const ClientFixture &shell, std::uint8_t invocation = 1)
        {
                InvocationId id{};
                id[0] = invocation;
                return {*ProcessIdentity::fromPid(shell.pid()), id};
        }

private slots:
        void topBarRegistrationIsExclusiveAndFollowsLifetime()
        {
                ClientFixture shell, other;
                QVERIFY(shell.start());
                QVERIFY(other.start());
                auto current = service(shell);
                WindowIdentityRegistry registry([&] { return current; });
                const auto trusted = registry.addClient(shell.connection());
                const auto foreign = registry.addClient(other.connection());
                QVERIFY(trusted && foreign);
                const auto bar = registry.addWindow(*trusted, "top-bar");
                const auto replacement = registry.addWindow(*trusted, "top-bar");
                const auto notification = registry.addWindow(*trusted, "notification");
                const auto unrelated = registry.addWindow(*foreign, "top-bar");
                QVERIFY(bar && replacement && notification && unrelated);
                QVERIFY(!registry.registerTopBar(*trusted, *bar));
                QVERIFY(registry.authorizeShell(*trusted));
                QVERIFY(!registry.registerTopBar(*foreign, *unrelated));
                QVERIFY(!registry.registerTopBar(*trusted, *unrelated));
                QVERIFY(registry.registerNotification(*trusted, *notification));
                QVERIFY(!registry.registerTopBar(*trusted, *notification));
                const auto dialog = registry.addWindow(*trusted, "dialog", WindowRole::Dialog, *bar);
                QVERIFY(dialog);
                QVERIFY(!registry.registerTopBar(*trusted, *dialog));
                QVERIFY(registry.registerTopBar(*trusted, *bar));
                QVERIFY(registry.registerTopBar(*trusted, *bar));
                QVERIFY(!registry.registerTopBar(*trusted, *replacement));
                QVERIFY(!registry.registerNotification(*trusted, *bar));
                registry.removeWindow(*bar);
                QVERIFY(!registry.topBarWindow());
                QVERIFY(registry.notificationWindow() == notification);
                QVERIFY(registry.registerTopBar(*trusted, *replacement));
                current = service(shell, 2);
                QVERIFY(!registry.isShell(*trusted));
                QVERIFY(!registry.topBarWindow());
                QVERIFY(!registry.notificationWindow());
                QVERIFY(registry.authorizeShell(*trusted));
                QVERIFY(registry.registerTopBar(*trusted, *replacement));
                registry.removeClient(*trusted);
                QVERIFY(!registry.topBarWindow());
        }

        void notificationRegistrationFollowsShellAndSurfaceLifetime()
        {
                ClientFixture shell, other;
                QVERIFY(shell.start());
                QVERIFY(other.start());
                auto current = service(shell);
                WindowIdentityRegistry registry([&] { return current; });
                const auto trusted = registry.addClient(shell.connection());
                const auto foreign = registry.addClient(other.connection());
                QVERIFY(trusted && foreign);
                QVERIFY(registry.authorizeShell(*trusted));
                const auto first = registry.addWindow(*trusted, "card");
                const auto second = registry.addWindow(*trusted, "card");
                const auto unrelated = registry.addWindow(*foreign, "card");
                QVERIFY(first && second && unrelated);
                QVERIFY(!registry.registerNotification(*foreign, *unrelated));
                QVERIFY(!registry.registerNotification(*trusted, *unrelated));
                QVERIFY(registry.registerNotification(*trusted, *first));
                QVERIFY(registry.registerNotification(*trusted, *first));
                QVERIFY(!registry.registerNotification(*trusted, *second));
                QVERIFY(registry.notificationWindow() == first);
                registry.removeWindow(*first);
                QVERIFY(!registry.notificationWindow());
                QVERIFY(registry.registerNotification(*trusted, *second));
                current = service(shell, 2);
                QVERIFY(!registry.isShell(*trusted));
                QVERIFY(!registry.notificationWindow());
        }

        void processHandlesTrackTheOriginalPeer()
        {
                ClientFixture client;
                QVERIFY(client.start());
                const auto process = ProcessIdentity::fromPid(client.pid());
                const auto peer = ProcessIdentity::fromSocket(client.connection());
                QVERIFY(process);
                QVERIFY(peer);
                QVERIFY(peer->sameProcess(*process));
                QCOMPARE(peer->pid(), client.pid());
                QCOMPARE(peer->uid(), geteuid());
                QCOMPARE(peer->session(), client.pid());
                QVERIFY(fcntl(peer->pidfd(), F_GETFD) & FD_CLOEXEC);
                QVERIFY(!ProcessIdentity::fromSocket(-1));
                QVERIFY(!ProcessIdentity::fromPid(0));
                client.stop();
                QVERIFY(!peer->alive());
                QVERIFY(!peer->sameProcess(*process));
                QVERIFY(!ProcessIdentity::fromSocket(client.connection()));
        }

        void appIdsAndSharedUidDoNotAuthorizeTheShell()
        {
                ClientFixture shell;
                ClientFixture application;
                QVERIFY(shell.start());
                QVERIFY(application.start());
                std::optional<ShellIdentity> current = service(shell);
                WindowIdentityRegistry registry([&] { return current; });
                const auto app = registry.addClient(application.connection());
                QVERIFY(app);
                const auto spoofed = registry.addWindow(*app, "org.mosaic.shell");
                QVERIFY(spoofed);
                QCOMPARE(registry.window(*spoofed)->owner, WindowOwner::Unassigned);
                QVERIFY(!registry.authorizeShell(*app));
                QVERIFY(!registry.registerApplication(*app, "example", 1, application.pid()));
                QVERIFY(!registry.application(*app, 1));
                const auto trusted = registry.addClient(shell.connection());
                QVERIFY(trusted);
                QVERIFY(registry.authorizeShell(*trusted));
                const auto shellWindow = registry.addWindow(*trusted, "arbitrary-label");
                QVERIFY(shellWindow);
                QCOMPARE(registry.window(*shellWindow)->owner, WindowOwner::Shell);
                QVERIFY(registry.setAppId(*spoofed, "arbitrary-label"));
                QCOMPARE(registry.window(*spoofed)->owner, WindowOwner::Unassigned);
                current.reset();
                QVERIFY(!registry.isShell(*trusted));
                QCOMPARE(registry.window(*shellWindow)->owner, WindowOwner::Unassigned);
        }

        void helperDialogsAndLateWindowsKeepTheirLaunchIdentity()
        {
                ClientFixture shell;
                ClientFixture application;
                ClientFixture unrelated;
                QVERIFY(shell.start());
                QVERIFY(application.start(true));
                QVERIFY(unrelated.start());
                const auto current = service(shell);
                WindowIdentityRegistry registry([&] { return current; });
                const auto trusted = registry.addClient(shell.connection());
                QVERIFY(trusted);
                QVERIFY(registry.authorizeShell(*trusted));
                const auto main = registry.addClient(application.connection());
                QVERIFY(main);
                const auto primary = registry.addWindow(*main, "example");
                QVERIFY(primary);
                QCOMPARE(registry.window(*primary)->owner, WindowOwner::Unassigned);
                QVERIFY(registry.registerApplication(*trusted, "example", 7, application.pid()));
                QVERIFY(registry.application(*trusted, 7));
                QVERIFY(!registry.application(*trusted, 8));
                const auto helper = registry.addClient(application.connection(1));
                QVERIFY(helper);
                const auto dialog
                        = registry.addWindow(*helper, "helper-label", WindowRole::Dialog, *primary);
                QVERIFY(dialog);
                const auto popup = registry.addWindow(*helper, "", WindowRole::Popup, *dialog);
                const auto late = registry.addWindow(*main, "another-label");
                QVERIFY(popup);
                QVERIFY(late);
                const ApplicationIdentity expected{"example", 7, current.invocation};
                for (const auto id : {*primary, *dialog, *popup, *late}) {
                        const auto window = registry.window(id);
                        QVERIFY(window);
                        QCOMPARE(window->owner, WindowOwner::Application);
                        QVERIFY(window->application == expected);
                }
                const auto other = registry.addClient(unrelated.connection());
                QVERIFY(other);
                QVERIFY(!registry.addWindow(*other, "example", WindowRole::Dialog, *primary));
                const auto forged = registry.addWindow(*other, "example");
                QVERIFY(forged);
                QCOMPARE(registry.window(*forged)->owner, WindowOwner::Unassigned);
                registry.removeWindow(*primary);
                QVERIFY(!registry.window(*primary));
                QVERIFY(registry.window(*dialog));
                QVERIFY(!registry.window(*dialog)->parent);
                QVERIFY(registry.window(*popup));
                registry.removeClient(*helper);
                QVERIFY(!registry.window(*dialog));
                QVERIFY(!registry.window(*popup));
                QVERIFY(registry.window(*late));
        }

        void retiringARunDoesNotAdoptOldWindowsIntoItsReplacement()
        {
                ClientFixture shell;
                ClientFixture oldProcess;
                ClientFixture replacement;
                QVERIFY(shell.start());
                QVERIFY(oldProcess.start());
                QVERIFY(replacement.start());
                const auto current = service(shell);
                WindowIdentityRegistry registry([&] { return current; });
                const auto trusted = registry.addClient(shell.connection());
                QVERIFY(trusted);
                QVERIFY(registry.authorizeShell(*trusted));
                QVERIFY(registry.registerApplication(*trusted, "example", 1, oldProcess.pid()));
                const auto oldClient = registry.addClient(oldProcess.connection());
                QVERIFY(oldClient);
                const auto oldWindow = registry.addWindow(*oldClient, "example");
                QVERIFY(oldWindow);
                QVERIFY(registry.unregisterApplication(*trusted, 1));
                QVERIFY(!registry.unregisterApplication(*trusted, 1));
                QVERIFY(registry.registerApplication(*trusted, "example", 2, replacement.pid()));
                const auto newClient = registry.addClient(replacement.connection());
                QVERIFY(newClient);
                const auto newWindow = registry.addWindow(*newClient, "example");
                QVERIFY(newWindow);
                QCOMPARE(registry.window(*oldWindow)->owner, WindowOwner::Unassigned);
                QCOMPARE(registry.window(*newWindow)->application->runId, std::uint64_t(2));
                registry.removeClient(*oldClient);
                QVERIFY(!registry.window(*oldWindow));
                QVERIFY(registry.window(*newWindow));
        }

        void serviceRestartRevokesTheOldShellAndItsRunIds()
        {
                ClientFixture oldShell;
                ClientFixture newShell;
                ClientFixture application;
                QVERIFY(oldShell.start());
                QVERIFY(newShell.start());
                QVERIFY(application.start());
                std::optional<ShellIdentity> current = service(oldShell);
                WindowIdentityRegistry registry([&] { return current; });
                const auto oldControl = registry.addClient(oldShell.connection());
                QVERIFY(oldControl);
                QVERIFY(registry.authorizeShell(*oldControl));
                QVERIFY(registry.registerApplication(*oldControl, "example", 1, application.pid()));
                const auto client = registry.addClient(application.connection());
                QVERIFY(client);
                const auto oldWindow = registry.addWindow(*client, "example");
                QVERIFY(oldWindow);
                current = service(oldShell, 2);
                QVERIFY(!registry.isShell(*oldControl));
                QCOMPARE(registry.window(*oldWindow)->owner, WindowOwner::Unassigned);
                current = service(newShell, 3);
                QVERIFY(!registry.authorizeShell(*oldControl));
                QVERIFY(!registry.registerApplication(*oldControl, "example", 2, application.pid()));
                const auto newControl = registry.addClient(newShell.connection());
                QVERIFY(newControl);
                QVERIFY(registry.authorizeShell(*newControl));
                QVERIFY(registry.registerApplication(*newControl, "example", 1, application.pid()));
                QCOMPARE(
                        registry.window(*oldWindow)->application->shellInvocation,
                        current->invocation);
                registry.removeClient(*newControl);
                QCOMPARE(registry.window(*oldWindow)->owner, WindowOwner::Unassigned);
        }

        void invalidRegistrationsAndParentsAreRejected()
        {
                ClientFixture shell;
                ClientFixture application;
                QVERIFY(shell.start());
                QVERIFY(application.start(true));
                std::optional<ShellIdentity> current = service(shell, 0);
                WindowIdentityRegistry registry([&] { return current; });
                const auto trusted = registry.addClient(shell.connection());
                QVERIFY(trusted);
                QVERIFY(!registry.authorizeShell(*trusted));
                current = service(shell);
                QVERIFY(registry.authorizeShell(*trusted));
                QVERIFY(!registry.registerApplication(*trusted, "", 1, application.pid()));
                QVERIFY(!registry.registerApplication(*trusted, "example", 0, application.pid()));
                QVERIFY(!registry.registerApplication(*trusted, "example", 1, shell.pid()));
                const auto helper = ProcessIdentity::fromSocket(application.connection(1));
                QVERIFY(helper);
                QVERIFY(!registry.registerApplication(*trusted, "example", 1, helper->pid()));
                QVERIFY(registry.registerApplication(*trusted, "example", 1, application.pid()));
                QVERIFY(!registry.registerApplication(*trusted, "other", 1, application.pid()));
                QVERIFY(!registry.registerApplication(*trusted, "example", 2, application.pid()));
                QVERIFY(!registry.registerApplication(*trusted, "other", 2, application.pid()));
                QVERIFY(!registry.addClient(-1));
                QVERIFY(!registry.addWindow(static_cast<ClientId>(999), "example"));
                QVERIFY(!registry.addWindow(*trusted, "shell", WindowRole::Popup));
                QVERIFY(!registry.addWindow(
                        *trusted, "shell", WindowRole::Dialog, static_cast<WindowId>(999)));
                const auto primary = registry.addWindow(*trusted, "shell");
                QVERIFY(primary);
                QVERIFY(!registry.addWindow(*trusted, "shell", WindowRole::Primary, *primary));
                const auto child = registry.addWindow(*trusted, "shell-dialog");
                QVERIFY(child);
                QVERIFY(registry.setRelationship(*child, WindowRole::Dialog, *primary));
                QVERIFY(!registry.setRelationship(*primary, WindowRole::Dialog, *child));
                QVERIFY(!registry.setRelationship(*child, WindowRole::Dialog, *child));
                QVERIFY(!registry.setRelationship(
                        static_cast<WindowId>(999), WindowRole::Primary, std::nullopt));
                QVERIFY(registry.setRelationship(*child, WindowRole::Primary, std::nullopt));
                registry.removeWindow(*primary);
                const auto next = registry.addWindow(*trusted, "shell");
                QVERIFY(next);
                QVERIFY(*next != *primary);
                QVERIFY(!registry.setAppId(*primary, "stale"));
                shell.stop();
                QVERIFY(!registry.isShell(*trusted));
                QCOMPARE(registry.window(*next)->owner, WindowOwner::Unassigned);
        }
};

QTEST_GUILESS_MAIN(WindowIdentityTest)
#include "windowIdentityTest.moc"
