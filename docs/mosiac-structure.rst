Mosaic structure
================

Mosaic is a lightweight Linux system shell built with Qt 6 Widgets for
industrial embedded devices.

Project layout
--------------

``shell/``
    The Widgets system shell and its authentication/session logic.

``apps/``
    User applications, each in its own folder. Applications must use Qt and
    CMake. Each folder contains a ``mosaic-app.json`` manifest, application
    code, and any bundled services and systemd units. The build parses these
    folders and adds the selected applications to the system.

``yocto/``
    Yocto Project sources and layers for building the images for the supported 
    machines.

``docs/``
    Project documentation.

Application packaging supports Widgets and Quick. The direct display session
owns the screen, while independent application surfaces require compositor and
launcher integration. Systemd manages background services independently.

Shell components
----------------

``shell-core`` owns application lifecycle, session state and authentication
decisions using Qt Core.
``shell/src/ui/`` contains the Widgets presentation. It renders supplied state
and emits user requests. ``src/main.cpp`` connects the window to the session
controller and selects the PAM authentication backend.

Application ownership and request flow
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

``main.cpp`` owns the application catalogue, controller, process runner and shell
window. It constructs the catalogue first so that it outlives the controller and
the UI. The controller stores a non-owning reference to the catalogue, and the UI
borrows it through ``QAbstractItemModel``. Neither reparents or deletes it.

Qt widget parenting owns the presentation hierarchy: ``ShellWindow`` owns its
page stack, which owns ``LauncherPage``; the launcher owns
``ApplicationListWidget``, which owns its list view and empty-state label.
Destroying the window destroys these child widgets while leaving the shared
catalogue available to the controller and replacement windows.

Widgets display model data and emit ``applicationRequested(id)``. The list widget
forwards requests through the launcher and shell window. ``main.cpp`` connects
the window signal to ``ApplicationController::requestApplication()``. The
controller decides the lifecycle actions, and ``ApplicationProcessRunner``
executes them using QProcess. Widgets do not call controllers or processes.
The ``shell-ui`` library depends on Qt Widgets without depending on ``shell-core``;
the executable connects the two layers.

Controller state and error signals also feed presentation setters through
``main.cpp``. State is adapted into ``ApplicationPresentationState`` records,
and the launcher formats and translates their visible text. Application errors
are displayed separately from authentication errors. Widgets receive supplied
data without querying the controller, and runtime feedback does not modify the
installed application catalogue.

The launcher shows starting, running and stopping process states above the app
list. Running indicates process startup, not graphical window readiness. An
application failure appears as a single-line notice sized to the available
width; the full diagnostic remains in its tooltip, accessibility description
and the shell service journal.

``MOSAIC_APP_LIFECYCLE`` selects the immutable policy used by
``ApplicationController``. ``Terminate`` (default) waits for termination before switching, while
``Background`` retains previously selected applications. Process state is
separate from foreground selection. ``requestClose()`` returns home and follows
the policy, while ``requestStop(id)`` always requests termination.

Launcher keyboard actions are Enter to open the selected application, Esc to
request Home, and Delete to request Stop for the selected application ID.
Home follows the lifecycle policy; Stop also terminates background applications.
These requests are forwarded through the UI hierarchy and connected to the
controller in ``main.cpp``. The shortcuts apply while the shell has focus;
returning from a separate application's fullscreen window requires the planned
compositor integration. The Home key retains its normal list-navigation behavior.
