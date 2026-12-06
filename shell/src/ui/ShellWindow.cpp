#include "ShellWindow.h"
#include "LauncherPage.h"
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
{
        setWindowTitle(tr("Mosaic"));
        resize(640, 480);
        setStyleSheet("QWidget { background: white; color: black; }"
                      "QLineEdit { border: 2px solid gainsboro; padding: 12px; }");
        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(0, 0, 0, 0);
        layout->addWidget(pages);
        auto *lock = new QWidget;
        auto *lockLayout = new QVBoxLayout(lock);
        lockLayout->setContentsMargins(20, 20, 20, 20);
        lockLayout->setSpacing(16);
        lockLayout->addStretch();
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
        lockLayout->addStretch();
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
}

void ShellWindow::setApplicationStates(const QList<ApplicationPresentationState> &states)
{
        launcher->setApplicationStates(states);
}

void ShellWindow::setApplicationError(const QString &applicationName, const QString &message)
{
        launcher->setApplicationError(applicationName, message);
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
