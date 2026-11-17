#include "ApplicationCatalog.h"
#include <QAbstractItemModelTester>
#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTemporaryDir>
#include <QtTest>

class ApplicationCatalogTest : public QObject
{
        Q_OBJECT

        static QString createExecutable(const QString &directory)
        {
                const QString path = directory + "/program";
                QFile file(path);
                if (!file.open(QIODevice::WriteOnly) || file.write("#!/bin/sh\nexit 0\n") < 0
                    || !file.setPermissions(
                            QFileDevice::ReadOwner | QFileDevice::WriteOwner
                            | QFileDevice::ExeOwner)) {
                        return {};
                }
                return path;
        }

        static QJsonObject metadata(
                const QString &executable,
                const QString &id = "example",
                const QString &name = "Example")
        {
                return {{"id", id},
                        {"name", QJsonObject{{"en", name}}},
                        {"version", "1.2.3"},
                        {"applications",
                         QJsonArray{QJsonObject{
                                 {"id", id},
                                 {"code", executable},
                                 {"runtime", "native"},
                                 {"runtimeParameters", QJsonObject{{"arguments", QJsonArray{}}}}}}}};
        }

        static void writeMetadata(const QString &directory, const QJsonObject &object)
        {
                QVERIFY(QDir().mkpath(directory));
                QFile file(directory + "/info.json");
                QVERIFY(file.open(QIODevice::WriteOnly));
                const QByteArray contents = QJsonDocument(object).toJson();
                QCOMPARE(file.write(contents), contents.size());
        }

private slots:
        void emptyAndMissingDirectories()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                ApplicationCatalog empty(directory.path());
                QAbstractItemModelTester tester(&empty);
                QCOMPARE(empty.rowCount(), 0);
                QVERIFY(!empty.data(QModelIndex()).isValid());

                ApplicationCatalog missing(directory.path() + "/missing");
                QCOMPARE(missing.rowCount(), 0);

                const QString filePath = createExecutable(directory.path());
                QVERIFY(!filePath.isEmpty());
                ApplicationCatalog notDirectory(filePath);
                QCOMPARE(notDirectory.rowCount(), 0);
        }

        void exposesMetadataAndModelRoles()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString executable = createExecutable(directory.path());
                QVERIFY(!executable.isEmpty());
                auto object = metadata(executable, "example", "Example æøå");
                const QStringList arguments{"", " two words ", "æøå 日本語", "${literal}", "--flag"};
                auto launch = object["applications"].toArray().first().toObject();
                launch["runtimeParameters"] = QJsonObject{
                        {"arguments", QJsonArray::fromStringList(arguments)}};
                object["applications"] = QJsonArray{launch};
                writeMetadata(directory.path() + "/example", object);

                ApplicationCatalog catalog(directory.path());
                QAbstractItemModelTester tester(&catalog);
                QCOMPARE(catalog.rowCount(), 1);
                const auto index = catalog.index(0);
                QCOMPARE(catalog.rowCount(index), 0);
                QCOMPARE(catalog.data(index).toString(), QString("Example æøå"));
                QCOMPARE(catalog.data(index, ApplicationCatalog::NameRole), catalog.data(index));
                QCOMPARE(
                        catalog.data(index, ApplicationCatalog::IdRole).toString(),
                        QString("example"));
                QCOMPARE(
                        catalog.data(index, ApplicationCatalog::VersionRole).toString(),
                        QString("1.2.3"));
                QCOMPARE(
                        catalog.data(index, ApplicationCatalog::ExecutableRole).toString(),
                        executable);
                QCOMPARE(
                        catalog.data(index, ApplicationCatalog::ArgumentsRole).toStringList(),
                        arguments);
                QVERIFY(!catalog.data(index, Qt::UserRole + 100).isValid());
                QVERIFY(!catalog.data(catalog.index(1)).isValid());
                ApplicationCatalog other(directory.path());
                QVERIFY(!catalog.data(other.index(0)).isValid());

                auto found = catalog.findById("example");
                QVERIFY(found.has_value());
                QCOMPARE(found->id, QString("example"));
                QCOMPARE(found->name, QString("Example æøå"));
                QCOMPARE(found->version, QString("1.2.3"));
                QCOMPARE(found->executable, executable);
                QCOMPARE(found->arguments, arguments);
                found->name = "Changed copy";
                QCOMPARE(catalog.findById("example")->name, QString("Example æøå"));
                QVERIFY(!catalog.findById("").has_value());
                QVERIFY(!catalog.findById("missing").has_value());

                const auto roles = catalog.roleNames();
                QCOMPARE(roles.value(Qt::DisplayRole), QByteArray("display"));
                QCOMPARE(roles.value(ApplicationCatalog::IdRole), QByteArray("id"));
                QCOMPARE(roles.value(ApplicationCatalog::NameRole), QByteArray("name"));
                QCOMPARE(roles.value(ApplicationCatalog::VersionRole), QByteArray("version"));
                QCOMPARE(roles.value(ApplicationCatalog::ExecutableRole), QByteArray("executable"));
                QCOMPARE(roles.value(ApplicationCatalog::ArgumentsRole), QByteArray("arguments"));
        }

        void sortsAndDeduplicates()
        {
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString executable = createExecutable(directory.path());
                QVERIFY(!executable.isEmpty());
                writeMetadata(directory.path() + "/a-first", metadata(executable, "z", "Zulu"));
                writeMetadata(
                        directory.path() + "/b-duplicate", metadata(executable, "z", "Duplicate"));
                writeMetadata(directory.path() + "/c-second", metadata(executable, "b", "Alpha"));
                writeMetadata(directory.path() + "/d-third", metadata(executable, "a", "Alpha"));

                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 3);
                QCOMPARE(
                        catalog.data(catalog.index(0), ApplicationCatalog::IdRole).toString(),
                        QString("a"));
                QCOMPARE(
                        catalog.data(catalog.index(1), ApplicationCatalog::IdRole).toString(),
                        QString("b"));
                QCOMPARE(catalog.data(catalog.index(2)).toString(), QString("Zulu"));
        }

        void rejectsInvalidMetadata_data()
        {
                QTest::addColumn<QString>("kind");
                for (const QString &kind :
                     {"json",
                      "array-root",
                      "missing-file",
                      "id",
                      "name",
                      "version",
                      "applications",
                      "application-object",
                      "multiple",
                      "mismatched-id",
                      "runtime",
                      "relative-executable",
                      "missing-executable",
                      "nonexecutable",
                      "directory-executable",
                      "arguments",
                      "argument-type",
                      "argument-nul"}) {
                        QTest::newRow(qPrintable(kind)) << kind;
                }
        }

        void rejectsInvalidMetadata()
        {
                QFETCH(QString, kind);
                QTemporaryDir directory;
                QVERIFY(directory.isValid());
                const QString executable = createExecutable(directory.path());
                QVERIFY(!executable.isEmpty());
                auto object = metadata(executable);
                auto launch = object["applications"].toArray().first().toObject();
                if (kind == "id") {
                        object["id"] = 42;
                } else if (kind == "name") {
                        object["name"] = "not an object";
                } else if (kind == "version") {
                        object["version"] = " ";
                } else if (kind == "mismatched-id") {
                        launch["id"] = "other";
                } else if (kind == "runtime") {
                        launch["runtime"] = "qml";
                } else if (kind == "relative-executable") {
                        launch["code"] = "program";
                } else if (kind == "missing-executable") {
                        launch["code"] = directory.path() + "/missing";
                } else if (kind == "nonexecutable") {
                        QVERIFY(QFile::setPermissions(executable, QFileDevice::ReadOwner));
                } else if (kind == "directory-executable") {
                        launch["code"] = directory.path();
                } else if (kind == "arguments") {
                        launch["runtimeParameters"] = QJsonObject{{"arguments", "not an array"}};
                } else if (kind == "argument-type") {
                        launch["runtimeParameters"] = QJsonObject{{"arguments", QJsonArray{42}}};
                } else if (kind == "argument-nul") {
                        launch["runtimeParameters"] = QJsonObject{
                                {"arguments", QJsonArray{QString(QChar::Null)}}};
                }
                object["applications"] = QJsonArray{launch};
                if (kind == "applications") {
                        object.remove("applications");
                } else if (kind == "application-object") {
                        object["applications"] = QJsonArray{42};
                } else if (kind == "multiple") {
                        object["applications"] = QJsonArray{launch, launch};
                }
                const QString invalidDirectory = directory.path() + "/invalid";
                writeMetadata(invalidDirectory, object);
                if (kind == "json" || kind == "array-root") {
                        QFile file(invalidDirectory + "/info.json");
                        QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
                        QVERIFY(file.write(kind == "json" ? "{" : "[]") > 0);
                } else if (kind == "missing-file") {
                        QVERIFY(QFile::remove(invalidDirectory + "/info.json"));
                }
                // A bad package must not prevent discovery of the remaining valid packages.
                writeMetadata(directory.path() + "/valid", metadata(executable, "valid", "Valid"));
                if (kind == "nonexecutable") {
                        const QString validExecutable = createExecutable(
                                directory.path() + "/valid");
                        QVERIFY(!validExecutable.isEmpty());
                        writeMetadata(
                                directory.path() + "/valid",
                                metadata(validExecutable, "valid", "Valid"));
                }

                ApplicationCatalog catalog(directory.path());
                QCOMPARE(catalog.rowCount(), 1);
                QCOMPARE(
                        catalog.data(catalog.index(0), ApplicationCatalog::IdRole).toString(),
                        QString("valid"));
        }
};

QTEST_GUILESS_MAIN(ApplicationCatalogTest)
#include "applicationCatalogTest.moc"
