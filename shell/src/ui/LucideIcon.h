#pragma once

#include <QColor>
#include <QPixmap>
#include <QString>

// Render a bundled Lucide icon at the requested logical size and device scale.
QPixmap lucideIcon(const QString &name, const QColor &color, const QSize &size, qreal deviceRatio);
