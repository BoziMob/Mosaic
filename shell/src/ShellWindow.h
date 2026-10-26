#pragma once

#include <QWidget>
#include <QTimer>

class SessionController;
class QLabel;
class QLineEdit;
class QStackedWidget;

class ShellWindow : public QWidget
{
public:
        explicit ShellWindow(SessionController &session, QWidget *parent = nullptr);

protected:
        void showEvent(QShowEvent *event) override;
        void hideEvent(QHideEvent *event) override;

private:
        void refreshSession();
        void refreshClock();
        SessionController &session;
        QStackedWidget *pages;
        QLineEdit *password;
        QLabel *clock;
        QLabel *error;
        QTimer clockTimer;
};
