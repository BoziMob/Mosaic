#pragma once

#include "ApplicationPresentationState.h"
#include <QList>
#include <QTimer>
#include <QWidget>

class LauncherPage;
class QAbstractItemModel;
class QLabel;
class QLineEdit;
class QStackedWidget;

class ShellWindow : public QWidget
{
        Q_OBJECT

public:
        explicit ShellWindow(QAbstractItemModel &applications, QWidget *parent = nullptr);

        void setLocked(bool locked);
        void setUnlockEnabled(bool enabled);
        void setErrorMessage(const QString &message);
        void setApplicationStates(const QList<ApplicationPresentationState> &states);
        void setApplicationError(const QString &applicationName, const QString &message);

signals:
        void unlockRequested(const QString &password);
        void applicationRequested(const QString &id);
        void applicationStopRequested(const QString &id);
        void homeRequested();
        void logoutRequested();

protected:
        void showEvent(QShowEvent *event) override;
        void hideEvent(QHideEvent *event) override;

private:
        void refreshClock();
        bool locked = true;
        QStackedWidget *pages;
        LauncherPage *launcher;
        QLineEdit *password;
        QLabel *clock;
        QLabel *error;
        QTimer clockTimer;
};
