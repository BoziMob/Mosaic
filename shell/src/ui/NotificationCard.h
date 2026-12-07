#pragma once

#include <QFrame>

class QLabel;
class QTextEdit;
class NotificationActionButton;

class NotificationCard : public QFrame
{
        Q_OBJECT

public:
        explicit NotificationCard(QWidget *parent = nullptr);

        void setContent(const QString &title, const QString &description, bool critical);
        [[nodiscard]] int preferredHeight(int width) const;

signals:
        void closeRequested();
        void handleRequested();

private:
        QLabel *priority;
        QTextEdit *textArea;
        NotificationActionButton *closeButton;
        NotificationActionButton *handleButton;
};
