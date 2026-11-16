#pragma once

#include <QObject>

class ApplicationCatalog;

class ApplicationController : public QObject
{
        Q_OBJECT

public:
        explicit ApplicationController(ApplicationCatalog &catalog, QObject *parent = nullptr);

        ApplicationCatalog *catalog() const;

private:
        ApplicationCatalog &applicationCatalog;
};
