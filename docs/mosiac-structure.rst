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

Application packaging supports Widgets and Quick. Displaying independent
application windows alongside the shell requires a compositor. Systemd manages
background services independently.

Shell components
----------------

``shell-core`` manages the application catalogue, application processes and
session state. ``shell-ui`` presents the lock screen and application launcher
with Qt Widgets. ``src/main.cpp`` connects the two and selects the PAM
authentication backend.
