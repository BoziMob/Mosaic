#pragma once

#include <QString>

struct ApplicationPresentationState
{
        enum class State { Idle, Starting, Running, Stopping };

        QString id;
        QString name;
        State state = State::Idle;
};
