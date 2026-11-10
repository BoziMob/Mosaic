#pragma once

#include <QImage>
#include <QVector>

struct RawFrame
{
        int number = 0;
        QByteArray pixels;
};

struct ProcessedFrame
{
        int number = 0;
        int defectPixels = 0;
        QImage image;
};

class RawFrameHistory
{
public:
        explicit RawFrameHistory(int capacity);

        void append(RawFrame frame);
        int size() const;
        int capacity() const;
        const RawFrame &at(int oldestFirstIndex) const;

private:
        QVector<RawFrame> m_frames;
        int m_capacity;
        int m_next = 0;
};

RawFrame generateRawFrame(int frameNumber, int width = 640, int height = 480);
ProcessedFrame processRawFrame(
        const RawFrame &frame, int width = 640, int height = 480, int threshold = 180);
