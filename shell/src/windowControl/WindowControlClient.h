#pragma once

#include <memory>
#include <QObject>
#include <QString>

class QWidget;

class WindowControlClient : public QObject
{
        Q_OBJECT

public:
        enum class Mode { Discovering, Desktop, Managed, Failed };
        Q_ENUM(Mode)
        enum class LockState { AwaitingLockScreen, Locked, Unlocked };
        Q_ENUM(LockState)

        explicit WindowControlClient(QObject *parent = nullptr);
        ~WindowControlClient() override;
        virtual void start(QWidget &window);
        virtual quint32 setLocked(quint32 generation, bool locked);

signals:
        void modeChanged(Mode mode);
        void lockStateChanged(quint32 generation, LockState state);
        void lockApplied(quint32 serial, quint32 generation, bool locked);
        void requestFailed(quint32 serial, quint32 generation, const QString &message);
        void errorOccurred(const QString &message);
        void homeRequested();
        void lockRequested();

private:
        class Private;
        std::unique_ptr<Private> d;
};
