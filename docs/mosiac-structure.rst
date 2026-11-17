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

``MOSAIC_APP_LIFECYCLE`` selects the immutable policy used by
``ApplicationController``. ``Terminate`` (default) waits for termination before switching, while
``Background`` retains previously selected applications. Process state is
separate from foreground selection. ``requestClose()`` returns home and follows
the policy, while ``requestStop(id)`` always requests termination.
