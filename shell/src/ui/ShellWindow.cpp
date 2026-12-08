#include "ShellWindow.h"
#include "LauncherPage.h"
#include "NotificationCard.h"
#include <QDateTime>
#include <QLabel>
#include <QLineEdit>
#include <QStackedWidget>
#include <QVBoxLayout>

ShellWindow::ShellWindow(QAbstractItemModel &applications, QWidget *parent)
        : QWidget(parent)
        , pages(new QStackedWidget(this))
        , launcher(new LauncherPage(applications, pages))
        , password(new QLineEdit)
        , clock(new QLabel)
        , error(new QLabel)
        , lockLayout(new QBoxLayout(QBoxLayout::LeftToRight))
        , notification(new NotificationCard(this))
{
        setWindowTitle(tr("Mosaic"));
        resize(640, 480);
        setStyleSheet("QWidget { background: white; color: black; }"
                      "QLineEdit { border: 2px solid gainsboro; padding: 12px; }");
        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(0, 0, 0, 0);
        pages->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Ignored);
        layout->addWidget(pages);
        auto *lock = new QWidget;
        lock->setLayout(lockLayout);
        lockLayout->setContentsMargins(20, 20, 20, 20);
        lockLayout->setSpacing(16);
        auto *form = new QVBoxLayout;
        form->setSpacing(16);
        lockLayout->addLayout(form, 1);
        lockLayout->addWidget(notification, 1, Qt::AlignCenter);
        form->addStretch(1);
        clock->setAlignment(Qt::AlignCenter);
        clock->setStyleSheet("font-size: 64px;");
        form->addWidget(clock);
        password->setObjectName("password");
        password->setMaximumWidth(320);
        password->setAlignment(Qt::AlignCenter);
        password->setPlaceholderText("****");
        password->setStyleSheet("font-size: 34px;");
        password->setEchoMode(QLineEdit::Password);
        password->setInputMethodHints(
                Qt::ImhHiddenText | Qt::ImhSensitiveData | Qt::ImhNoPredictiveText);
        form->addWidget(password, 0, Qt::AlignHCenter);
        error->setObjectName("authenticationError");
        error->setWordWrap(true);
        error->setAlignment(Qt::AlignCenter);
        form->addWidget(error);
        form->addStretch(1);
        pages->addWidget(lock);
        pages->addWidget(launcher);
        connect(launcher,
                &LauncherPage::applicationRequested,
                this,
                &ShellWindow::applicationRequested);
        connect(launcher,
                &LauncherPage::applicationStopRequested,
                this,
                &ShellWindow::applicationStopRequested);
        connect(launcher, &LauncherPage::homeRequested, this, [this] {
                launcher->setFocus();
                emit homeRequested();
        });
        connect(notification, &NotificationCard::closeRequested, this,
                &ShellWindow::notificationCloseRequested);
        connect(notification, &NotificationCard::handleRequested, this,
                &ShellWindow::notificationHandleRequested);
        connect(launcher, &LauncherPage::logoutRequested, this, &ShellWindow::logoutRequested);
        clockTimer.setSingleShot(true);
        clockTimer.setTimerType(Qt::PreciseTimer);
        connect(&clockTimer, &QTimer::timeout, this, &ShellWindow::refreshClock);
        connect(password, &QLineEdit::returnPressed, this, [this] {
                const QString input = password->text();
                password->clear();
                emit unlockRequested(input);
                password->setFocus();
        });
        password->setFocus();
}

void ShellWindow::setLocked(bool locked)
{
        if (this->locked == locked)
                return;
        this->locked = locked;
        pages->setCurrentIndex(locked ? 0 : 1);
        password->clear();
        if (locked) {
                lockLayout->addWidget(notification, 1, Qt::AlignCenter);
                password->setFocus();
                refreshClock();
        } else {
                lockLayout->removeWidget(notification);
                notification->setParent(this);
                clockTimer.stop();
                launcher->setFocus();
        }
        layoutNotification();
}

void ShellWindow::setUnlockEnabled(const bool enabled)
{
        if (password->isEnabled() == enabled)
                return;
        password->setEnabled(enabled);
        if (enabled && locked)
                password->setFocus();
}

void ShellWindow::setErrorMessage(const QString &message)
{
        error->setText(message);
}

void ShellWindow::setApplicationStates(const QList<ApplicationPresentationState> &states)
{
        launcher->setApplicationStates(states);
}

void ShellWindow::setApplicationError(const QString &applicationName, const QString &message)
{
        launcher->setApplicationError(applicationName, message);
}

void ShellWindow::showNotification(const QString &title, const QString &description, const bool critical)
{
        notification->setContent(title, description, critical);
        notification->show();
        notification->raise();
        layoutNotification();
}

void ShellWindow::clearNotification()
{
        notification->hide();
}

void ShellWindow::focusPassword()
{
        password->setFocus();
}

void ShellWindow::layoutNotification()
{
        if (locked) {
                const bool landscape = width() > height();
                lockLayout->setDirection(landscape ? QBoxLayout::LeftToRight
                                                   : QBoxLayout::TopToBottom);
                const auto margins = lockLayout->contentsMargins();
                const int availableWidth = width() - margins.left() - margins.right();
                const int availableHeight = height() - margins.top() - margins.bottom();
                const int maxWidth = landscape ? (availableWidth - lockLayout->spacing()) / 2
                                               : availableWidth;
                const int maxHeight = landscape ? availableHeight
                                                : (availableHeight - lockLayout->spacing()) / 2;
                const int cardWidth = qBound(1, maxWidth, 400);
                const int cardHeight = qMin(notification->preferredHeight(cardWidth),
                                            qMax(1, maxHeight));
                notification->setFixedSize(cardWidth, cardHeight);
                return;
        }
        if (notification->isHidden())
                return;
        const int cardWidth = qBound(1, width() - 24, 400);
        const int cardHeight = qMin(notification->preferredHeight(cardWidth),
                                    qMax(1, height() - 24));
        notification->setFixedSize(cardWidth, cardHeight);
        notification->setGeometry((width() - cardWidth) / 2, (height() - cardHeight) / 2,
                                  cardWidth, cardHeight);
}

void ShellWindow::refreshClock()
{
        if (!isVisible() || !locked)
                return;
        const QDateTime now = QDateTime::currentDateTime();
        clock->setText(now.toString("hh:mm"));
        clockTimer.start(60000 - (now.time().second() * 1000 + now.time().msec()));
}

void ShellWindow::showEvent(QShowEvent *event)
{
        QWidget::showEvent(event);
        refreshClock();
}

void ShellWindow::hideEvent(QHideEvent *event)
{
        clockTimer.stop();
        QWidget::hideEvent(event);
}

void ShellWindow::resizeEvent(QResizeEvent *event)
{
        QWidget::resizeEvent(event);
        layoutNotification();
}
