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

For a service in ``apps/<bundle>/services/<service>/``, add the shared
client to its Cargo dependencies. The generated Yocto recipe unpacks the
bundle under ``apps/`` and the client under ``shell/rust/`` in the same
unpack directory.

.. code-block:: toml

   [dependencies]
   mosaic-notifications = { path = "../../../../shell/rust/mosaic-notifications" }

For native development, adjust the path to your Mosaic checkout. Regenerate
``Cargo.lock`` after adding the dependency.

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
