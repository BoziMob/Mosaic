#include <QCommandLineParser>
#include <QCoreApplication>
#include <QDateTime>
#include <QFileDevice>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSaveFile>
#include <QTimer>

#include <cstdio>

namespace {

constexpr auto defaultOutputPath = "/run/example-application/telemetry.json";
constexpr int intervalMs = 1000;

bool writeSnapshot(const QString &path, quint64 sequence)
{
        QJsonObject snapshot;
        snapshot.insert(QStringLiteral("schema_version"), 1);
        snapshot.insert(QStringLiteral("sequence"), static_cast<qint64>(sequence));
        snapshot.insert(QStringLiteral("temperature_c"), 20 + static_cast<int>(sequence % 21));
        snapshot.insert(QStringLiteral("timestamp_ms"), QDateTime::currentMSecsSinceEpoch());

        QSaveFile file(path);
        if (!file.open(QIODevice::WriteOnly)) {
                std::fprintf(
                        stderr,
                        "telemetry: cannot open %s: %s\n",
                        qPrintable(path),
                        qPrintable(file.errorString()));
                return false;
        }

        const auto readablePermissions = QFileDevice::ReadOwner | QFileDevice::WriteOwner
                                         | QFileDevice::ReadGroup | QFileDevice::ReadOther;
        if (!file.setPermissions(readablePermissions)) {
                std::fprintf(
                        stderr,
                        "telemetry: cannot set permissions on %s: %s\n",
                        qPrintable(path),
                        qPrintable(file.errorString()));
                return false;
        }

        const auto data = QJsonDocument(snapshot).toJson(QJsonDocument::Compact);
        if (file.write(data) != data.size()) {
                std::fprintf(
                        stderr,
                        "telemetry: cannot write %s: %s\n",
                        qPrintable(path),
                        qPrintable(file.errorString()));
                return false;
        }

        if (!file.commit()) {
                std::fprintf(
                        stderr,
                        "telemetry: cannot replace %s: %s\n",
                        qPrintable(path),
                        qPrintable(file.errorString()));
                return false;
        }

        return true;
}

} // namespace

int main(int argc, char *argv[])
{
        QCoreApplication app(argc, argv);
        QCoreApplication::setApplicationName(QStringLiteral("example-application-telemetry"));
        QCoreApplication::setApplicationVersion(QStringLiteral("1.0"));

        QCommandLineParser parser;
        parser.setApplicationDescription(
                QStringLiteral("Writes synthetic example-application telemetry."));
        parser.addHelpOption();
        parser.addVersionOption();
        QCommandLineOption outputOption(
                QStringList{QStringLiteral("o"), QStringLiteral("output")},
                QStringLiteral("Snapshot file path."),
                QStringLiteral("path"),
                QString::fromLatin1(defaultOutputPath));
        parser.addOption(outputOption);
        parser.process(app);
        const auto outputPath = parser.value(outputOption);

        if (!writeSnapshot(outputPath, 0)) {
                return 1;
        }

        quint64 sequence = 1;
        const auto writeNextSnapshot = [&]() {
                if (!writeSnapshot(outputPath, sequence)) {
                        app.exit(1);
                        return;
                }
                ++sequence;
        };

        QTimer timer;
        timer.setInterval(intervalMs);
        QObject::connect(&timer, &QTimer::timeout, &app, writeNextSnapshot);
        timer.start();
        return app.exec();
}
