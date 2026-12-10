#pragma once

#include "WindowIdentity.h"
#include <map>
#include <utility>

namespace mosaic {

class WindowIdentityRegistry
{
public:
        explicit WindowIdentityRegistry(ShellIdentityProvider provider = readSystemdShellIdentity);

        std::optional<ClientId> addClient(int socket);
        void removeClient(ClientId client);
        bool authorizeShell(ClientId client);
        bool isShell(ClientId client);
        bool registerApplication(
                ClientId shell,
                const std::string &catalogueId,
                std::uint64_t runId,
                pid_t leaderPid);
        bool unregisterApplication(ClientId shell, std::uint64_t runId);
        std::optional<ApplicationIdentity> application(ClientId shell, std::uint64_t runId);

        std::optional<WindowId> addWindow(
                ClientId client,
                std::string appId,
                WindowRole role = WindowRole::Primary,
                std::optional<WindowId> parent = std::nullopt);
        bool registerNotification(ClientId shell, WindowId window);
        void clearNotification() { notification.reset(); }
        [[nodiscard]] std::optional<WindowId> notificationWindow() const { return notification; }
        bool registerTopBar(ClientId shell, WindowId window);
        void clearTopBar() { topBar.reset(); }
        [[nodiscard]] std::optional<WindowId> topBarWindow() const { return topBar; }
        bool setAppId(WindowId window, std::string appId);
        bool setRelationship(WindowId window, WindowRole role, std::optional<WindowId> parent);
        void removeWindow(WindowId window);
        std::optional<WindowIdentity> window(WindowId window);

private:
        struct Client
        {
                ProcessIdentity process;
                std::optional<ApplicationIdentity> application;
        };

        struct Run
        {
                ApplicationIdentity identity;
                ProcessIdentity leader;
        };

        bool refreshShell();
        bool registerShellSurface(ClientId shell, WindowId candidate, std::optional<WindowId> &slot);
        void clearAuthorization();
        void associate(Client &client);
        WindowOwner owner(ClientId client) const;
        bool validRelationship(
                ClientId client,
                WindowRole role,
                std::optional<WindowId> parent,
                std::optional<WindowId> self = std::nullopt) const;

        ShellIdentityProvider shellProvider;
        std::optional<ShellIdentity> shellIdentity;
        std::optional<ClientId> shellClient;
        std::optional<WindowId> notification;
        std::optional<WindowId> topBar;
        std::map<ClientId, Client> clients;
        std::map<std::uint64_t, Run> applications;
        std::map<WindowId, WindowIdentity> windows;
        std::uint64_t lastClientId = 0;
        std::uint64_t lastWindowId = 0;
};

}
