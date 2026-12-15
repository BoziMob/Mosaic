Mosaic structure
================

Mosaic is a lightweight Linux system shell built with Qt 6 Widgets for
industrial embedded devices.

Project layout
--------------

``shell/``
    The Widgets system shell, including authentication, session state and
    application process management.

``compositor/``
    Mosaic's Weston module, which manages window placement, visibility,
    keyboard focus and lock enforcement.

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

Applications support Widgets and Qt Quick and share a Wayland display through
Weston. Systemd manages background services independently.

Shell components
----------------

``shell-core`` manages the application catalogue, application processes and
session state. ``shell-ui`` presents the lock screen, launcher, notification
cards and top bar with time, Wi-Fi and battery status.
``shell-notification-service`` receives :doc:`notifications` over D-Bus.
``shell-window-control`` connects the application and session controllers to
the compositor. ``src/main.cpp`` wires these components together and selects
the PAM authentication backend.
