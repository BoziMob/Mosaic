#include "telemetryreader.h"

#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonParseError>

#include <cmath>

namespace {
constexpr qsizetype MaxTelemetryFileSize = 4096;
constexpr qint64 MaxExactJsonInteger = 9007199254740991LL;
constexpr qint64 StaleAfterMs = 3000;

bool readInteger(const QJsonValue &value, qint64 *result)
{
        if (!value.isDouble())
                return false;
        const double number = value.toDouble();
        if (!std::isfinite(number) || number < 0.0 || number > MaxExactJsonInteger
            || std::floor(number) != number)
                return false;
        *result = static_cast<qint64>(number);
        return true;
}
} // namespace

TelemetrySnapshot parseTelemetry(const QByteArray &json, qint64 nowMs)
{
        TelemetrySnapshot result;
        if (json.isEmpty() || json.size() > MaxTelemetryFileSize)
                return result;

        QJsonParseError error;
        const QJsonDocument document = QJsonDocument::fromJson(json, &error);
        if (error.error != QJsonParseError::NoError || !document.isObject())
                return result;

        const QJsonObject object = document.object();
        qint64 schemaVersion = 0;
        if (!readInteger(object.value(QStringLiteral("schema_version")), &schemaVersion)
            || schemaVersion != 1
            || !readInteger(object.value(QStringLiteral("sequence")), &result.sequence)
            || !readInteger(object.value(QStringLiteral("timestamp_ms")), &result.timestampMs))
                return result;

        const QJsonValue temperature = object.value(QStringLiteral("temperature_c"));
        if (!temperature.isDouble())
                return result;
        result.temperatureC = temperature.toDouble();
        if (!std::isfinite(result.temperatureC) || result.temperatureC < 20.0
            || result.temperatureC > 40.0)
                return result;

        if (result.timestampMs > nowMs && result.timestampMs - nowMs > StaleAfterMs)
                return {};
        result.status = nowMs > result.timestampMs && nowMs - result.timestampMs > StaleAfterMs
                                ? TelemetrySnapshot::Status::Stale
                                : TelemetrySnapshot::Status::Available;
        return result;
}

TelemetrySnapshot readTelemetryFile(const QString &path, qint64 nowMs)
{
        QFile file(path);
        if (!file.open(QIODevice::ReadOnly) || file.size() > MaxTelemetryFileSize)
                return {};
        return parseTelemetry(file.read(MaxTelemetryFileSize + 1), nowMs);
}
