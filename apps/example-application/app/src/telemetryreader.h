#pragma once

#include <QByteArray>
#include <QString>

struct TelemetrySnapshot
{
    enum class Status
    {
        Available,
        Stale,
        Unavailable
    };

    Status status = Status::Unavailable;
    qint64 sequence = 0;
    double temperatureC = 0.0;
    qint64 timestampMs = 0;
};

TelemetrySnapshot readTelemetryFile(const QString &path, qint64 nowMs);
TelemetrySnapshot parseTelemetry(const QByteArray &json, qint64 nowMs);
