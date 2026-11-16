#include "ApplicationController.h"
#include "ApplicationCatalog.h"

ApplicationController::ApplicationController(ApplicationCatalog &catalog, QObject *parent)
        : QObject(parent)
        , applicationCatalog(catalog)
{}

ApplicationCatalog *ApplicationController::catalog() const
{
        return &applicationCatalog;
}
