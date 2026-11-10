#pragma once

#include <QImage>
#include <QWidget>

class FrameView final : public QWidget
{
        Q_OBJECT

public:
        explicit FrameView(QWidget *parent = nullptr);
        void setImage(QImage image);

protected:
        void paintEvent(QPaintEvent *event) override;

private:
        QImage m_image;
};
