#pragma once

#include <QObject>
#include <QString>
#include <QTimer>

class BatteryStatus : public QObject
{
        Q_OBJECT

public:
        explicit BatteryStatus(
                const QString &supplyDirectory = QStringLiteral("/sys/class/power_supply"),
                QObject *parent = nullptr);

        [[nodiscard]] int percentage() const;
        [[nodiscard]] bool isCharging() const;

signals:
        void statusChanged(int percentage, bool charging);

private slots:
        void refresh();

private:
        const QString supplyDirectory;
        QTimer timer;
        int charge = 100;
        bool charging = false;
};
