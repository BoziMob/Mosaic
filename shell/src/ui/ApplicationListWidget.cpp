#include "ApplicationListWidget.h"
#include <QAbstractItemModel>
#include <QKeyEvent>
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
        list->installEventFilter(this);
        list->viewport()->installEventFilter(this);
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

bool ApplicationListWidget::eventFilter(QObject *watched, QEvent *event)
{
        if (watched == list && event->type() == QEvent::KeyPress) {
                const auto *key = static_cast<QKeyEvent *>(event);
                if (key->key() == Qt::Key_Return || key->key() == Qt::Key_Enter
                    || key->key() == Qt::Key_Delete) {
                        if (!key->isAutoRepeat()) {
                                const QString id = currentApplicationId();
                                if (!id.isEmpty()) {
                                        if (key->key() == Qt::Key_Delete) {
                                                emit applicationStopRequested(id);
                                        } else {
                                                emit applicationRequested(id);
                                        }
                                }
                        }
                        return true;
                }
        }
        if (watched == list->viewport()) {
                switch (event->type()) {
                case QEvent::MouseButtonPress:
                case QEvent::MouseButtonRelease:
                case QEvent::MouseButtonDblClick:
                case QEvent::Wheel:
                        return true;
                default:
                        break;
                }
        }
        return QWidget::eventFilter(watched, event);
}

QString ApplicationListWidget::currentApplicationId() const
{
        const auto index = list->currentIndex();
        if (!index.isValid() || index.model() != &applicationModel) {
                return {};
        }
        const int idRole = applicationModel.roleNames().key("id", -1);
        if (idRole < 0) {
                return {};
        }
        const auto value = index.data(idRole);
        if (value.metaType().id() != QMetaType::QString) {
                return {};
        }
        const QString id = value.toString();
        return id.trimmed().isEmpty() ? QString() : id;
}

void ApplicationListWidget::refreshEmptyState()
{
        const bool empty = applicationModel.rowCount() == 0;
        list->setVisible(!empty);
        emptyState->setVisible(empty);
        setFocusProxy(empty ? nullptr : list);
        if (!empty && !list->currentIndex().isValid()) {
                list->setCurrentIndex(applicationModel.index(0, 0));
        }
}
