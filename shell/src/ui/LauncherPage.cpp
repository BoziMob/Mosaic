#include "LauncherPage.h"
#include "ApplicationListWidget.h"
#include <QLabel>
#include <QVBoxLayout>

LauncherPage::LauncherPage(QAbstractItemModel &model, QWidget *parent)
        : QWidget(parent)
{
        setObjectName("launcherPage");
        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(20, 20, 20, 20);
        layout->setSpacing(16);

        auto *heading = new QLabel(tr("Applications"), this);
        heading->setStyleSheet("font-size: 28px;");
        layout->addWidget(heading);

        auto *applications = new ApplicationListWidget(model, this);
        connect(applications,
                &ApplicationListWidget::applicationRequested,
                this,
                &LauncherPage::applicationRequested);
        layout->addWidget(applications, 1);
        setFocusProxy(applications);
}
