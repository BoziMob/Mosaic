#include "frameview.h"

#include <QPainter>

FrameView::FrameView(QWidget *parent)
        : QWidget(parent)
{
        setMinimumSize(240, 180);
        setAutoFillBackground(true);
}

void FrameView::setImage(QImage image)
{
        if (m_image.cacheKey() == image.cacheKey())
                return;
        m_image = std::move(image);
        update();
}

void FrameView::paintEvent(QPaintEvent *)
{
        QPainter painter(this);
        painter.fillRect(rect(), Qt::black);
        if (m_image.isNull())
                return;
        QSizeF imageSize = m_image.size();
        imageSize.scale(QSizeF(size()), Qt::KeepAspectRatio);
        const QRectF
                target((width() - imageSize.width()) / 2,
                       (height() - imageSize.height()) / 2,
                       imageSize.width(),
                       imageSize.height());
        painter.drawImage(target, m_image);
}
