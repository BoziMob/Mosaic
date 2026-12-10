#pragma once

#include <QObject>
#include <QTimer>

class WifiStatus : public QObject
{
        Q_OBJECT

public:
        explicit WifiStatus(QObject *parent = nullptr);

        [[nodiscard]] bool isConnected() const;

signals:
        void connectedChanged(bool connected);

private:
        void refresh();

        QTimer timer;
        bool connected = false;
};
