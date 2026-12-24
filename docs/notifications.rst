Application notifications
=========================

Build the C++ example with the project SDK
------------------------------------------

Export and install a matching Linux SDK as described in :doc:`projects`.
On the compatible Linux host, source its ``environment-setup-*`` script.
The standalone example in ``examples/notification`` uses the installed
``Mosaic::Notifications`` CMake target and Qt D-Bus. It does not need a shell
source build. From the Mosaic checkout on that host, run

.. code-block:: bash

   cd examples/notification
   cmake --preset sdk
   cmake --build --preset sdk
   cd ../..

The ``sdk`` preset uses the SDK toolchain and writes the cross-compiled
executable to ``build/notification-sdk/`` in the checkout. In a CMake IDE,
open ``examples/notification`` and select the ``sdk`` configure and build
presets. Start the IDE from the sourced SDK environment so it inherits
``OECORE_NATIVE_SYSROOT`` and the cross-compiler settings. Use a fresh build
directory when changing SDKs.

Test on the target
------------------

Open a fresh shell without the SDK environment for Docker and project commands.
Create a Hello World project as described in :doc:`projects`. From the checkout,
set ``PROJECT`` to the absolute path of that project and copy the example
sources into its bundle.

.. code-block:: bash

   PROJECT=/path/to/kitchen
   mkdir -p "$PROJECT/apps/hello-world/services/notification"
   cp examples/notification/CMakeLists.txt examples/notification/main.cpp \
      "$PROJECT/apps/hello-world/services/notification/"
   cat > "$PROJECT/apps/hello-world/services/notification/notification.service" <<'EOF'
   [Unit]
   Description=Mosaic notification example
   After=mosaic-shell.service

   [Service]
   Type=oneshot
   ExecStart=/usr/bin/mosaic-notification-example hello-application

   [Install]
   WantedBy=multi-user.target
   EOF

Add the following entry to the top-level ``services`` array in
``apps/hello-world/mosaic-app.json``. Create the array if it is absent and
keep the other manifest fields unchanged.

.. code-block:: json

   {
     "id": "notification",
     "source_dir": "services/notification",
     "unit": "services/notification/notification.service",
     "start": "boot",
     "qt": true,
     "notifications": true
   }

Validate the project and build its image and SDK using the local builder
described in :doc:`projects`.

.. code-block:: bash

   mosaic project validate "$PROJECT"
   mosaic project build "$PROJECT" --source --kind both --target qemu

Boot the exported image on the matching target or QEMU. Once Mosaic is running,
run the following on the target as root. The generated service account has
permission to post for the bundle. The command also works if the initial
boot-time post occurred before the shell was ready.

.. code-block:: sh

   systemctl start notification.service
   journalctl -u notification.service --no-pager

The journal should report ``Notification accepted.`` and the shell should show
the critical alert. Press **Close** to dismiss it. The example executable runs
on the target and takes the bundle's application ID as its argument. A host
cross-compiled executable alone does not grant access to the target system bus.

Qt services
-----------

Use ``Mosaic::NotificationClient`` to post alerts from a Qt application
service. In the service entry in
``mosaic-app.json``, set ``"notifications": true`` and ``"qt": true``.
Mosaic adds the Qt and notification build dependencies. Link the client to the
service target in CMake.

.. code-block:: cmake

   find_package(MosaicNotifications REQUIRED)
   target_link_libraries(service_target PRIVATE Mosaic::Notifications)

Create one client with the application's top-level manifest ID and reuse it
for subsequent posts. Mosaic authorizes the account generated for the service.

.. code-block:: cpp

   #include <mosaic/NotificationClient.h>

   Mosaic::NotificationClient notifications("your-application-id");
   auto reply = notifications.post("Inspection required", "Review the latest reading.",
                                   Mosaic::Priority::Critical);

Use a nonblank, single-line title of up to 80 characters and a nonblank
description of up to 240 characters. Both are plain text. Control characters
are rejected except for line feeds in the description.

Critical alerts take precedence and appear newest first, even while locked.
``Mosaic::Priority::Normal`` alerts appear in arrival order once the session
is unlocked and no critical alerts remain. Each priority holds up to 17
alerts, including the one on screen.

``post()`` returns a ``QDBusPendingReply<>``. Use a
``QDBusPendingCallWatcher`` to detect completion, then check the reply with
``isError()`` and ``error()``. A successful reply means Mosaic accepted the alert.
A post can fail if the caller lacks permission, the application ID is unknown,
the text is invalid or the queue for that priority is full.

Rust services
-------------

In the service entry, set ``"notifications": true`` and omit ``qt`` for a
Rust service that does not use Qt. Mosaic provisions the service account and
includes the client source in the generated recipe.

For a service in ``apps/<bundle>/services/<service>/``, add the shared
client to its Cargo dependencies. The generated Yocto recipe unpacks the
bundle under ``apps/`` and the client under ``shell/rust/`` in the same
unpack directory.

.. code-block:: toml

   [dependencies]
   mosaic-notifications = { path = "../../../../shell/rust/mosaic-notifications" }

For native development, temporarily use the absolute path to the client in
your Mosaic checkout. Restore the relative path before building the project
with Yocto. Regenerate and commit ``Cargo.lock`` after adding the dependency.
The client uses Rust edition 2024 and a blocking system-bus connection. Avoid
calling ``post`` on a GUI thread that must remain responsive.

.. code-block:: rust

   use mosaic_notifications::{NotificationClient, Priority};

   let client = NotificationClient::new("your-application-id");
   client.post("Inspection required", "Review the latest reading.", Priority::Critical)?;

Test an installed service
-------------------------

Choose an installed service with ``notifications: true`` and its bundle's
application ID. On the device, replace the two values below with the actual
unit name and manifest ID. Run as root to post as the service account.

.. code-block:: sh

   service=your-service.service
   app_id=your-application-id
   service_user=$(systemctl show --property=User --value "$service")
   test -n "$service_user" &&
       systemd-run --wait --pipe --collect --uid="$service_user" \
           busctl --system call org.mosaic.Notifications /org/mosaic/Notifications \
           org.mosaic.Notifications1 PostNotification ssss "$app_id" \
           "Inspection required" "Review the latest reading." critical

With the session unlocked, press **Close** to dismiss the alert. Run the
command again and press **Handle** to open the application. While locked,
**Handle** returns focus to the password field and opens the chosen application
after successful login.

.. figure:: images/notification.png
   :alt: A critical notification with Close and Handle buttons over Mosaic's launcher.
   :width: 100%
   :align: center

   Critical notification over the launcher.

Native editor setup
-------------------

For native editing without a project SDK, open a shell without the SDK
environment. With Qt 6.7 or newer and PAM development files installed, configure
and install the header-only client from the Mosaic checkout.

.. code-block:: bash

   qt-cmake -S shell -B build/notification-client -DBUILD_TESTING=OFF -DMOSAIC_WAYLAND_CONTROL=OFF
   cmake --install build/notification-client --prefix "$PWD/build/notification-client-prefix"
   qt-cmake -S examples/notification -B build/notification-native-example \
     -DCMAKE_PREFIX_PATH="$PWD/build/notification-client-prefix"
   cmake --build build/notification-native-example

For a native IDE configuration, use the same CMake prefix and Qt installation.
The native executable needs a running Mosaic system bus service and an
authorized account to post. It cannot verify target behavior on its own.

System bus interface
--------------------

The Qt and Rust clients call ``org.mosaic.Notifications1.PostNotification``
on ``org.mosaic.Notifications`` at ``/org/mosaic/Notifications``. The four
arguments are strings in order: application ID, title, description and
priority (``normal`` or ``critical``).

The generated bus policy grants access to the service account. The shell
checks that the supplied ID exists in the catalogue. An unknown ID, invalid
text or invalid priority returns ``org.freedesktop.DBus.Error.InvalidArgs``.
A full notification queue returns ``org.mosaic.Notifications1.QueueFull``. A success has
no return values and confirms acceptance. However it doesn't necessarily confirm presentation.
