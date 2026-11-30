#pragma once

#include <QString>
#include <QStringList>

struct ApplicationInfo
{
        QString id;
        QString name;
        QString version;
        QString executable;
        QStringList arguments;
};
