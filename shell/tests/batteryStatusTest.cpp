#include "BatteryStatus.h"

#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QtTest>

class BatteryStatusTest : public QObject
{
        Q_OBJECT

private slots:
        void readingsAndFallback()
        {
                QTemporaryDir supplies;
                QVERIFY(supplies.isValid());
                BatteryStatus status(supplies.path());
                QCOMPARE(status.percentage(), 100);
                QVERIFY(!status.isCharging());
                QSignalSpy changes(&status, &BatteryStatus::statusChanged);
                const QDir directory(supplies.path());
                QVERIFY(directory.mkdir("BAT0"));
                const auto write = [&](const QString &name, const QByteArray &value) {
                        QFile file(directory.filePath("BAT0/" + name));
                        QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
                        QCOMPARE(file.write(value), value.size());
                };
                const auto refresh = [&] { QVERIFY(QMetaObject::invokeMethod(&status, "refresh")); };
                write("type", "Battery\n");
                write("capacity", "42\n");
                write("status", "Discharging\n");
                refresh();
                QCOMPARE(status.percentage(), 42);
                QVERIFY(!status.isCharging());
                QCOMPARE(changes.count(), 1);
                refresh();
                QCOMPARE(changes.count(), 1);
                write("capacity", "80\n");
                write("status", "Charging\n");
                refresh();
                QCOMPARE(status.percentage(), 80);
                QVERIFY(status.isCharging());
                write("capacity", "unknown\n");
                refresh();
                QCOMPARE(status.percentage(), -1);
                write("present", "0\n");
                refresh();
                QCOMPARE(status.percentage(), 100);
                QVERIFY(!status.isCharging());
                write("present", "1\n");
                write("scope", "Device\n");
                refresh();
                QCOMPARE(status.percentage(), 100);
        }
};

QTEST_GUILESS_MAIN(BatteryStatusTest)
#include "batteryStatusTest.moc"
