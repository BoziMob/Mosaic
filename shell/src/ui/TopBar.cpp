#include "TopBar.h"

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
        const auto ratio = devicePixelRatioF();
        QPixmap icon(QSize(32, 32) * ratio);
        icon.setDevicePixelRatio(ratio);
        icon.fill(Qt::transparent);
        QPainter painter(&icon);
        painter.setRenderHint(QPainter::Antialiasing);
        const QColor color(connected ? "#334e68" : "#87929d");
        painter.setPen(QPen(color, 2.4, Qt::SolidLine, Qt::RoundCap));
        for (int radius : {22, 15, 8})
                painter.drawArc(
                        QRectF(16 - radius, 25 - radius, radius * 2, radius * 2), 45 * 16, 90 * 16);
        painter.setBrush(color);
        painter.setPen(Qt::NoPen);
        painter.drawEllipse(QPointF(16, 25), 1.8, 1.8);
        if (!connected) {
                painter.setPen(QPen(color, 2.4, Qt::SolidLine, Qt::RoundCap));
                painter.drawLine(QPointF(5, 5), QPointF(27, 27));
        }
        painter.end();
        wifi->setPixmap(icon);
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
        painter.setRenderHint(QPainter::Antialiasing);
        const QColor color(percentage < 0 ? "#87929d" : percentage <= 20 ? "#b45309" : "#334e68");
        painter.setPen(QPen(color, 2, Qt::SolidLine, Qt::RoundCap));
        painter.drawRoundedRect(QRectF(3, 8, 24, 16), 2, 2);
        painter.fillRect(QRectF(28, 13, 2, 6), color);
        if (percentage >= 0)
                painter.fillRect(QRectF(6, 11, 18 * percentage / 100.0, 10), color);
        else
                painter.drawText(QRectF(3, 8, 24, 16), Qt::AlignCenter, "?");
        if (charging) {
                const QPolygonF
                        bolt{QPointF(17, 7),
                             QPointF(11, 17),
                             QPointF(16, 17),
                             QPointF(14, 25),
                             QPointF(22, 14),
                             QPointF(17, 14)};
                painter.setPen(
                        QPen(QColor("#f0f3f6"), 2, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
                painter.setBrush(color);
                painter.drawPolygon(bolt);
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
