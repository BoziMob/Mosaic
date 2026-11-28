#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationProcessRunner.h"
#include "ShellWindow.h"
#include <QDir>
#include <QFile>
#include <QIdentityProxyModel>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QListView>
#include <QProcess>
#include <QTemporaryDir>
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
                const QString &directory, const QString &executable, const QStringList &arguments)
        {
                const QString path = directory + "/example-id";
                if (!QDir().mkpath(path)) {
                        return false;
                }
                const QJsonObject
                        launch{{"id", "example-id"},
                               {"runtime", "native"},
                               {"code", executable},
                               {"runtimeParameters",
                                QJsonObject{{"arguments", QJsonArray::fromStringList(arguments)}}}};
                const QJsonObject metadata{
                        {"id", "example-id"},
                        {"name", QJsonObject{{"en", "Display name differs from application ID"}}},
                        {"version", "1"},
                        {"applications", QJsonArray{launch}}};
                QFile file(path + "/info.json");
                const QByteArray contents = QJsonDocument(metadata).toJson();
                return file.open(QIODevice::WriteOnly) && file.write(contents) == contents.size();
        }

private slots:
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
                connect(&window,
                        &ShellWindow::applicationRequested,
                        &controller,
                        &ApplicationController::requestApplication);
                QSignalSpy requests(&window, &ShellWindow::applicationRequested);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QSignalSpy errors(&controller, &ApplicationController::errorOccurred);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTRY_VERIFY(list->hasFocus());

                list->setCurrentIndex(QModelIndex());
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 0);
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

                controller.requestClose();
                if (background) {
                        QCOMPARE(controller.applicationState("example-id")->state, State::Running);
                        QVERIFY(controller.foregroundApplicationId().isEmpty());
                        QTest::keyClick(list, Qt::Key_Return);
                        QCOMPARE(controller.applicationState("example-id")->runId, runId);
                        QCOMPARE(process->processId(), pid);
                        QCOMPARE(starts.count(), 1);
                        QVERIFY(controller.requestStop("example-id"));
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
                connect(&window,
                        &ShellWindow::applicationRequested,
                        &controller,
                        &ApplicationController::requestApplication);
                QSignalSpy requests(&window, &ShellWindow::applicationRequested);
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
                connect(&window,
                        &ShellWindow::applicationRequested,
                        &controller,
                        &ApplicationController::requestApplication);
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
};

QTEST_MAIN(ApplicationRequestTest)
#include "applicationRequestTest.moc"
