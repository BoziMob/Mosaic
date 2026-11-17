#pragma once

#include "ApplicationInfo.h"
#include <QAbstractListModel>
#include <QList>
#include <QString>
#include <QVariant>
#include <optional>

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
                const QString &directory = QStringLiteral("/usr/share/mosaic/apps"),
                QObject *parent = nullptr);

        int rowCount(const QModelIndex &parent = QModelIndex()) const override;
        QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override;
        QHash<int, QByteArray> roleNames() const override;
        std::optional<ApplicationInfo> findById(const QString &id) const;

private:
        void loadApplicationList();

        QString applicationDirectory;
        QList<ApplicationInfo> applications;
};
