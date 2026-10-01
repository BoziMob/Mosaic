Mosaic structure
================

Mosaic is a lightweight Linux system shell built with Qt 6 and Qt Quick for
industrial embedded devices.

Project layout
--------------

``shell/``
    The system shell, including the lock screen, home screen, application
    launcher, and notification interface.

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

Applications appear in the launcher after unlock and start when selected.
Systemd manages background service startup and operation independently of the
active application.
