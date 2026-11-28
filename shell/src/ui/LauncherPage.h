#pragma once

#include <QWidget>

class QAbstractItemModel;

class LauncherPage : public QWidget
{
        Q_OBJECT

public:
        explicit LauncherPage(QAbstractItemModel &model, QWidget *parent = nullptr);

signals:
        void applicationRequested(const QString &id);
};
