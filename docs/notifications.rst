Application notifications
=========================

An application service can ask Mosaic to show an alert for an installed app.
The centered card displays the title and description. Critical alerts also
display **CRITICAL** and take precedence over the current alert. Pending
critical alerts appear newest first, followed by normal alerts in arrival
order.

**Close** dismisses the alert. **Handle** dismisses it and selects the
registered app through the launcher. This follows the configured application
lifecycle. Receiving or closing an alert leaves the current app running.

While Mosaic is locked, critical alerts remain visible and normal alerts
wait. Press **Handle** on a locked device to select the alert and focus the
password field. Mosaic opens the selected app after successful authentication.
Closing the selected alert cancels that request.

Service interface
-----------------

Run the sender as a dedicated system service user. Provision that account
with primary or supplementary membership in the ``mosaic-notifications``
group in the product layer. Set ``User=`` in its systemd unit. Group members
can post for installed apps. Keep the graphical app account outside the group.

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

   systemd-run --wait --pipe --collect --uid=mosaic-example-notify \
       /usr/bin/busctl --system call org.mosaic.Notifications \
       /org/mosaic/Notifications org.mosaic.Notifications1 PostNotification ssss \
       example-application "Inspection required" "Review the latest reading." critical

The centered card displays the example text and the **CRITICAL** label.
Press **Close** and verify the app stays stopped. Run the command again,
press **Handle**, and verify Mosaic selects the app. Repeat with ``normal``
after unlocking to check a normal alert, then post a critical alert while the
normal alert is visible to verify preemption.
