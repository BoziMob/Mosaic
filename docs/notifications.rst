Application notifications
=========================

An application service can ask Mosaic to show an alert for an installed app.
The centered card displays the title and description. Critical alerts also
display **CRITICAL** and take precedence over the current alert. Pending
critical alerts appear newest first, followed by normal alerts in arrival
order.

While Mosaic is locked, critical alerts remain visible and normal alerts
wait. Press **Handle** on a locked device to select the alert and focus the
password field. Mosaic opens the selected app after successful authentication.
Closing the selected alert cancels that request.

Qt service client
-----------------

Set ``"notifications": true`` on the service in ``mosaic-app.json``.
The generated recipe creates a dedicated system account, adds it to
``mosaic-notifications``, and runs the service under that account. Group
members can post for installed apps. See :doc:`applications` for the service
manifest fields.

For a Qt CMake service, set ``"qt": true`` and link the client to your target.
The notification opt-in makes the client available to the generated recipe.

.. code-block:: cmake

   find_package(MosaicNotifications REQUIRED)
   target_link_libraries(your_service PRIVATE Mosaic::Notifications)

Create one client with the application ID from the manifest and reuse it to post
notifications.

.. code-block:: cpp

   #include <mosaic/NotificationClient.h>

   Mosaic::NotificationClient notifications("example-application");
   auto reply = notifications.post("Inspection required", "Review the latest reading.",
                                   Mosaic::Priority::Critical);

``post()`` returns a ``QDBusPendingReply<>`` immediately. Keep the reply or
attach a ``QDBusPendingCallWatcher`` to check whether Mosaic accepted the
notification. The client uses the system bus and accepts ``Mosaic::Priority::Normal``
and ``Mosaic::Priority::Critical``.

D-Bus protocol
--------------

Call ``PostNotification`` on the system D-Bus with these identifiers.

.. list-table::

   * - Bus name
     - ``org.mosaic.Notifications``
   * - Object path
     - ``/org/mosaic/Notifications``
   * - Interface
     - ``org.mosaic.Notifications1``
   * - Method signature
     - ``ssss``

Supply all four string arguments in order.

.. list-table::
   :header-rows: 1

   * - Argument
     - Accepted value
   * - ``appId``
     - An installed application's manifest ID
   * - ``title``
     - A nonblank line of plain text, at most 80 Unicode characters
   * - ``description``
     - Nonblank plain text, at most 240 Unicode characters. Line breaks are allowed.
   * - ``priority``
     - ``normal`` or ``critical``

An empty reply confirms that Mosaic accepted the alert. It retains the next
alert and up to 16 additional alerts per priority in memory. The bus returns
``org.freedesktop.DBus.Error.AccessDenied`` for unauthorized callers.
Mosaic returns ``org.freedesktop.DBus.Error.InvalidArgs`` for invalid
arguments and ``org.mosaic.Notifications1.QueueFull`` when the requested
priority is at capacity. A call made before the shell registers its bus name
can be retried when the name becomes available.

Example Application check
-------------------------

In a Mosaic DEV image that includes Example Application, leave the app stopped
and run the following command from the privileged serial console. systemd
runs the sender as the example notification service user.

.. code-block:: sh

   service_user="$(systemctl show -p User --value example-application-telemetry.service)"
   test -n "$service_user" &&
       systemd-run --wait --pipe --collect --uid="$service_user" \
           /usr/bin/busctl --system call org.mosaic.Notifications \
           /org/mosaic/Notifications org.mosaic.Notifications1 PostNotification ssss \
           example-application "Inspection required" "Review the latest reading." critical

The centered card displays the example text and the **CRITICAL** label.
Press **Close** and verify the app stays stopped. Run the command again,
press **Handle**, and verify Mosaic selects the app. Repeat with ``normal``
after unlocking to check a normal alert, then post a critical alert while the
normal alert is visible to verify preemption.
