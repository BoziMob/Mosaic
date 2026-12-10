#pragma once

#include <QTimer>
#include <QWidget>

class QLabel;
class QPushButton;

class TopBar : public QWidget
{
        Q_OBJECT

public:
        TopBar();

        void setApplicationVisible(bool visible);
        void setWifiConnected(bool connected);

signals:
        void logoutRequested();
        void homeRequested();

protected:
        void showEvent(QShowEvent *event) override;
        void hideEvent(QHideEvent *event) override;

private:
        void refreshClock();

        QLabel *clock;
        QLabel *wifi;
        QPushButton *closeButton;
        QTimer clockTimer;
};
