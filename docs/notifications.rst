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
whenever the service has an alert to post.

.. code-block:: cpp

   #include <mosaic/NotificationClient.h>

   Mosaic::NotificationClient notifications("example-application");
   auto reply = notifications.post("Inspection required", "Review the latest reading.",
                                   Mosaic::Priority::Critical);

Use a nonblank, single-line title of up to 80 characters and a nonblank
description of up to 240 characters. Both are plain text. Descriptions may
contain line breaks. Use ``Mosaic::Priority::Normal`` for alerts that can
wait until unlock. Critical alerts take precedence and can appear while locked.

``post()`` returns a ``QDBusPendingReply<>``. Use a
``QDBusPendingCallWatcher`` to detect completion, then check the reply with
``isError()`` and ``error()``. A successful reply means Mosaic accepted the alert.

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
