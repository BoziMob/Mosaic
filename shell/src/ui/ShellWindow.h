#pragma once

#include <QTimer>
#include <QWidget>

class QLabel;
class QLineEdit;
class QStackedWidget;

class ShellWindow : public QWidget
{
        Q_OBJECT

public:
        explicit ShellWindow(QWidget *parent = nullptr);

        void setLocked(bool locked);
        void setUnlockEnabled(bool enabled);
        void setErrorMessage(const QString &message);

signals:
        void unlockRequested(const QString &password);

protected:
        void showEvent(QShowEvent *event) override;
        void hideEvent(QHideEvent *event) override;

private:
        void refreshClock();
        bool locked = true;
        QStackedWidget *pages;
        QLineEdit *password;
        QLabel *clock;
        QLabel *error;
        QTimer clockTimer;
};
