#include "BatteryStatus.h"

#include <QDir>
#include <QFile>

BatteryStatus::BatteryStatus(const QString &supplyDirectory, QObject *parent)
        : QObject(parent)
        , supplyDirectory(supplyDirectory)
{
        connect(&timer, &QTimer::timeout, this, &BatteryStatus::refresh);
        refresh();
        timer.start(5000);
}

int BatteryStatus::percentage() const
{
        return charge;
}

bool BatteryStatus::isCharging() const
{
        return charging;
}

void BatteryStatus::refresh()
{
        int nextCharge = 100;
        bool nextCharging = false;
        const QDir supplies(supplyDirectory);
        for (const auto &name : supplies.entryList(QDir::Dirs | QDir::NoDotAndDotDot)) {
                const QDir battery(supplies.filePath(name));
                const auto read = [&](const QString &attribute) {
                        QFile file(battery.filePath(attribute));
                        return file.open(QIODevice::ReadOnly) ? file.readAll().trimmed()
                                                              : QByteArray();
                };
                if (read("type") != "Battery" || read("present") == "0" || read("scope") == "Device")
                        continue;
                bool valid = false;
                const int capacity = read("capacity").toInt(&valid);
                nextCharge = valid && capacity >= 0 && capacity <= 100 ? capacity : -1;
                nextCharging = read("status") == "Charging";
                break;
        }
        if (charge == nextCharge && charging == nextCharging)
                return;
        charge = nextCharge;
        charging = nextCharging;
        emit statusChanged(charge, charging);
}
