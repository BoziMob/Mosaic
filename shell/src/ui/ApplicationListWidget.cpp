#include "ApplicationListWidget.h"
#include <QAbstractItemModel>
#include <QLabel>
#include <QListView>
#include <QVBoxLayout>

ApplicationListWidget::ApplicationListWidget(QAbstractItemModel &model, QWidget *parent)
        : QWidget(parent)
        , applicationModel(model)
        , list(new QListView(this))
        , emptyState(new QLabel(tr("No applications installed"), this))
{
        setObjectName("applicationListWidget");
        setFocusPolicy(Qt::StrongFocus);
        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(0, 0, 0, 0);

        list->setObjectName("applicationList");
        list->setModel(&applicationModel);
        list->setEditTriggers(QAbstractItemView::NoEditTriggers);
        list->setStyleSheet("QListView { font-size: 24px; } QListView::item { padding: 12px; }");
        layout->addWidget(list);

        emptyState->setObjectName("applicationListEmptyState");
        emptyState->setAlignment(Qt::AlignCenter);
        emptyState->setWordWrap(true);
        layout->addWidget(emptyState);

        connect(&model,
                &QAbstractItemModel::modelReset,
                this,
                &ApplicationListWidget::refreshEmptyState);
        connect(&model,
                &QAbstractItemModel::rowsInserted,
                this,
                &ApplicationListWidget::refreshEmptyState);
        connect(&model,
                &QAbstractItemModel::rowsRemoved,
                this,
                &ApplicationListWidget::refreshEmptyState);

        refreshEmptyState();
}

void ApplicationListWidget::refreshEmptyState()
{
        const bool empty = applicationModel.rowCount() == 0;
        list->setVisible(!empty);
        emptyState->setVisible(empty);
        setFocusProxy(empty ? nullptr : list);
}
