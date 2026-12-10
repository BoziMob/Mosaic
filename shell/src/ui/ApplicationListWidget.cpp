#include "ApplicationListWidget.h"
#include <QAbstractItemModel>
#include <QKeyEvent>
#include <QLabel>
#include <QListView>
#include <QScroller>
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
        list->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
        list->installEventFilter(this);
        QScroller::grabGesture(list->viewport(), QScroller::TouchGesture);
        list->setStyleSheet("QListView { font-size: 24px; } QListView::item { padding: 12px; }");
        layout->addWidget(list);

        emptyState->setObjectName("applicationListEmptyState");
        emptyState->setAlignment(Qt::AlignCenter);
        emptyState->setWordWrap(true);
        layout->addWidget(emptyState);

        connect(list, &QListView::pressed, this, [this] { scrollGesture = false; });
        connect(QScroller::scroller(list->viewport()),
                &QScroller::stateChanged,
                this,
                [this](QScroller::State state) {
                        if (state == QScroller::Pressed)
                                scrollGesture = false;
                        else if (state == QScroller::Dragging || state == QScroller::Scrolling)
                                scrollGesture = true;
                });
        connect(list, &QListView::clicked, this, [this](const QModelIndex &index) {
                if (scrollGesture)
                        return;
                const QString id = applicationId(index);
                if (!id.isEmpty())
                        emit applicationRequested(id);
        });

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
        if (watched != list || event->type() != QEvent::KeyPress)
                return QWidget::eventFilter(watched, event);

        const auto *keyEvent = static_cast<const QKeyEvent *>(event);
        const int key = keyEvent->key();
        if (key != Qt::Key_Return && key != Qt::Key_Enter && key != Qt::Key_Delete)
                return QWidget::eventFilter(watched, event);
        if (keyEvent->isAutoRepeat())
                return true;

        const QString id = applicationId(list->currentIndex());
        if (id.isEmpty())
                return true;

        if (key == Qt::Key_Delete) {
                emit applicationStopRequested(id);
        } else {
                emit applicationRequested(id);
        }
        return true;
}

QString ApplicationListWidget::applicationId(const QModelIndex &index) const
{
        if (!index.isValid() || index.model() != &applicationModel)
                return {};
        const int idRole = applicationModel.roleNames().key("id", -1);
        if (idRole < 0)
                return {};
        const auto value = index.data(idRole);
        if (value.metaType().id() != QMetaType::QString)
                return {};
        const QString id = value.toString();
        return id.trimmed().isEmpty() ? QString() : id;
}

void ApplicationListWidget::refreshEmptyState()
{
        const bool empty = applicationModel.rowCount() == 0;
        list->setVisible(!empty);
        emptyState->setVisible(empty);
        setFocusProxy(empty ? nullptr : list);
        if (!empty && !list->currentIndex().isValid())
                list->setCurrentIndex(applicationModel.index(0, 0));
}
