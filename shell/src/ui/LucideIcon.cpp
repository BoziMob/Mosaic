#include "LucideIcon.h"

#include <QPainter>

QPixmap lucideIcon(const QString &name, const QColor &color, const QSize &size, const qreal deviceRatio)
{
        const QPixmap source(QStringLiteral(":/lucide/%1.png").arg(name));
        if (source.isNull())
                return {};

        QPixmap result(size * deviceRatio);
        result.setDevicePixelRatio(deviceRatio);
        result.fill(Qt::transparent);
        QPainter painter(&result);
        painter.setRenderHint(QPainter::SmoothPixmapTransform);
        painter.drawPixmap(QRect(QPoint(), size), source);
        painter.setCompositionMode(QPainter::CompositionMode_SourceIn);
        painter.fillRect(QRect(QPoint(), size), color);
        return result;
}
