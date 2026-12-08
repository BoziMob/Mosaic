#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include "ShellWindow.h"
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QIdentityProxyModel>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QLabel>
#include <QListView>
#include <QPointer>
#include <QProcess>
#include <QPushButton>
#include <QStringListModel>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest>

class ApplicationIdProxy : public QIdentityProxyModel
{
public:
        QVariant applicationId;

        QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override
        {
                return role == ApplicationCatalog::IdRole ? applicationId
                                                          : QIdentityProxyModel::data(index, role);
        }
};

class ApplicationRequestTest : public QObject
{
        Q_OBJECT
        using State = ApplicationController::State;

        static QString childPath(const QString &name)
        {
                return QCoreApplication::applicationDirPath() + '/' + name;
        }

        static bool addApplication(
                const QString &directory,
                const QString &executable,
                const QStringList &arguments,
                const QString &id = QStringLiteral("example-id"))
        {
                const QString path = directory + '/' + id;
                if (!QDir().mkpath(path))
                        return false;
                const QJsonObject
                        launch{{"id", id},
                               {"runtime", "native"},
                               {"code", executable},
                               {"runtimeParameters",
                                QJsonObject{{"arguments", QJsonArray::fromStringList(arguments)}}}};
                const QJsonObject metadata{
                        {"id", id},
                        {"name", QJsonObject{{"en", "Display name differs from application ID"}}},
                        {"version", "1"},
                        {"applications", QJsonArray{launch}}};
                QFile file(path + "/info.json");
                const QByteArray contents = QJsonDocument(metadata).toJson();
                return file.open(QIODevice::WriteOnly) && file.write(contents) == contents.size();
        }

        static void connectRequests(ShellWindow &window, ApplicationController &controller)
        {
                QObject::connect(
                        &window,
                        &ShellWindow::applicationRequested,
                        &controller,
                        [&window, &controller](const QString &id) {
                                window.setApplicationError({}, {});
                                controller.requestApplication(id);
                        });
                QObject::connect(
                        &window,
                        &ShellWindow::homeRequested,
                        &controller,
                        &ApplicationController::requestClose);
                QObject::connect(
                        &window,
                        &ShellWindow::applicationStopRequested,
                        &controller,
                        &ApplicationController::requestStop);
                QObject::connect(
                        &controller,
                        &ApplicationController::errorOccurred,
                        &window,
                        [&window, &controller](const QString &id, const QString &message) {
                                const auto application = controller.catalog()->findById(id);
                                window.setApplicationError(
                                        application ? application->name : id, message);
                        });
        }

        static QProcess *runningProcess(ApplicationProcessRunner &runner, const QString &readyPath)
        {
                for (auto *process : runner.findChildren<QProcess *>()) {
                        if (process->arguments().value(0) == readyPath
                            && process->state() != QProcess::NotRunning)
                                return process;
                }
                return nullptr;
        }

        static void policyData()
        {
                QTest::addColumn<bool>("background");
                QTest::newRow("terminate") << false;
                QTest::newRow("background") << true;
        }

private slots:
        void logoutFromLauncher()
        {
                QStringListModel applications({"Example"});
                ShellWindow window(applications);
                QSignalSpy logouts(&window, &ShellWindow::logoutRequested);
                auto *logout = window.findChild<QPushButton *>("logoutButton");
                QVERIFY(logout);
                window.show();
                QVERIFY(!logout->isVisible());
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Tab);
                QTRY_VERIFY(logout->hasFocus());
                QTest::keyClick(logout, Qt::Key_Return);
                QCOMPARE(logouts.count(), 1);
                window.setLocked(true);
                QVERIFY(!logout->isVisible());
        }

        void failedLaunchRecovery_data() { policyData(); }

        void failedLaunchRecovery()
        {
                QFETCH(bool, background);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString privateChild = directory.filePath("retry-child");
                const QString hiddenChild = privateChild + ".hidden";
                QVERIFY(QFile::copy(childPath("process-runner-child"), privateChild));
                const QString readyA = directory.filePath("a.ready");
                const QString readyB = directory.filePath("b.ready");
                QVERIFY(addApplication(directory.path(), privateChild, {readyA, "run", "0"}, "a"));
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyB, "run", "0"},
                        "b"));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 2);
                const auto metadataA = catalog.findById("a");
                QVERIFY(metadataA.has_value());
                QVERIFY(QFile::rename(privateChild, hiddenChild));
                ApplicationController controller(
                        catalog,
                        background ? ApplicationController::Policy::Background
                                   : ApplicationController::Policy::Terminate);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                auto *error = window.findChild<QLabel *>("applicationError");
                QVERIFY(list);
                QVERIFY(error);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_COMPARE_WITH_TIMEOUT(errors.count(), 1, 3000);
                QCOMPARE(controller.applicationState("a")->state, State::Idle);
                QVERIFY(controller.desiredApplicationId().isEmpty());
                QVERIFY(error->isVisible());
                QVERIFY(error->accessibleDescription().contains(errors.first().at(1).toString()));
                QCOMPARE(starts.count(), 1);
                const auto failedRun = starts.first().at(1).toULongLong();

                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Return);
                QVERIFY(error->isHidden());
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyB), 3000);
                QCOMPARE(controller.applicationState("b")->state, State::Running);
                QVERIFY(QFile::rename(hiddenChild, privateChild));
                QTest::keyClick(list, Qt::Key_Up);
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyA), 3000);
                QCOMPARE(controller.applicationState("a")->state, State::Running);
                QVERIFY(controller.applicationState("a")->runId > failedRun);
                QCOMPARE(
                        controller.applicationState("b")->state,
                        background ? State::Running : State::Idle);
                QCOMPARE(starts.count(), 3);
                QCOMPARE(errors.count(), 1);
                QVERIFY(error->isHidden());
                QCOMPARE(catalog.findById("a")->executable, metadataA->executable);
                QCOMPARE(catalog.findById("a")->arguments, metadataA->arguments);
                QTRY_VERIFY(list->hasFocus());

                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state, State::Idle, 3000);
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state, State::Idle, 3000);
        }

        void crashRecovery_data() { policyData(); }

        void crashRecovery()
        {
                QFETCH(bool, background);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString readyA = directory.filePath("a.ready");
                const QString readyB = directory.filePath("b.ready");
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyA, "run", "0"},
                        "a"));
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyB, "run", "0"},
                        "b"));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 2);
                ApplicationController controller(
                        catalog,
                        background ? ApplicationController::Policy::Background
                                   : ApplicationController::Policy::Terminate);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                auto *error = window.findChild<QLabel *>("applicationError");
                QVERIFY(list);
                QVERIFY(error);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyB), 3000);
                QPointer<QProcess> processB = runningProcess(runner, readyB);
                QVERIFY(processB);
                const auto pidB = processB->processId();
                QTest::keyClick(list, Qt::Key_Up);
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyA), 3000);
                auto *processA = runningProcess(runner, readyA);
                QVERIFY(processA);
                const auto failedRun = controller.applicationState("a")->runId;
                processA->kill();
                QTRY_COMPARE_WITH_TIMEOUT(errors.count(), 1, 3000);
                QCOMPARE(controller.applicationState("a")->state, State::Idle);
                QCOMPARE(errors.first().at(0).toString(), QString("a"));
                QCOMPARE(errors.first().at(1).toString(), QString("Application crashed"));
                QVERIFY(error->isVisible());
                QVERIFY(error->accessibleDescription().contains("Application crashed"));
                QCOMPARE(starts.count(), 2);
                if (background) {
                        QVERIFY(processB);
                        QCOMPARE(processB->processId(), pidB);
                        QCOMPARE(controller.applicationState("b")->state, State::Running);
                } else {
                        QCOMPARE(controller.applicationState("b")->state, State::Idle);
                }

                QVERIFY(QFile::remove(readyA));
                QTest::keyClick(list, Qt::Key_Return);
                QVERIFY(error->isHidden());
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyA), 3000);
                QCOMPARE(controller.applicationState("a")->state, State::Running);
                QVERIFY(controller.applicationState("a")->runId > failedRun);
                QCOMPARE(starts.count(), 3);
                QCOMPARE(errors.count(), 1);
                if (background) {
                        QVERIFY(processB);
                        QCOMPARE(processB->processId(), pidB);
                }
                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state, State::Idle, 3000);
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state, State::Idle, 3000);
        }

        void switchingRemainsResponsive_data() { policyData(); }

        void switchingRemainsResponsive()
        {
#ifndef Q_OS_UNIX
                QSKIP("The fixture ignores SIGTERM to exercise the asynchronous kill timeout");
#endif
                QFETCH(bool, background);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString readyA = directory.filePath("a.ready");
                const QString readyB = directory.filePath("b.ready");
                const QString readyC = directory.filePath("c.ready");
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyA, "ignore-term", "0"},
                        "a"));
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyB, "run", "0"},
                        "b"));
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyC, "run", "0"},
                        "c"));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 3);
                ApplicationController controller(
                        catalog,
                        background ? ApplicationController::Policy::Background
                                   : ApplicationController::Policy::Terminate);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                QStringList started;
                QPointer<QProcess> processA;
                bool overlappingStart = false;
                connect(&controller,
                        &ApplicationController::startRequested,
                        &window,
                        [&](const ApplicationInfo &application, quint64) {
                                started.append(application.id);
                                if (!background && application.id != "a" && processA
                                    && processA->state() != QProcess::NotRunning)
                                        overlappingStart = true;
                        });
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyA), 3000);
                processA = runningProcess(runner, readyA);
                QVERIFY(processA);
                const auto runA = controller.applicationState("a")->runId;
                const auto pidA = processA->processId();
                int ticksWhileStopping = 0;
                QTimer heartbeat;
                connect(&heartbeat, &QTimer::timeout, &window, [&] {
                        if (controller.applicationState("a")->state == State::Stopping)
                                ++ticksWhileStopping;
                });
                heartbeat.start(10);

                QElapsedTimer requestTime;
                requestTime.start();
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Return);
                QVERIFY2(requestTime.elapsed() < 750, "Application switching blocked the GUI thread");
                if (background) {
                        QCOMPARE(controller.applicationState("a")->state, State::Running);
                        QCOMPARE(controller.applicationState("a")->runId, runA);
                        QCOMPARE(processA->processId(), pidA);
                        QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyB), 3000);
                        QPointer<QProcess> processB = runningProcess(runner, readyB);
                        QVERIFY(processB);
                        const auto runB = controller.applicationState("b")->runId;
                        const auto pidB = processB->processId();
                        QTest::keyClick(list, Qt::Key_Up);
                        QTest::keyClick(list, Qt::Key_Return);
                        QCOMPARE(controller.foregroundApplicationId(), QString("a"));
                        QCOMPARE(controller.applicationState("a")->runId, runA);
                        QVERIFY(processA);
                        QCOMPARE(processA->processId(), pidA);
                        QTest::keyClick(list, Qt::Key_Down);
                        QTest::keyClick(list, Qt::Key_Return);
                        QCOMPARE(controller.foregroundApplicationId(), QString("b"));
                        QCOMPARE(controller.applicationState("b")->runId, runB);
                        QVERIFY(processB);
                        QCOMPARE(processB->processId(), pidB);
                        QCOMPARE(started, QStringList({"a", "b"}));
                } else {
                        QCOMPARE(controller.applicationState("a")->state, State::Stopping);
                        QCOMPARE(controller.applicationState("b")->state, State::Idle);
                }
                QTest::keyClick(list, Qt::Key_Up);
                requestTime.restart();
                QTest::keyClick(list, Qt::Key_Delete);
                QVERIFY2(
                        requestTime.elapsed() < 750,
                        "Stopping an application blocked the GUI thread");
                QCOMPARE(controller.applicationState("a")->state, State::Stopping);

                bool handledWhileStopping = false;
                QTimer::singleShot(0, &window, [&] {
                        QTest::keyClick(list, Qt::Key_Down);
                        QTest::keyClick(list, Qt::Key_Down);
                        QTest::keyClick(list, Qt::Key_Return);
                        window.resize(480, 320);
                        window.update();
                        handledWhileStopping = controller.desiredApplicationId() == "c"
                                               && controller.applicationState("a")->state
                                                          == State::Stopping;
                });
                QTRY_VERIFY_WITH_TIMEOUT(handledWhileStopping, 3000);
                QTRY_VERIFY_WITH_TIMEOUT(ticksWhileStopping > 0, 3000);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state, State::Idle, 3000);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyC), 3000);
                QCOMPARE(controller.applicationState("c")->state, State::Running);
                QCOMPARE(controller.foregroundApplicationId(), QString("c"));
                if (background) {
                        QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyB), 3000);
                        QCOMPARE(controller.applicationState("b")->state, State::Running);
                        QCOMPARE(started, QStringList({"a", "b", "c"}));
                } else {
                        QCOMPARE(controller.applicationState("b")->state, State::Idle);
                        QCOMPARE(started, QStringList({"a", "c"}));
                        QVERIFY(!overlappingStart);
                }
                QCOMPARE(errors.count(), 0);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("c")->state, State::Idle, 3000);
                QTest::keyClick(list, Qt::Key_Up);
                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state, State::Idle, 3000);
        }

        void repeatedActivation_data()
        {
                QTest::addColumn<bool>("background");
                QTest::newRow("terminate") << false;
                QTest::newRow("background") << true;
        }

        void repeatedActivation()
        {
                QFETCH(bool, background);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString readyPath = directory.filePath("child.ready");
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyPath, "run", "0", "two words", ""}));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 1);
                ApplicationController controller(
                        catalog,
                        background ? ApplicationController::Policy::Background
                                   : ApplicationController::Policy::Terminate);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy requests(&window, &ShellWindow::applicationRequested);
                QSignalSpy homes(&window, &ShellWindow::homeRequested);
                QSignalSpy stops(&window, &ShellWindow::applicationStopRequested);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());

                list->setCurrentIndex(QModelIndex());
                QTest::keyClick(list, Qt::Key_Return);
                QTest::keyClick(list, Qt::Key_Delete);
                QCOMPARE(requests.count(), 0);
                QCOMPARE(stops.count(), 0);
                QCOMPARE(starts.count(), 0);
                QTest::keyClick(list, Qt::Key_Down);
                QCOMPARE(list->currentIndex(), catalog.index(0));
                QTest::keyClick(list, Qt::Key_Return);
                const auto runId = controller.applicationState("example-id")->runId;
                QVERIFY(runId != 0);
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 2);
                QCOMPARE(requests.first().at(0).toString(), QString("example-id"));
                QCOMPARE(starts.count(), 1);
                QTRY_COMPARE_WITH_TIMEOUT(
                        controller.applicationState("example-id")->state, State::Running, 3000);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyPath), 3000);
                QFile ready(readyPath);
                QVERIFY(ready.open(QIODevice::ReadOnly));
                QCOMPARE(ready.readAll(), QByteArray("two words\n\n"));

                const auto processes = runner.findChildren<QProcess *>();
                QCOMPARE(processes.size(), 1);
                auto *process = processes.first();
                const auto pid = process->processId();
                QVERIFY(pid > 0);
                QTest::keyClick(list, Qt::Key_Return);
                QTest::keyClick(list, Qt::Key_Enter);
                QCOMPARE(requests.count(), 4);
                QCOMPARE(starts.count(), 1);
                QCOMPARE(controller.applicationState("example-id")->runId, runId);
                QCOMPARE(process->processId(), pid);
                QKeyEvent repeat(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier, {}, true);
                QApplication::sendEvent(list, &repeat);
                QCOMPARE(requests.count(), 4);

                QTest::keyClick(list, Qt::Key_Escape);
                QCOMPARE(homes.count(), 1);
                QVERIFY(list->hasFocus());
                if (background) {
                        QCOMPARE(controller.applicationState("example-id")->state, State::Running);
                        QVERIFY(controller.foregroundApplicationId().isEmpty());
                        QTest::keyClick(list, Qt::Key_Return);
                        QCOMPARE(controller.applicationState("example-id")->runId, runId);
                        QCOMPARE(process->processId(), pid);
                        QCOMPARE(starts.count(), 1);
                        QTest::keyClick(list, Qt::Key_Delete);
                        QCOMPARE(stops.count(), 1);
                        QCOMPARE(stops.first().at(0).toString(), QString("example-id"));
                }
                QTRY_COMPARE_WITH_TIMEOUT(
                        controller.applicationState("example-id")->state, State::Idle, 3000);
                QCOMPARE(errors.count(), 0);
        }

        void invalidSelections_data()
        {
                QTest::addColumn<QVariant>("id");
                QTest::addColumn<bool>("unknown");
                QTest::newRow("missing-id") << QVariant() << false;
                QTest::newRow("empty-id") << QVariant(QString()) << false;
                QTest::newRow("blank-id") << QVariant(QString(" ")) << false;
                QTest::newRow("numeric-id") << QVariant(42) << false;
                QTest::newRow("unknown-id") << QVariant(QString("not-installed")) << true;
        }

        void invalidSelections()
        {
                QFETCH(QVariant, id);
                QFETCH(bool, unknown);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {directory.filePath("child.ready"), "run", "0"}));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 1);
                ApplicationController controller(catalog);
                ApplicationProcessRunner runner(controller);
                ApplicationIdProxy model;
                model.applicationId = id;
                model.setSourceModel(&catalog);
                ShellWindow window(model);
                connectRequests(window, controller);
                QSignalSpy requests(&window, &ShellWindow::applicationRequested);
                QSignalSpy stops(&window, &ShellWindow::applicationStopRequested);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), unknown ? 1 : 0);
                QCOMPARE(errors.count(), unknown ? 1 : 0);
                if (unknown) {
                        QCOMPARE(errors.first().at(0), id);
                        QVERIFY(!errors.first().at(1).toString().isEmpty());
                }
                QTest::keyClick(list, Qt::Key_Delete);
                QCOMPARE(stops.count(), unknown ? 1 : 0);
                QCOMPARE(errors.count(), unknown ? 2 : 0);
                QCOMPARE(starts.count(), 0);
                QCOMPARE(controller.applicationState("example-id")->state, State::Idle);
                QVERIFY(controller.desiredApplicationId().isEmpty());
                QVERIFY(runner.findChildren<QProcess *>().isEmpty());
        }

        void graphicalLaunch()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString readyPath = directory.filePath("window.ready");
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("graphical-runner-child"),
                        {"-platform", QGuiApplication::platformName(), readyPath}));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 1);
                ApplicationController controller(catalog);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_COMPARE_WITH_TIMEOUT(
                        controller.applicationState("example-id")->state, State::Running, 3000);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyPath), 5000);
                QFile ready(readyPath);
                QVERIFY(ready.open(QIODevice::ReadOnly));
                const auto lines = ready.readAll().split('\n');
                QCOMPARE(lines.size(), 3);
                const auto processes = runner.findChildren<QProcess *>();
                QCOMPARE(processes.size(), 1);
                QCOMPARE(lines.at(0).toLongLong(), processes.first()->processId());
                QCOMPARE(lines.at(1), QGuiApplication::platformName().toUtf8());
                QCOMPARE(starts.count(), 1);
                QCOMPARE(errors.count(), 0);
                qInfo() << "Graphical child window exposed using"
                        << QGuiApplication::platformName();
                controller.requestClose();
                QTRY_COMPARE_WITH_TIMEOUT(
                        controller.applicationState("example-id")->state, State::Idle, 3000);
        }

        void explicitStop_data()
        {
                QTest::addColumn<bool>("background");
                QTest::addColumn<bool>("duringStartup");
                QTest::newRow("terminate-starting") << false << true;
                QTest::newRow("terminate-running") << false << false;
                QTest::newRow("background-starting") << true << true;
                QTest::newRow("background-running") << true << false;
        }

        void explicitStop()
        {
                QFETCH(bool, background);
                QFETCH(bool, duringStartup);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString readyPath = directory.filePath("stop.ready");
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyPath, "run", "0"}));
                ApplicationCatalog catalog(directory.path());
                ApplicationController controller(
                        catalog,
                        background ? ApplicationController::Policy::Background
                                   : ApplicationController::Policy::Terminate);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy stops(&window, &ShellWindow::applicationStopRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                if (!duringStartup) {
                        QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyPath), 3000);
                        QCOMPARE(controller.applicationState("example-id")->state, State::Running);
                }
                QTest::keyClick(list, Qt::Key_Delete);
                QCOMPARE(stops.count(), 1);
                QCOMPARE(stops.first().at(0).toString(), QString("example-id"));
                QKeyEvent repeat(QEvent::KeyPress, Qt::Key_Delete, Qt::NoModifier, {}, true);
                QApplication::sendEvent(list, &repeat);
                QCOMPARE(stops.count(), 1);
                QTRY_COMPARE_WITH_TIMEOUT(
                        controller.applicationState("example-id")->state, State::Idle, 3000);
                QVERIFY(controller.desiredApplicationId().isEmpty());
                QVERIFY(controller.foregroundApplicationId().isEmpty());
                QCOMPARE(errors.count(), 0);
        }

        void stopTargetsSelectedBackgroundApplication()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString readyA = directory.filePath("a.ready");
                const QString readyB = directory.filePath("b.ready");
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyA, "run", "0"},
                        "a"));
                QVERIFY(addApplication(
                        directory.path(),
                        childPath("process-runner-child"),
                        {readyB, "run", "0"},
                        "b"));
                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 2);
                ApplicationController controller(catalog, ApplicationController::Policy::Background);
                ApplicationProcessRunner runner(controller);
                ShellWindow window(catalog);
                connectRequests(window, controller);
                QSignalSpy stops(&window, &ShellWindow::applicationStopRequested);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyA), 3000);
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(readyB), 3000);
                QCOMPARE(controller.foregroundApplicationId(), QString("b"));
                const auto runB = controller.applicationState("b")->runId;

                QTest::keyClick(list, Qt::Key_Up);
                QTest::keyClick(list, Qt::Key_Delete);
                QCOMPARE(stops.count(), 1);
                QCOMPARE(stops.first().at(0).toString(), QString("a"));
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("a")->state, State::Idle, 3000);
                QCOMPARE(controller.applicationState("b")->state, State::Running);
                QCOMPARE(controller.applicationState("b")->runId, runB);
                QCOMPARE(controller.foregroundApplicationId(), QString("b"));
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Delete);
                QTRY_COMPARE_WITH_TIMEOUT(controller.applicationState("b")->state, State::Idle, 3000);
        }
};

QTEST_MAIN(ApplicationRequestTest)
#include "applicationRequestTest.moc"
