#include "LauncherPage.h"
#include "ApplicationListWidget.h"
#include <QEvent>
#include <QLabel>
#include <QPushButton>
#include <QShortcut>
#include <QStringList>
#include <QTextDocument>
#include <QVBoxLayout>

LauncherPage::LauncherPage(QAbstractItemModel &model, QWidget *parent)
        : QWidget(parent)
        , applicationStatus(new QLabel(this))
        , applicationError(new QLabel(this))
{
        setObjectName("launcherPage");
        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(20, 20, 20, 20);
        layout->setSpacing(16);

        auto *heading = new QLabel(tr("Applications"), this);
        heading->setStyleSheet("font-size: 28px;");
        layout->addWidget(heading);

        applicationStatus->setObjectName("applicationStatus");
        applicationStatus->setTextFormat(Qt::PlainText);
        applicationStatus->setWordWrap(true);
        applicationStatus->hide();
        layout->addWidget(applicationStatus);

        applicationError->setObjectName("applicationError");
        applicationError->setTextFormat(Qt::PlainText);
        applicationError->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
        applicationError->setAccessibleName(tr("Application error"));
        applicationError->installEventFilter(this);
        applicationError->hide();
        layout->addWidget(applicationError);

        auto *applications = new ApplicationListWidget(model, this);
        connect(applications,
                &ApplicationListWidget::applicationRequested,
                this,
                &LauncherPage::applicationRequested);
        connect(applications,
                &ApplicationListWidget::applicationStopRequested,
                this,
                &LauncherPage::applicationStopRequested);
        layout->addWidget(applications, 1);

        auto *actions = new QLabel(tr("Enter: Open    Esc: Home    Delete: Stop selected"), this);
        actions->setObjectName("applicationActions");
        actions->setWordWrap(true);
        layout->addWidget(actions);

        auto *logout = new QPushButton(tr("Log out"), this);
        logout->setObjectName("logoutButton");
        logout->setAutoDefault(true);
        layout->addWidget(logout, 0, Qt::AlignRight);
        connect(logout, &QPushButton::clicked, this, &LauncherPage::logoutRequested);

        auto *home = new QShortcut(QKeySequence(Qt::Key_Escape), this);
        home->setContext(Qt::WidgetWithChildrenShortcut);
        home->setAutoRepeat(false);
        connect(home, &QShortcut::activated, this, &LauncherPage::homeRequested);
        setFocusProxy(applications);
}

void LauncherPage::setApplicationStates(const QList<ApplicationPresentationState> &states)
{
        QStringList statuses;
        for (const auto &application : states) {
                QString status;
                switch (application.state) {
                case ApplicationPresentationState::State::Idle:
                        continue;
                case ApplicationPresentationState::State::Starting:
                        status = tr("Starting");
                        break;
                case ApplicationPresentationState::State::Running:
                        status = tr("Running");
                        break;
                case ApplicationPresentationState::State::Stopping:
                        status = tr("Stopping");
                        break;
                }
                statuses.append(
                        tr("%1: %2")
                                .arg(application.name.isEmpty() ? application.id : application.name,
                                     status));
        }
        applicationStatus->setText(statuses.join('\n'));
        applicationStatus->setVisible(!statuses.isEmpty());
}

void LauncherPage::setApplicationError(const QString &applicationName, const QString &message)
{
        applicationErrorMessage = message.trimmed().isEmpty()
                                          ? QString()
                                          : tr("%1: %2").arg(applicationName, message);
        applicationError->setToolTip(
                applicationErrorMessage.isEmpty()
                        ? QString()
                        : Qt::convertFromPlainText(applicationErrorMessage));
        applicationError->setAccessibleDescription(applicationErrorMessage);
        refreshApplicationError();
        applicationError->setVisible(!applicationErrorMessage.isEmpty());
}

bool LauncherPage::eventFilter(QObject *watched, QEvent *event)
{
        if (watched == applicationError
            && (event->type() == QEvent::Resize || event->type() == QEvent::Show))
                refreshApplicationError();
        return QWidget::eventFilter(watched, event);
}

void LauncherPage::refreshApplicationError()
{
        applicationError->setText(applicationError->fontMetrics().elidedText(
                applicationErrorMessage.simplified(),
                Qt::ElideRight,
                applicationError->contentsRect().width()));
}
