#pragma once

#include "ApplicationPresentationState.h"
#include <QList>
#include <QWidget>

class QAbstractItemModel;
class QLabel;

class LauncherPage : public QWidget
{
        Q_OBJECT

public:
        explicit LauncherPage(QAbstractItemModel &model, QWidget *parent = nullptr);

        void setApplicationStates(const QList<ApplicationPresentationState> &states);
        void setApplicationError(const QString &applicationName, const QString &message);

signals:
        void applicationRequested(const QString &id);

private:
        QLabel *applicationStatus;
        QLabel *applicationError;
};
