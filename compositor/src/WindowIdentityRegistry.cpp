#include "WindowIdentityRegistry.h"

#include <algorithm>
#include <limits>

namespace mosaic {

WindowIdentityRegistry::WindowIdentityRegistry(ShellIdentityProvider provider)
        : shellProvider(std::move(provider))
{}

void WindowIdentityRegistry::clearAuthorization()
{
        clearNotification();
        clearTopBar();
        shellClient.reset();
        shellIdentity.reset();
        applications.clear();
        for (auto &[id, client] : clients)
                client.application.reset();
}

bool WindowIdentityRegistry::refreshShell()
{
        if (!shellClient || !shellIdentity)
                return false;
        const auto current = shellProvider();
        const auto client = clients.find(*shellClient);
        if (!current || client == clients.end() || current->invocation != shellIdentity->invocation
            || !current->process.sameProcess(shellIdentity->process)
            || !current->process.sameProcess(client->second.process)) {
                clearAuthorization();
                return false;
        }
        return true;
}

bool WindowIdentityRegistry::authorizeShell(ClientId id)
{
        refreshShell();
        const auto client = clients.find(id);
        const auto current = shellProvider();
        if (client == clients.end() || !current
            || !current->process.sameProcess(client->second.process)
            || std::all_of(
                    current->invocation.begin(),
                    current->invocation.end(),
                    [](std::uint8_t byte) { return byte == 0; })
            || (shellClient && *shellClient != id))
                return false;
        shellIdentity = *current;
        shellClient = id;
        client->second.application.reset();
        return true;
}

bool WindowIdentityRegistry::isShell(ClientId client)
{
        return refreshShell() && shellClient == client;
}

void WindowIdentityRegistry::associate(Client &client)
{
        for (const auto &[runId, run] : applications) {
                if (client.process.belongsTo(run.leader)) {
                        client.application = run.identity;
                        return;
                }
        }
}

std::optional<ClientId> WindowIdentityRegistry::addClient(int socket)
{
        refreshShell();
        const auto process = ProcessIdentity::fromSocket(socket);
        if (!process || lastClientId == std::numeric_limits<std::uint64_t>::max())
                return std::nullopt;
        const auto id = static_cast<ClientId>(++lastClientId);
        auto [it, inserted] = clients.emplace(id, Client{*process, std::nullopt});
        associate(it->second);
        return id;
}

void WindowIdentityRegistry::removeClient(ClientId client)
{
        if (shellClient == client)
                clearAuthorization();
        for (auto it = windows.begin(); it != windows.end();) {
                if (it->second.client == client) {
                        const auto window = it->first;
                        ++it;
                        removeWindow(window);
                } else {
                        ++it;
                }
        }
        clients.erase(client);
}

bool WindowIdentityRegistry::registerApplication(
        ClientId shell, const std::string &catalogueId, std::uint64_t runId, pid_t leaderPid)
{
        if (!isShell(shell) || catalogueId.empty() || runId == 0 || applications.count(runId))
                return false;
        const auto leader = ProcessIdentity::fromPid(leaderPid);
        if (!leader || leader->uid() != shellIdentity->process.uid()
            || leader->pid() == shellIdentity->process.pid()
            || leader->processGroup() != leader->pid() || leader->session() != leader->pid())
                return false;
        for (const auto &[id, run] : applications) {
                if (run.identity.catalogueId == catalogueId || run.leader.sameProcess(*leader))
                        return false;
        }
        const ApplicationIdentity identity{catalogueId, runId, shellIdentity->invocation};
        applications.emplace(runId, Run{identity, *leader});
        for (auto &[id, client] : clients) {
                if (!client.application && shellClient != id)
                        associate(client);
        }
        return true;
}

bool WindowIdentityRegistry::unregisterApplication(ClientId shell, std::uint64_t runId)
{
        if (!isShell(shell) || applications.erase(runId) == 0)
                return false;
        for (auto &[id, client] : clients) {
                if (client.application && client.application->runId == runId)
                        client.application.reset();
        }
        return true;
}

WindowOwner WindowIdentityRegistry::owner(ClientId client) const
{
        const auto it = clients.find(client);
        if (it == clients.end() || !it->second.process.alive())
                return WindowOwner::Unassigned;
        if (shellClient == client)
                return WindowOwner::Shell;
        return it->second.application ? WindowOwner::Application : WindowOwner::Unassigned;
}

std::optional<ApplicationIdentity> WindowIdentityRegistry::application(
        ClientId shell, std::uint64_t runId)
{
        if (!isShell(shell))
                return std::nullopt;
        const auto it = applications.find(runId);
        return it == applications.end() ? std::nullopt : std::optional(it->second.identity);
}

bool WindowIdentityRegistry::validRelationship(
        ClientId client,
        WindowRole role,
        std::optional<WindowId> parent,
        std::optional<WindowId> self) const
{
        const auto connection = clients.find(client);
        if (connection == clients.end() || !connection->second.process.alive()
            || (role == WindowRole::Primary && parent) || (role != WindowRole::Primary && !parent))
                return false;
        if (parent) {
                const auto ancestor = windows.find(*parent);
                if (ancestor == windows.end())
                        return false;
                if (ancestor->second.client != client) {
                        const auto other = clients.find(ancestor->second.client);
                        if (other == clients.end() || !connection->second.application
                            || !other->second.process.alive()
                            || !(other->second.application == connection->second.application))
                                return false;
                }
                auto cursor = parent;
                while (cursor) {
                        if (cursor == self)
                                return false;
                        cursor = windows.at(*cursor).parent;
                }
        }
        return true;
}

std::optional<WindowId> WindowIdentityRegistry::addWindow(
        ClientId client, std::string appId, WindowRole role, std::optional<WindowId> parent)
{
        refreshShell();
        if (lastWindowId == std::numeric_limits<std::uint64_t>::max()
            || !validRelationship(client, role, parent))
                return std::nullopt;
        const auto id = static_cast<WindowId>(++lastWindowId);
        windows.emplace(
                id,
                WindowIdentity{
                        client,
                        role,
                        parent,
                        std::move(appId),
                        WindowOwner::Unassigned,
                        std::nullopt});
        return id;
}

bool WindowIdentityRegistry::registerNotification(ClientId shell, WindowId candidate)
{
        if (!isShell(shell) || topBar == candidate)
                return false;
        return registerShellSurface(shell, candidate, notification);
}

bool WindowIdentityRegistry::registerTopBar(ClientId shell, WindowId candidate)
{
        if (!isShell(shell) || notification == candidate)
                return false;
        return registerShellSurface(shell, candidate, topBar);
}

bool WindowIdentityRegistry::registerShellSurface(
        ClientId shell, WindowId candidate, std::optional<WindowId> &slot)
{
        if (slot && candidate != *slot)
                return false;
        const auto it = windows.find(candidate);
        if (it == windows.end() || it->second.client != shell
            || it->second.role != WindowRole::Primary || it->second.parent)
                return false;
        slot = candidate;
        return true;
}

bool WindowIdentityRegistry::setAppId(WindowId window, std::string appId)
{
        const auto it = windows.find(window);
        if (it == windows.end())
                return false;
        it->second.appId = std::move(appId);
        return true;
}

bool WindowIdentityRegistry::setRelationship(
        WindowId window, WindowRole role, std::optional<WindowId> parent)
{
        refreshShell();
        const auto it = windows.find(window);
        if (it == windows.end() || !validRelationship(it->second.client, role, parent, window))
                return false;
        it->second.role = role;
        it->second.parent = parent;
        return true;
}

void WindowIdentityRegistry::removeWindow(WindowId window)
{
        if (notification == window)
                clearNotification();
        if (topBar == window)
                clearTopBar();
        if (windows.erase(window) == 0)
                return;
        for (auto &[id, child] : windows) {
                if (child.parent == window)
                        child.parent.reset();
        }
}

std::optional<WindowIdentity> WindowIdentityRegistry::window(WindowId window)
{
        refreshShell();
        const auto it = windows.find(window);
        if (it == windows.end())
                return std::nullopt;
        auto identity = it->second;
        identity.owner = owner(identity.client);
        if (identity.owner == WindowOwner::Application)
                identity.application = clients.at(identity.client).application;
        return identity;
}

}
