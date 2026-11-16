#pragma once

#include <QWidget>

class QAbstractItemModel;
class QLabel;
class QListView;

class ApplicationListWidget : public QWidget
{
        Q_OBJECT

public:
        explicit ApplicationListWidget(QAbstractItemModel &model, QWidget *parent = nullptr);

private:
        void refreshEmptyState();

        QAbstractItemModel &applicationModel;
        QListView *list;
        QLabel *emptyState;
};
