#include "TopBar.h"
#include "LucideIcon.h"

#include <QDateTime>
#include <QHBoxLayout>
#include <QLabel>
#include <QPainter>
#include <QPushButton>

TopBar::TopBar()
        : QWidget(nullptr, Qt::Window | Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus)
        , clock(new QLabel(this))
        , wifi(new QLabel(this))
        , battery(new QLabel(this))
        , closeButton(new QPushButton(tr("Close"), this))
{
        setObjectName("topBar");
        setAttribute(Qt::WA_ShowWithoutActivating);
        resize(480, 48);
        setStyleSheet("QWidget { background: #f0f3f6; color: black; font-size: 20px; }"
                      "QPushButton { border: 1px solid black; padding: 0 12px; }"
                      "QPushButton:pressed { background: black; color: white; }");

        clock->setObjectName("topBarClock");
        wifi->setObjectName("topBarWifi");
        wifi->setFixedSize(32, 32);
        setWifiConnected(false);
        battery->setObjectName("topBarBattery");
        battery->setFixedSize(32, 32);
        setBatteryStatus(100, false);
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
        layout->addWidget(wifi);
        layout->addWidget(battery);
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

void TopBar::setWifiConnected(bool connected)
{
        const QColor color(connected ? "#334e68" : "#87929d");
        wifi->setPixmap(lucideIcon(connected ? QStringLiteral("wifi") : QStringLiteral("wifi-off"),
                                   color, QSize(32, 32), devicePixelRatioF()));
        const auto description = connected ? tr("Wi-Fi connected")
                                           : tr("Wi-Fi disconnected or unavailable");
        wifi->setToolTip(description);
        wifi->setAccessibleName(description);
}

void TopBar::setBatteryStatus(int percentage, bool charging)
{
        percentage = qBound(-1, percentage, 100);
        const auto ratio = devicePixelRatioF();
        QPixmap icon(QSize(32, 32) * ratio);
        icon.setDevicePixelRatio(ratio);
        icon.fill(Qt::transparent);
        QPainter painter(&icon);
        const QColor color(percentage < 0 ? "#87929d" : percentage <= 20 ? "#b45309" : "#334e68");
        const QString level = percentage < 0 && charging ? QStringLiteral("circle-help")
                              : percentage <= 0 ? QStringLiteral("battery")
                              : percentage <= 33 ? QStringLiteral("battery-low")
                              : percentage < 80 ? QStringLiteral("battery-medium")
                                                 : QStringLiteral("battery-full");
        const bool badge = charging || percentage < 0;
        const int size = badge ? 26 : 32;
        painter.drawPixmap(QPoint(0, (32 - size) / 2),
                           lucideIcon(level, color, QSize(size, size), ratio));
        if (badge) {
                const int x = 20;
                const int y = 19;
                painter.fillRect(QRect(x, y, 12, 13), QColor("#f0f3f6"));
                painter.drawPixmap(QPoint(x, y),
                                   lucideIcon(charging ? QStringLiteral("zap") : QStringLiteral("circle-help"),
                                              color, QSize(12, 12), ratio));
        }
        painter.end();
        battery->setPixmap(icon);
        auto description = percentage >= 0 ? tr("Battery: %1%").arg(percentage)
                                           : tr("Battery level unavailable");
        if (charging)
                description += tr(" (charging)");
        battery->setToolTip(description);
        battery->setAccessibleName(description);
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
