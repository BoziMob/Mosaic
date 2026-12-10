#include "TopBar.h"

#include <QDateTime>
#include <QHBoxLayout>
#include <QLabel>
#include <QPushButton>

TopBar::TopBar()
        : QWidget(nullptr, Qt::Window | Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus)
        , clock(new QLabel(this))
        , closeButton(new QPushButton(tr("Close"), this))
{
        setObjectName("topBar");
        setAttribute(Qt::WA_ShowWithoutActivating);
        resize(480, 48);
        setStyleSheet("QWidget { background: #f0f3f6; color: black; font-size: 20px; }"
                      "QPushButton { border: 1px solid black; padding: 0 12px; }"
                      "QPushButton:pressed { background: black; color: white; }");

        clock->setObjectName("topBarClock");
        auto *logout = new QPushButton(tr("Log out"), this);
        logout->setObjectName("topBarLogoutButton");
        closeButton->setObjectName("topBarCloseButton");
        for (auto *button : {closeButton, logout}) {
                button->setMinimumSize(80, 44);
                button->setFocusPolicy(Qt::NoFocus);
        }
        closeButton->hide();

        auto *layout = new QHBoxLayout(this);
        layout->setContentsMargins(8, 2, 8, 2);
        layout->setSpacing(8);
        layout->addWidget(clock);
        layout->addStretch();
        layout->addWidget(closeButton);
        layout->addWidget(logout);
        connect(logout, &QPushButton::clicked, this, &TopBar::logoutRequested);
        connect(closeButton, &QPushButton::clicked, this, &TopBar::homeRequested);

        clockTimer.setSingleShot(true);
        clockTimer.setTimerType(Qt::PreciseTimer);
        connect(&clockTimer, &QTimer::timeout, this, &TopBar::refreshClock);
}

void TopBar::setApplicationVisible(bool visible)
{
        closeButton->setVisible(visible);
}

void TopBar::refreshClock()
{
        if (!isVisible())
                return;
        const auto now = QDateTime::currentDateTime();
        clock->setText(now.toString("hh:mm"));
        clockTimer.start(60000 - now.time().second() * 1000 - now.time().msec());
}

void TopBar::showEvent(QShowEvent *event)
{
        QWidget::showEvent(event);
        refreshClock();
}

void TopBar::hideEvent(QHideEvent *event)
{
        clockTimer.stop();
        QWidget::hideEvent(event);
}
