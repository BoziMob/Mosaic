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
        , lockLayout(new QVBoxLayout)
        , notification(new NotificationCard(this))
{
        setWindowTitle(tr("Mosaic"));
        resize(640, 480);
        setStyleSheet("QWidget { background: white; color: black; }"
                      "QLineEdit { border: 2px solid gainsboro; padding: 12px; }");
        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(0, 0, 0, 0);
        layout->addWidget(pages);
        auto *lock = new QWidget;
        lock->setLayout(lockLayout);
        lockLayout->setContentsMargins(20, 20, 20, 20);
        lockLayout->setSpacing(16);
        lockLayout->addStretch(1);
        clock->setAlignment(Qt::AlignCenter);
        clock->setStyleSheet("font-size: 64px;");
        lockLayout->addWidget(clock);
        password->setObjectName("password");
        password->setMaximumWidth(320);
        password->setAlignment(Qt::AlignCenter);
        password->setPlaceholderText("****");
        password->setStyleSheet("font-size: 34px;");
        password->setEchoMode(QLineEdit::Password);
        password->setInputMethodHints(
                Qt::ImhHiddenText | Qt::ImhSensitiveData | Qt::ImhNoPredictiveText);
        lockLayout->addWidget(password, 0, Qt::AlignHCenter);
        error->setObjectName("authenticationError");
        error->setWordWrap(true);
        error->setAlignment(Qt::AlignCenter);
        lockLayout->addWidget(error);
        lockLayout->addStretch(1);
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
        setLocked(true);
}

void ShellWindow::setLocked(bool locked)
{
        this->locked = locked;
        pages->setCurrentIndex(locked ? 0 : 1);
        password->clear();
        if (locked) {
                password->setFocus();
                refreshClock();
        } else {
                clockTimer.stop();
                launcher->setFocus();
        }
        layoutNotification();
}

void ShellWindow::setUnlockEnabled(const bool enabled)
{
        password->setEnabled(enabled);
        if (enabled && locked)
                password->setFocus();
}

void ShellWindow::setErrorMessage(const QString &message)
{
        error->setText(message);
        layoutNotification();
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
        layoutNotification();
}

void ShellWindow::focusPassword()
{
        password->setFocus();
}

void ShellWindow::layoutNotification()
{
        const bool showing = !notification->isHidden();
        const bool showPasswordAboveCard = showing && locked;
        if (showPasswordAboveCard != clock->isHidden()) {
                clock->setVisible(!showPasswordAboveCard);
                password->setStyleSheet(showPasswordAboveCard ? "font-size: 22px; padding: 4px;"
                                                               : "font-size: 34px;");
                lockLayout->setStretch(0, showPasswordAboveCard ? 0 : 1);
                lockLayout->setContentsMargins(20, showPasswordAboveCard ? 8 : 20, 20, 20);
                lockLayout->setSpacing(showPasswordAboveCard ? 4 : 16);
        }
        if (!showing)
                return;

        int verticalMargin = 12;
        if (showPasswordAboveCard)
                verticalMargin += password->sizeHint().height() + error->sizeHint().height();
        const int cardWidth = qBound(1, width() - 24, 400);
        const int cardHeight = qMin(notification->preferredHeight(cardWidth),
                                    qMax(1, height() - 2 * verticalMargin));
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
        setLocked(locked);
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
