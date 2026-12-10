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
        enum class WindowState { Unavailable, Ready, Removed };
        Q_ENUM(WindowState)
        enum class Result {
                Success,
                Rejected,
                NotReady,
                Unsupported,
                Unauthorized,
                InvalidSerial,
                Revoked,
                TimedOut
        };
        Q_ENUM(Result)

        explicit WindowControlClient(QObject *parent = nullptr);
        ~WindowControlClient() override;
        [[nodiscard]] bool supportsNotificationOverlay() const;
        [[nodiscard]] bool supportsTopBar() const;
        virtual void start(QWidget &window, QWidget &notification, QWidget *topBar = nullptr);
        virtual quint32 setLocked(quint32 generation, bool locked);
        virtual quint32 registerApplication(const QString &id, quint64 runId, qint64 processId);
        virtual quint32 unregisterApplication(quint64 runId);
        virtual quint32 activateApplication(quint64 runId);
        virtual quint32 activateShell();
        virtual void releaseControl();

signals:
        void modeChanged(Mode mode);
        void lockStateChanged(quint32 generation, LockState state);
        void lockApplied(quint32 serial, quint32 generation, bool locked);
        void requestFailed(quint32 serial, quint32 generation, const QString &message);
        void errorOccurred(const QString &message);
        void requestFinished(quint32 serial, Result result);
        void applicationWindowChanged(quint64 runId, WindowState state);
        void homeRequested();
        void lockRequested();

protected:
        bool eventFilter(QObject *object, QEvent *event) override;

private:
        class Private;
        std::unique_ptr<Private> d;
};
