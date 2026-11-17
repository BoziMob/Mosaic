#include "ApplicationCatalog.h"

#include <algorithm>
#include <QDebug>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonParseError>
#include <QSet>

ApplicationCatalog::ApplicationCatalog(const QString &directory, QObject *parent)
        : QAbstractListModel(parent)
        , applicationDirectory(directory)
{
        loadApplicationList();
}

int ApplicationCatalog::rowCount(const QModelIndex &parent) const
{
        return parent.isValid() ? 0 : static_cast<int>(applications.size());
}

QVariant ApplicationCatalog::data(const QModelIndex &index, int role) const
{
        if (!index.isValid() || index.model() != this || index.column() != 0 || index.row() < 0
            || index.row() >= applications.size()) {
                return {};
        }

        const auto &application = applications.at(index.row());

        switch (role) {
        case Qt::DisplayRole:
        case NameRole:
                return application.name;
        case IdRole:
                return application.id;
        case VersionRole:
                return application.version;
        case ExecutableRole:
                return application.executable;
        case ArgumentsRole:
                return application.arguments;
        default:
                return {};
        }
}

QHash<int, QByteArray> ApplicationCatalog::roleNames() const
{
        auto roles = QAbstractListModel::roleNames();
        roles.insert(IdRole, "id");
        roles.insert(NameRole, "name");
        roles.insert(VersionRole, "version");
        roles.insert(ExecutableRole, "executable");
        roles.insert(ArgumentsRole, "arguments");
        return roles;
}

std::optional<ApplicationInfo> ApplicationCatalog::findById(const QString &id) const
{
        for (const auto &application : applications) {
                if (application.id == id) {
                        return application;
                }
        }
        return std::nullopt;
}

void ApplicationCatalog::loadApplicationList()
{
        const QFileInfo directoryInfo(applicationDirectory);
        if (!directoryInfo.exists()) {
                return;
        }

        if (!directoryInfo.isDir() || !directoryInfo.isReadable()) {
                qWarning().noquote()
                        << "Cannot read application catalogue:" << applicationDirectory;
                return;
        }

        const QDir directory(applicationDirectory);
        const auto entries = directory.entryList(QDir::Dirs | QDir::NoDotAndDotDot, QDir::Name);
        QSet<QString> loadedIds;
        for (const auto &entry : entries) {
                const QString path = directory.filePath(entry + "/info.json");
                const auto reportError = [&path](const QString &reason) {
                        qWarning().noquote() << "Skipping application metadata:" << path << reason;
                };

                QFile file(path);
                if (!file.open(QIODevice::ReadOnly)) {
                        reportError(file.errorString());
                        continue;
                }
                const QByteArray contents = file.readAll();
                if (file.error() != QFileDevice::NoError) {
                        reportError(file.errorString());
                        continue;
                }
                QJsonParseError parseError;
                const auto document = QJsonDocument::fromJson(contents, &parseError);
                if (parseError.error != QJsonParseError::NoError) {
                        reportError(parseError.errorString());
                        continue;
                }
                if (!document.isObject()) {
                        reportError("Expected a JSON object");
                        continue;
                }

                const auto metadata = document.object();
                const auto launchEntries = metadata.value("applications").toArray();
                if (launchEntries.size() != 1 || !launchEntries.first().isObject()) {
                        reportError("Expected exactly one object in applications");
                        continue;
                }
                const auto launch = launchEntries.first().toObject();

                ApplicationInfo application;
                application.id = metadata.value("id").toString();
                application.name = metadata.value("name").toObject().value("en").toString();
                application.version = metadata.value("version").toString();
                application.executable = launch.value("code").toString();
                if (application.id.trimmed().isEmpty() || application.name.trimmed().isEmpty()
                    || application.version.trimmed().isEmpty()) {
                        reportError("id, name.en and version must be nonempty strings");
                        continue;
                }
                if (launch.value("id").toString() != application.id
                    || launch.value("runtime").toString() != "native") {
                        reportError(
                                "Application ID must match package ID and runtime must be native");
                        continue;
                }

                const QFileInfo executable(application.executable);
                if (application.executable.contains(QChar::Null) || !executable.isAbsolute()
                    || !executable.isFile() || !executable.isExecutable()) {
                        reportError("code must reference an existing executable using an absolute "
                                    "path");
                        continue;
                }

                const auto arguments
                        = launch.value("runtimeParameters").toObject().value("arguments");
                if (!arguments.isArray()) {
                        reportError("runtimeParameters.arguments must be an array of strings");
                        continue;
                }
                bool validArguments = true;
                for (const auto &argument : arguments.toArray()) {
                        if (!argument.isString() || argument.toString().contains(QChar::Null)) {
                                validArguments = false;
                                break;
                        }
                        application.arguments.append(argument.toString());
                }
                if (!validArguments) {
                        reportError("Arguments must be strings without NUL characters");
                        continue;
                }
                if (loadedIds.contains(application.id)) {
                        reportError("Duplicate application ID: " + application.id);
                        continue;
                }

                loadedIds.insert(application.id);
                applications.append(application);
        }

        std::sort(applications.begin(), applications.end(), [](const auto &left, const auto &right) {
                if (left.name == right.name) {
                        return left.id < right.id;
                }
                return left.name < right.name;
        });
}
