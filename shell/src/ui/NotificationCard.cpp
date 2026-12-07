#include "NotificationCard.h"

#include <QBoxLayout>
#include <QLabel>
#include <QPushButton>
#include <QScroller>
#include <QStyle>
#include <QTextEdit>
#include <QtMath>

NotificationCard::NotificationCard(QWidget *parent)
        : QFrame(parent)
        , priority(new QLabel(tr("CRITICAL"), this))
        , textArea(new QTextEdit(this))
        , handleButton(new QPushButton(tr("Handle"), this))
{
        setObjectName("notificationCard");
        setStyleSheet(
                "QFrame#notificationCard { background: white; color: black; border: 2px solid black; }"
                "QLabel#notificationPriority { font-weight: bold; }"
                "QTextEdit { background: white; color: black; border: none; }"
                "QScrollBar:vertical { width: 8px; background: white; }"
                "QScrollBar::handle:vertical { background: black; min-height: 12px; }"
                "QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0; }"
                "QPushButton { background: white; color: black; border: 1px solid black;"
                "              padding: 4px 12px; min-height: 24px; }"
                "QPushButton:focus, QPushButton:pressed { background: black; color: white; }");

        priority->setObjectName("notificationPriority");
        textArea->setReadOnly(true);
        textArea->setTextInteractionFlags(Qt::NoTextInteraction);
        textArea->setFocusPolicy(Qt::NoFocus);
        textArea->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Ignored);
        textArea->setWordWrapMode(QTextOption::WrapAtWordBoundaryOrAnywhere);
        textArea->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
        textArea->document()->setDocumentMargin(0);
        QScroller::grabGesture(textArea->viewport(), QScroller::TouchGesture);

        auto *closeButton = new QPushButton(tr("Close"), this);
        if (isWindow()) {
                setFocusProxy(closeButton);
                closeButton->setAutoDefault(true);
                handleButton->setAutoDefault(true);
                QWidget::setTabOrder(closeButton, handleButton);
        }
        auto *buttons = new QHBoxLayout;
        buttons->addStretch();
        buttons->addWidget(closeButton);
        buttons->addWidget(handleButton);

        auto *layout = new QVBoxLayout(this);
        layout->setContentsMargins(12, 12, 12, 12);
        layout->setSpacing(6);
        layout->addWidget(priority);
        layout->addWidget(textArea, 1);
        layout->addLayout(buttons);
        connect(closeButton, &QPushButton::clicked, this, &NotificationCard::closeRequested);
        connect(handleButton, &QPushButton::clicked, this, &NotificationCard::handleRequested);
        hide();
}

void NotificationCard::setContent(const QString &title, const QString &description, const bool critical)
{
        priority->setVisible(critical);
        textArea->clear();
        QTextCursor cursor(textArea->document());
        QTextCharFormat heading;
        heading.setFontWeight(QFont::Bold);
        cursor.insertText(title, heading);
        QTextBlockFormat body;
        body.setTopMargin(6);
        cursor.insertBlock(body, QTextCharFormat{});
        cursor.insertText(description);
        textArea->moveCursor(QTextCursor::Start);
}

int NotificationCard::preferredHeight(const int width) const
{
        const auto margins = layout()->contentsMargins();
        const int textWidth = qMax(1, width - margins.left() - margins.right()
                                         - style()->pixelMetric(QStyle::PM_ScrollBarExtent));
        const int header = priority->isHidden() ? 0 : priority->sizeHint().height() + layout()->spacing();
        auto *document = textArea->document();
        document->setTextWidth(textWidth);
        return margins.top() + margins.bottom() + header + layout()->spacing()
               + qCeil(document->size().height()) + handleButton->sizeHint().height();
}
