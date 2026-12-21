Application notifications
=========================

Use ``Mosaic::NotificationClient`` to post alerts from a Qt application
service. In the service entry in
``mosaic-app.json``, set ``"notifications": true`` and ``"qt": true``,
and include ``"qtbase"`` in ``build_dependencies``. Link the client to
the service target in CMake.

.. code-block:: cmake

   find_package(MosaicNotifications REQUIRED)
   target_link_libraries(service_target PRIVATE Mosaic::Notifications)

Create one client with the application's top-level manifest ID and reuse it
for subsequent posts. Mosaic authorizes the account generated for the service.

.. code-block:: cpp

   #include <mosaic/NotificationClient.h>

   Mosaic::NotificationClient notifications("example-application");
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

.. figure:: images/notification.png
   :alt: A critical Feed me notification with Close and Handle buttons over Mosaic's launcher.
   :width: 100%
   :align: center

   A critical Pet Simulator notification over the launcher in QEMU ARM64.

Rust services
-------------

For a Cargo service in ``apps/<app>/services/<service>/``, add the shared client:

.. code-block:: toml

   [dependencies]
   mosaic-notifications = { path = "../../../../shell/rust/mosaic-notifications" }

Regenerate ``Cargo.lock`` after adding the dependency.

.. code-block:: rust

   use mosaic_notifications::{NotificationClient, Priority};

   let client = NotificationClient::new("pet-simulator-application");
   client.post("Feed me!", "Your pet is hungry.", Priority::Critical)?;

Post from Example Application
-----------------------------

On a Mosaic DEV image, unlock to the launcher and leave Example Application
stopped. From the root console, post an inspection alert as its telemetry
service account:

.. code-block:: sh

   service_user=$(systemctl show --property=User --value example-application-telemetry.service)
   test -n "$service_user" &&
       systemd-run --wait --pipe --collect --uid="$service_user" \
           /usr/bin/example-application-telemetry --post-notification

Press **Close** on the **Inspection required** card to dismiss it and leave
Example Application stopped. Run the command again and press **Handle** to
open the application. While locked, **Handle** dismisses the card and returns focus
to the password field. After successful login, the shell opens the application
from the last alert you chose to handle.

Native editor setup
-------------------

Use the Yocto service build configuration in the editor to resolve the client
from the build sysroot. For native CMake configuration, install the header-only
client from the Mosaic checkout. This requires Qt and PAM development files.

.. code-block:: sh

   qt-cmake -S shell -B build/notification-client -DBUILD_TESTING=OFF -DMOSAIC_WAYLAND_CONTROL=OFF
   cmake --install build/notification-client --prefix "$PWD/build/notification-sdk"

Set ``CMAKE_PREFIX_PATH`` in the service's CMake configuration to the
installed prefix, then reload the project in the editor.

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
