#pragma once

#include <QString>
#include <QWidget>

class QAbstractItemModel;
class QLabel;
class QListView;

class ApplicationListWidget : public QWidget
{
        Q_OBJECT

public:
        explicit ApplicationListWidget(QAbstractItemModel &model, QWidget *parent = nullptr);

signals:
        void applicationRequested(const QString &id);

protected:
        bool eventFilter(QObject *watched, QEvent *event) override;

private:
        void requestCurrentApplication();
        void refreshEmptyState();

        QAbstractItemModel &applicationModel;
        QListView *list;
        QLabel *emptyState;
};
