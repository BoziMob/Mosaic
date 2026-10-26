#include "ShellWindow.h"
#include "sessionController.h"
#include <QDateTime>
#include <QLabel>
#include <QLineEdit>
#include <QStackedWidget>
#include <QVBoxLayout>

ShellWindow::ShellWindow(SessionController &session, QWidget *parent)
        : QWidget(parent), session(session), pages(new QStackedWidget(this)),
          password(new QLineEdit), clock(new QLabel), error(new QLabel)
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
        password->setInputMethodHints(Qt::ImhHiddenText | Qt::ImhSensitiveData | Qt::ImhNoPredictiveText);
        lockLayout->addWidget(password, 0, Qt::AlignHCenter);
        error->setObjectName("authenticationError");
        error->setWordWrap(true);
        error->setAlignment(Qt::AlignCenter);
        lockLayout->addWidget(error);
        lockLayout->addStretch();
        pages->addWidget(lock);
        auto *home = new QLabel(tr("HOME"));
        home->setAlignment(Qt::AlignCenter);
        home->setStyleSheet("font-size: 44px;");
        pages->addWidget(home);
        clockTimer.setSingleShot(true);
        clockTimer.setTimerType(Qt::PreciseTimer);
        connect(&clockTimer, &QTimer::timeout, this, &ShellWindow::refreshClock);
        connect(&session, &SessionController::stateChanged, this, &ShellWindow::refreshSession);
        connect(&session, &SessionController::errorMsgChanged, this, [this] {
                error->setText(this->session.getErrorMsg());
        });
        connect(password, &QLineEdit::returnPressed, this, [this] {
                const QString input = password->text();
                password->clear();
                if (input.isEmpty())
                        return;
                this->session.requestUnlock(input);
                password->setFocus();
        });
        refreshSession();
}

void ShellWindow::refreshSession()
{
        const bool locked = session.isLocked();
        pages->setCurrentIndex(locked ? 0 : 1);
        password->clear();
        password->setEnabled(session.state() == SessionController::State::LOCKED);
        if (locked) {
                password->setFocus();
                refreshClock();
        } else {
                clockTimer.stop();
        }
}

void ShellWindow::refreshClock()
{
        if (!isVisible() || !session.isLocked())
                return;
        const QDateTime now = QDateTime::currentDateTime();
        clock->setText(now.toString("hh:mm"));
        clockTimer.start(60000 - (now.time().second() * 1000 + now.time().msec()));
}

void ShellWindow::showEvent(QShowEvent *event)
{
        QWidget::showEvent(event);
        refreshSession();
}

void ShellWindow::hideEvent(QHideEvent *event)
{
        clockTimer.stop();
        QWidget::hideEvent(event);
}
