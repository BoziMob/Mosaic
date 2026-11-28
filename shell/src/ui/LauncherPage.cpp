#include "LauncherPage.h"
#include "ApplicationListWidget.h"
#include <QLabel>
#include <QStringList>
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
        applicationError->setWordWrap(true);
        applicationError->hide();
        layout->addWidget(applicationError);

        auto *applications = new ApplicationListWidget(model, this);
        connect(applications,
                &ApplicationListWidget::applicationRequested,
                this,
                &LauncherPage::applicationRequested);
        layout->addWidget(applications, 1);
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
        applicationError->setText(
                message.isEmpty() ? QString() : tr("%1: %2").arg(applicationName, message));
        applicationError->setVisible(!message.isEmpty());
}
