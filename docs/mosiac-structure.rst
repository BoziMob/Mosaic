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
