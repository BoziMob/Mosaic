#include "WifiStatus.h"

#include <algorithm>
#include <QNetworkInterface>

WifiStatus::WifiStatus(QObject *parent)
        : QObject(parent)
{
        connect(&timer, &QTimer::timeout, this, &WifiStatus::refresh);
        refresh();
        timer.start(2000);
}

bool WifiStatus::isConnected() const
{
        return connected;
}

void WifiStatus::refresh()
{
        const auto interfaces = QNetworkInterface::allInterfaces();
        const bool active
                = std::any_of(interfaces.cbegin(), interfaces.cend(), [](const auto &interface) {
                          return interface.type() == QNetworkInterface::Wifi
                                 && interface.flags().testFlag(QNetworkInterface::IsUp)
                                 && interface.flags().testFlag(QNetworkInterface::IsRunning);
                  });
        if (active == connected)
                return;
        connected = active;
        emit connectedChanged(connected);
}
