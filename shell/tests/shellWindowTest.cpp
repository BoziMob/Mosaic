#include "ShellWindow.h"
#include "ApplicationCatalog.h"
#include "ApplicationController.h"
#include "ApplicationListWidget.h"
#include "LauncherPage.h"
#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QListView>
#include <QPointer>
#include <QPushButton>
#include <QStackedWidget>
#include <QStandardItemModel>
#include <QStringListModel>
#include <QTemporaryDir>
#include <QtTest>

class ApplicationListModel : public QStandardItemModel
{
public:
        static constexpr int IdRole = Qt::UserRole + 17;

        QHash<int, QByteArray> roleNames() const override
        {
                auto roles = QStandardItemModel::roleNames();
                roles.insert(IdRole, "id");
                return roles;
        }
};

class ShellWindowTest : public QObject
{
        Q_OBJECT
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

        void homeAndStopRequests()
        {
                ApplicationListModel applications;
                auto *first = new QStandardItem("Shared name");
                first->setData("first-id", ApplicationListModel::IdRole);
                applications.appendRow(first);
                auto *second = new QStandardItem("Shared name");
                second->setData("second-id", ApplicationListModel::IdRole);
                applications.appendRow(second);
                ShellWindow window(applications);
                QSignalSpy homes(&window, &ShellWindow::homeRequested);
                QSignalSpy stops(&window, &ShellWindow::applicationStopRequested);
                QSignalSpy opens(&window, &ShellWindow::applicationRequested);
                window.show();
                auto *password = window.findChild<QLineEdit *>("password");
                auto *list = window.findChild<QListView *>("applicationList");
                auto *launcher = window.findChild<LauncherPage *>();
                QVERIFY(password);
                QVERIFY(list);
                QVERIFY(launcher);
                QSignalSpy pageHomes(launcher, &LauncherPage::homeRequested);
                QSignalSpy pageStops(launcher, &LauncherPage::applicationStopRequested);
                QTest::keyClick(password, Qt::Key_Escape);
                QTest::keyClick(password, Qt::Key_Delete);
                QCOMPARE(homes.count(), 0);
                QCOMPARE(stops.count(), 0);

                window.setLocked(false);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Delete);
                QCOMPARE(stops.count(), 1);
                QCOMPARE(pageStops.count(), 1);
                QCOMPARE(stops.first().at(0).toString(), QString("second-id"));
                QCOMPARE(pageStops.first().at(0).toString(), QString("second-id"));
                QCOMPARE(opens.count(), 0);
                QTest::keyClick(list, Qt::Key_Escape);
                QCOMPARE(homes.count(), 1);
                QCOMPARE(pageHomes.count(), 1);
                QVERIFY(launcher->isVisible());
                QVERIFY(list->hasFocus());

                QTest::keyClick(list, Qt::Key_Home);
                QCOMPARE(list->currentIndex(), applications.index(0, 0));
                QCOMPARE(homes.count(), 1);
                list->setCurrentIndex(QModelIndex());
                QTest::keyClick(list, Qt::Key_Delete);
                QCOMPARE(stops.count(), 1);
                window.setLocked(true);
                QTest::keyClick(password, Qt::Key_Escape);
                QTest::keyClick(password, Qt::Key_Delete);
                QCOMPARE(homes.count(), 1);
                QCOMPARE(stops.count(), 1);
        }

        void homeWithEmptyCatalog()
        {
                QStringListModel applications;
                ShellWindow window(applications);
                QSignalSpy homes(&window, &ShellWindow::homeRequested);
                QSignalSpy stops(&window, &ShellWindow::applicationStopRequested);
                window.show();
                window.setLocked(false);
                auto *widget = window.findChild<ApplicationListWidget *>();
                QVERIFY(widget);
                QTRY_VERIFY(widget->hasFocus());
                QTest::keyClick(widget, Qt::Key_Escape);
                QCOMPARE(homes.count(), 1);
                QTest::keyClick(widget, Qt::Key_Delete);
                QCOMPARE(stops.count(), 0);
        }

        void runtimePresentationPreservesCatalog()
        {
                ApplicationListModel applications;
                auto *first = new QStandardItem("First application");
                first->setData("first-id", ApplicationListModel::IdRole);
                first->setData("1.2.3", Qt::UserRole + 18);
                first->setData("/usr/bin/first", Qt::UserRole + 19);
                first->setData(QStringList{"--argument", "two words"}, Qt::UserRole + 20);
                applications.appendRow(first);
                auto *second = new QStandardItem("Second application");
                second->setData("second-id", ApplicationListModel::IdRole);
                applications.appendRow(second);
                const auto firstMetadata = applications.itemData(applications.index(0, 0));
                const auto secondMetadata = applications.itemData(applications.index(1, 0));
                QSignalSpy changes(&applications, &QAbstractItemModel::dataChanged);
                QSignalSpy resets(&applications, &QAbstractItemModel::modelReset);
                ShellWindow window(applications);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                auto *status = window.findChild<QLabel *>("applicationStatus");
                QVERIFY(list);
                QVERIFY(status);
                QTest::keyClick(list, Qt::Key_Down);
                const auto selected = list->currentIndex();
                QCOMPARE(selected, applications.index(1, 0));

                window.setApplicationStates(
                        {{"first-id",
                          "First application",
                          ApplicationPresentationState::State::Starting},
                         {"second-id",
                          "Second application",
                          ApplicationPresentationState::State::Running}});
                QCOMPARE(
                        status->text(),
                        QString("First application: Starting\nSecond application: Running"));
                window.setApplicationStates(
                        {{"first-id",
                          "First application",
                          ApplicationPresentationState::State::Stopping},
                         {"second-id",
                          "Second application",
                          ApplicationPresentationState::State::Running}});
                QCOMPARE(
                        status->text(),
                        QString("First application: Stopping\nSecond application: Running"));
                window.setApplicationStates(
                        {{"first-id", "First application", ApplicationPresentationState::State::Idle},
                         {"second-id",
                          "Second application",
                          ApplicationPresentationState::State::Running}});
                QCOMPARE(status->text(), QString("Second application: Running"));
                window.setApplicationError("First application", "Failed to start");
                QCOMPARE(applications.rowCount(), 2);
                QCOMPARE(applications.itemData(applications.index(0, 0)), firstMetadata);
                QCOMPARE(applications.itemData(applications.index(1, 0)), secondMetadata);
                QCOMPARE(changes.count(), 0);
                QCOMPARE(resets.count(), 0);
                QCOMPARE(list->model(), &applications);
                QCOMPARE(list->currentIndex(), selected);
                QTRY_VERIFY(list->hasFocus());
        }

        void conciseApplicationErrors()
        {
                QStringListModel applications({"Example"});
                ShellWindow window(applications);
                window.resize(320, 240);
                window.show();
                window.setLocked(false);
                auto *error = window.findChild<QLabel *>("applicationError");
                QVERIFY(error);
                const QString detail = "Failed to start <program>\n  " + QString(240, 'x');
                const QString fullMessage = "Example: " + detail;
                window.setApplicationError("Example", detail);
                QTRY_VERIFY(error->isVisible());
                QTRY_VERIFY(!error->text().isEmpty());
                const QString compact = error->text();
                QVERIFY(compact.size() < fullMessage.size());
                QVERIFY(!compact.contains('\n'));
                QCOMPARE(error->textFormat(), Qt::PlainText);
                QVERIFY(!error->wordWrap());
                QCOMPARE(error->accessibleDescription(), fullMessage);
                QVERIFY(error->toolTip().contains("&lt;program&gt;"));
                window.resize(900, 240);
                QTRY_VERIFY(error->text().size() > compact.size());
                QCOMPARE(error->accessibleDescription(), fullMessage);

                window.setApplicationError("Example", "Retry failed");
                QTRY_COMPARE(error->text(), QString("Example: Retry failed"));
                window.setApplicationError({}, {});
                QVERIFY(error->isHidden());
                QVERIFY(error->text().isEmpty());
                QVERIFY(error->toolTip().isEmpty());
                QVERIFY(error->accessibleDescription().isEmpty());
                window.setApplicationError("Example", " \n ");
                QVERIFY(error->isHidden());
        }

        void applicationPresentationSetters()
        {
                QStringListModel applications({"Example"});
                ShellWindow window(applications);
                window.show();
                auto *status = window.findChild<QLabel *>("applicationStatus");
                auto *applicationError = window.findChild<QLabel *>("applicationError");
                auto *authenticationError = window.findChild<QLabel *>("authenticationError");
                auto *list = window.findChild<QListView *>("applicationList");
                QVERIFY(status);
                QVERIFY(applicationError);
                QVERIFY(authenticationError);
                QVERIFY(list);
                QVERIFY(status->isHidden());
                QVERIFY(applicationError->isHidden());

                window.setErrorMessage("Authentication rejected");
                window.setApplicationStates(
                        {{"example", "Example", ApplicationPresentationState::State::Starting}});
                window.setApplicationError("Example", "<invalid executable>");
                QVERIFY(!status->isVisible());
                QVERIFY(!applicationError->isVisible());
                QCOMPARE(authenticationError->text(), QString("Authentication rejected"));

                window.setLocked(false);
                QVERIFY(status->isVisible());
                QVERIFY(applicationError->isVisible());
                QCOMPARE(status->text(), QString("Example: Starting"));
                QCOMPARE(applicationError->text(), QString("Example: <invalid executable>"));
                QCOMPARE(status->textFormat(), Qt::PlainText);
                QCOMPARE(applicationError->textFormat(), Qt::PlainText);
                QTRY_VERIFY(list->hasFocus());
                window.setApplicationStates(
                        {{"example", "Example", ApplicationPresentationState::State::Running}});
                QCOMPARE(status->text(), QString("Example: Running"));
                QVERIFY(list->hasFocus());
                QCOMPARE(applications.stringList(), QStringList({"Example"}));

                window.setApplicationStates(
                        {{"example", "Example", ApplicationPresentationState::State::Stopping},
                         {"idle", "Idle app", ApplicationPresentationState::State::Idle}});
                QCOMPARE(status->text(), QString("Example: Stopping"));
                window.setApplicationStates(
                        {{"example", "Example", ApplicationPresentationState::State::Idle}});
                QVERIFY(status->isHidden());
                window.setApplicationStates({});
                window.setApplicationError({}, {});
                QVERIFY(status->isHidden());
                QVERIFY(applicationError->isHidden());
                QCOMPARE(authenticationError->text(), QString("Authentication rejected"));
                window.setLocked(true);
                QVERIFY(authenticationError->isVisible());
        }

        void uiTeardownPreservesBorrowedCatalog()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                ApplicationCatalog catalog(directory.path());
                QPointer<ApplicationCatalog> catalogGuard(&catalog);
                QPointer<LauncherPage> launcher;
                QPointer<ApplicationListWidget> widget;
                QPointer<QListView> list;
                {
                        ApplicationController controller(catalog);
                        {
                                ShellWindow window(catalog);
                                auto *pages = window.findChild<QStackedWidget *>();
                                launcher = window.findChild<LauncherPage *>();
                                widget = window.findChild<ApplicationListWidget *>();
                                list = window.findChild<QListView *>("applicationList");
                                QVERIFY(pages);
                                QVERIFY(launcher);
                                QVERIFY(widget);
                                QVERIFY(list);
                                QCOMPARE(launcher->parentWidget(), pages);
                                QCOMPARE(widget->parentWidget(), launcher.data());
                                QCOMPARE(list->parentWidget(), widget.data());
                                QCOMPARE(list->model(), &catalog);
                                QVERIFY(!catalog.parent());
                        }
                        QVERIFY(launcher.isNull());
                        QVERIFY(widget.isNull());
                        QVERIFY(list.isNull());
                        QVERIFY(!catalogGuard.isNull());
                        QCOMPARE(controller.catalog(), &catalog);
                        QCOMPARE(controller.catalog()->rowCount(), 0);

                        ShellWindow replacement(catalog);
                        auto *replacementList = replacement.findChild<QListView *>(
                                "applicationList");
                        QVERIFY(replacementList);
                        QCOMPARE(replacementList->model(), &catalog);
                }
                QVERIFY(!catalogGuard.isNull());
                QVERIFY(!catalog.parent());
        }

        void submission()
        {
                QStringListModel applications;
                ShellWindow window(applications);
                QSignalSpy requests(&window, &ShellWindow::unlockRequested);
                window.show();
                auto *field = window.findChild<QLineEdit *>("password");
                auto *pages = window.findChild<QStackedWidget *>();
                QCOMPARE(field->echoMode(), QLineEdit::Password);
                QCOMPARE(pages->currentIndex(), 0);

                QTest::keyClick(field, Qt::Key_Return);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString());

                window.resize(480, 640);
                field->setText("secret");
                QTest::keyClick(field, Qt::Key_Return);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString("secret"));
                QVERIFY(field->text().isEmpty());

                window.setUnlockEnabled(false);
                QVERIFY(!field->isEnabled());
                QCOMPARE(pages->currentIndex(), 0);
                window.setErrorMessage("Authentication rejected");
                window.setUnlockEnabled(true);
                QVERIFY(field->isEnabled());
                QTRY_VERIFY(field->hasFocus());
                QCOMPARE(
                        window.findChild<QLabel *>("authenticationError")->text(),
                        QString("Authentication rejected"));

                window.setErrorMessage("");
                window.setLocked(false);
                QCOMPARE(pages->currentIndex(), 1);
                QVERIFY(window.findChild<QLabel *>("authenticationError")->text().isEmpty());
                field->setText("discard");
                window.setLocked(true);
                QCOMPARE(pages->currentIndex(), 0);
                QVERIFY(field->text().isEmpty());
                QTRY_VERIFY(field->hasFocus());
        }

        void applicationList()
        {
                QStringListModel applications({"First application", "Second application"});
                ShellWindow window(applications);
                window.show();
                auto *pages = window.findChild<QStackedWidget *>();
                auto *launcher = window.findChild<LauncherPage *>();
                QVERIFY(pages);
                QVERIFY(launcher);
                auto *widget = launcher->findChild<ApplicationListWidget *>();
                QVERIFY(widget);
                auto *list = widget->findChild<QListView *>("applicationList");
                auto *empty = widget->findChild<QLabel *>("applicationListEmptyState");
                QVERIFY(list);
                QVERIFY(empty);
                QVERIFY(!launcher->isVisible());

                window.setLocked(false);
                QCOMPARE(pages->currentWidget(), launcher);
                QVERIFY(list->isVisible());
                QVERIFY(!empty->isVisible());
                QCOMPARE(list->model(), &applications);
                QVERIFY(!applications.parent());
                QCOMPARE(list->model()->rowCount(), 2);
                QCOMPARE(
                        list->model()->data(list->model()->index(0, 0)).toString(),
                        QString("First application"));
                QCOMPARE(list->editTriggers(), QAbstractItemView::NoEditTriggers);
                QTRY_VERIFY(list->hasFocus());

                QTest::keyClick(list, Qt::Key_Down);
                QTest::keyClick(list, Qt::Key_Return);
                QTest::keyClick(list, Qt::Key_F2);
                QCOMPARE(
                        applications.stringList(),
                        QStringList({"First application", "Second application"}));
                QCOMPARE(pages->currentWidget(), launcher);

                window.setLocked(true);
                QVERIFY(!launcher->isVisible());
                QTRY_VERIFY(window.findChild<QLineEdit *>("password")->hasFocus());
                window.setLocked(false);
                QVERIFY(list->isVisible());
                QTRY_VERIFY(list->hasFocus());
        }

        void emptyApplicationList()
        {
                QStringListModel applications;
                ShellWindow window(applications);
                window.show();
                window.setLocked(false);
                auto *list = window.findChild<QListView *>("applicationList");
                auto *empty = window.findChild<QLabel *>("applicationListEmptyState");
                QVERIFY(list);
                QVERIFY(empty);
                QVERIFY(!list->isVisible());
                QVERIFY(empty->isVisible());
                QCOMPARE(empty->text(), QString("No applications installed"));

                applications.setStringList({"Installed application"});
                QVERIFY(list->isVisible());
                QVERIFY(!empty->isVisible());
                applications.setStringList({});
                QVERIFY(!list->isVisible());
                QVERIFY(empty->isVisible());
        }

        void applicationRequestsUseId()
        {
                ApplicationListModel applications;
                auto *first = new QStandardItem("Shared display name");
                first->setData("first-id", ApplicationListModel::IdRole);
                applications.appendRow(first);
                auto *second = new QStandardItem("Shared display name");
                second->setData("second-id", ApplicationListModel::IdRole);
                applications.appendRow(second);
                ApplicationListWidget widget(applications);
                QSignalSpy requests(&widget, &ApplicationListWidget::applicationRequested);
                QVERIFY(requests.isValid());
                widget.show();
                auto *list = widget.findChild<QListView *>("applicationList");
                QVERIFY(list);
                list->setFocus();
                QTRY_VERIFY(list->hasFocus());
                QCOMPARE(list->currentIndex(), applications.index(0, 0));
                QTest::keyClick(list, Qt::Key_Down);
                QCOMPARE(list->currentIndex(), applications.index(1, 0));
                QTest::keyClick(list, Qt::Key_Up);
                QCOMPARE(list->currentIndex(), applications.index(0, 0));
                QTest::keyClick(list, Qt::Key_Down);
                QCOMPARE(requests.count(), 0);

                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString("second-id"));
                QTest::keyClick(list, Qt::Key_Enter);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString("second-id"));

                QKeyEvent repeat(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier, {}, true);
                QApplication::sendEvent(list, &repeat);
                QCOMPARE(requests.count(), 0);
                list->setCurrentIndex(QModelIndex());
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 0);
        }

        void invalidApplicationIds_data()
        {
                QTest::addColumn<QVariant>("id");
                QTest::newRow("missing") << QVariant();
                QTest::newRow("empty") << QVariant(QString());
                QTest::newRow("blank") << QVariant(QString(" "));
                QTest::newRow("number") << QVariant(42);
        }

        void invalidApplicationIds()
        {
                QFETCH(QVariant, id);
                ApplicationListModel applications;
                auto *item = new QStandardItem("Display name is not an ID");
                item->setData(id, ApplicationListModel::IdRole);
                applications.appendRow(item);
                ApplicationListWidget widget(applications);
                QSignalSpy requests(&widget, &ApplicationListWidget::applicationRequested);
                auto *list = widget.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 0);
        }

        void modelWithoutIdRole()
        {
                QStringListModel applications({"Display name is not an ID"});
                ApplicationListWidget widget(applications);
                QSignalSpy requests(&widget, &ApplicationListWidget::applicationRequested);
                auto *list = widget.findChild<QListView *>("applicationList");
                QVERIFY(list);
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 0);
        }

        void mouseDoesNotSelectOrRequestApplications()
        {
                ApplicationListModel applications;
                auto *first = new QStandardItem("First");
                first->setData("first-id", ApplicationListModel::IdRole);
                applications.appendRow(first);
                auto *second = new QStandardItem("Second");
                second->setData("second-id", ApplicationListModel::IdRole);
                applications.appendRow(second);
                ApplicationListWidget widget(applications);
                QSignalSpy requests(&widget, &ApplicationListWidget::applicationRequested);
                widget.show();
                auto *list = widget.findChild<QListView *>("applicationList");
                QVERIFY(list);
                const auto firstIndex = applications.index(0, 0);
                const auto secondIndex = applications.index(1, 0);
                const auto position = list->visualRect(secondIndex).center();
                QTest::mouseClick(list->viewport(), Qt::LeftButton, Qt::NoModifier, position);
                QTest::mouseDClick(list->viewport(), Qt::LeftButton, Qt::NoModifier, position);
                QCOMPARE(list->currentIndex(), firstIndex);
                QCOMPARE(requests.count(), 0);
                QTest::keyClick(list, Qt::Key_Down);
                QCOMPARE(list->currentIndex(), secondIndex);
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(requests.count(), 1);
                QCOMPARE(requests.takeFirst().at(0).toString(), QString("second-id"));
        }

        void forwardsApplicationRequestsToController()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString executablePath = directory.filePath("program");
                QFile executable(executablePath);
                QVERIFY(executable.open(QIODevice::WriteOnly));
                QVERIFY(executable.write("fixture, never executed\n") > 0);
                QVERIFY(executable.setPermissions(QFileDevice::ReadOwner | QFileDevice::ExeOwner));
                executable.close();

                QVERIFY(QDir().mkpath(directory.filePath("example-id")));
                QFile metadata(directory.filePath("example-id/info.json"));
                QVERIFY(metadata.open(QIODevice::WriteOnly));
                const QJsonObject
                        object{{"id", "example-id"},
                               {"name", QJsonObject{{"en", "Example display name"}}},
                               {"version", "1"},
                               {"applications",
                                QJsonArray{QJsonObject{
                                        {"id", "example-id"},
                                        {"runtime", "native"},
                                        {"code", executablePath},
                                        {"runtimeParameters",
                                         QJsonObject{{"arguments", QJsonArray{}}}}}}}};
                QVERIFY(metadata.write(QJsonDocument(object).toJson()) > 0);
                metadata.close();

                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 1);
                ApplicationController controller(catalog);
                ShellWindow window(catalog);
                connect(&window,
                        &ShellWindow::applicationRequested,
                        &controller,
                        &ApplicationController::requestApplication);
                auto *launcher = window.findChild<LauncherPage *>();
                auto *list = window.findChild<QListView *>("applicationList");
                auto *password = window.findChild<QLineEdit *>("password");
                QVERIFY(launcher);
                QVERIFY(list);
                QVERIFY(password);
                QSignalSpy pageRequests(launcher, &LauncherPage::applicationRequested);
                QSignalSpy windowRequests(&window, &ShellWindow::applicationRequested);
                QSignalSpy starts(&controller, &ApplicationController::startRequested);
                QVERIFY(pageRequests.isValid());
                QVERIFY(windowRequests.isValid());
                QVERIFY(starts.isValid());

                window.show();
                QTest::keyClick(password, Qt::Key_Return);
                QCOMPARE(windowRequests.count(), 0);
                QCOMPARE(starts.count(), 0);
                window.setLocked(false);
                QTRY_VERIFY(list->hasFocus());
                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(pageRequests.count(), 1);
                QCOMPARE(windowRequests.count(), 1);
                QCOMPARE(pageRequests.first().at(0).toString(), QString("example-id"));
                QCOMPARE(windowRequests.first().at(0).toString(), QString("example-id"));
                QCOMPARE(controller.desiredApplicationId(), QString("example-id"));
                QCOMPARE(
                        controller.applicationState("example-id")->state,
                        ApplicationController::State::Starting);
                QCOMPARE(starts.count(), 1);

                QTest::keyClick(list, Qt::Key_Return);
                QCOMPARE(pageRequests.count(), 2);
                QCOMPARE(windowRequests.count(), 2);
                QCOMPARE(starts.count(), 1);
                window.setLocked(true);
                QTest::keyClick(password, Qt::Key_Return);
                QCOMPARE(windowRequests.count(), 2);
                QCOMPARE(starts.count(), 1);
        }
};
QTEST_MAIN(ShellWindowTest)
#include "shellWindowTest.moc"
