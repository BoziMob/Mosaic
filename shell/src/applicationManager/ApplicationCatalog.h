#pragma once

#include "ApplicationInfo.h"
#include <optional>
#include <QAbstractListModel>
#include <QList>
#include <QString>
#include <QVariant>

class ApplicationCatalog : public QAbstractListModel
{
        Q_OBJECT

public:
        enum Roles {
                IdRole = Qt::UserRole + 1,
                NameRole,
                VersionRole,
                ExecutableRole,
                ArgumentsRole
        };
        Q_ENUM(Roles)

        explicit ApplicationCatalog(
                QString directory = QStringLiteral("/usr/share/mosaic/apps"),
                QObject *parent = nullptr);

        [[nodiscard]] int rowCount(const QModelIndex &parent = QModelIndex()) const override;
        [[nodiscard]] QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override;
        [[nodiscard]] QHash<int, QByteArray> roleNames() const override;
        [[nodiscard]] std::optional<ApplicationInfo> findById(const QString &id) const;

private:
        void loadApplicationList();
        static std::optional<ApplicationInfo> loadApplicationMetadata(const QString &path);

        QString applicationDirectory;
        QList<ApplicationInfo> applications;
};
