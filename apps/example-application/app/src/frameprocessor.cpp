#include "frameprocessor.h"

#include <algorithm>
#include <stdexcept>

RawFrameHistory::RawFrameHistory(int capacity)
        : m_capacity(capacity)
{
        if (capacity <= 0)
                throw std::invalid_argument("frame history capacity must be positive");
        m_frames.reserve(capacity);
}

void RawFrameHistory::append(RawFrame frame)
{
        if (m_frames.size() < m_capacity) {
                m_frames.append(std::move(frame));
                return;
        }
        m_frames[m_next] = std::move(frame);
        m_next = (m_next + 1) % m_capacity;
}

int RawFrameHistory::size() const
{
        return m_frames.size();
}
int RawFrameHistory::capacity() const
{
        return m_capacity;
}

const RawFrame &RawFrameHistory::at(int oldestFirstIndex) const
{
        if (oldestFirstIndex < 0 || oldestFirstIndex >= m_frames.size())
                throw std::out_of_range("frame history index out of range");
        const int oldest = m_frames.size() == m_capacity ? m_next : 0;
        return m_frames[(oldest + oldestFirstIndex) % m_frames.size()];
}

RawFrame generateRawFrame(int frameNumber, int width, int height)
{
        if (width <= 0 || height <= 0)
                throw std::invalid_argument("frame dimensions must be positive");

        RawFrame frame;
        frame.number = frameNumber;
        frame.pixels.resize(width * height);
        auto *pixels = reinterpret_cast<uchar *>(frame.pixels.data());

        for (int y = 0; y < height; ++y) {
                for (int x = 0; x < width; ++x) {
                        const unsigned texture = static_cast<unsigned>(
                                x * 17 + y * 31 + frameNumber * 13);
                        pixels[y * width + x] = static_cast<uchar>(68 + texture % 48);
                }
        }

        const int defectX = (37 + frameNumber * 9) % std::max(1, width - 4);
        const int defectY = (53 + frameNumber * 7) % std::max(1, height - 4);
        for (int y = defectY; y < std::min(height, defectY + 5); ++y) {
                for (int x = defectX; x < std::min(width, defectX + 5); ++x)
                        pixels[y * width + x] = 255;
        }
        return frame;
}

ProcessedFrame processRawFrame(const RawFrame &frame, int width, int height, int threshold)
{
        if (width <= 0 || height <= 0 || frame.pixels.size() != width * height)
                throw std::invalid_argument("raw frame size does not match dimensions");

        const auto *source = reinterpret_cast<const uchar *>(frame.pixels.constData());
        ProcessedFrame result;
        result.number = frame.number;
        result.image = QImage(width, height, QImage::Format_RGB32);
        for (int y = 0; y < height; ++y) {
                auto *line = reinterpret_cast<QRgb *>(result.image.scanLine(y));
                for (int x = 0; x < width; ++x) {
                        int sum = 0;
                        for (int dy = -1; dy <= 1; ++dy) {
                                const int sampleY = std::clamp(y + dy, 0, height - 1);
                                for (int dx = -1; dx <= 1; ++dx) {
                                        const int sampleX = std::clamp(x + dx, 0, width - 1);
                                        sum += source[sampleY * width + sampleX];
                                }
                        }
                        const int smoothed = sum / 9;
                        if (smoothed >= threshold) {
                                line[x] = qRgb(255, 32, 32);
                                ++result.defectPixels;
                        } else {
                                line[x] = qRgb(smoothed, smoothed, smoothed);
                        }
                }
        }
        return result;
}
