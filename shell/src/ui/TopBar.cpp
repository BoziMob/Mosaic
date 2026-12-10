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
