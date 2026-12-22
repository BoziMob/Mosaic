Troubleshooting
===============

Run these checks from the device or QEMU root console.

No launcher or lock screen
--------------------------

.. code-block:: sh

   systemctl status mosaic-weston.service mosaic-shell.service
   journalctl -b -u mosaic-weston.service -u mosaic-shell.service --no-pager

First check Weston. If it starts but the shell doesn't connect, compare
``/etc/mosaic/session.env`` with the display settings in :doc:`building`.

Missing app or failed launch
----------------------------

Check ``/usr/share/mosaic/apps/<id>/info.json`` on the device. If it's missing,
check ``enabled`` and ``include_in_prod`` in the source manifest and rebuild
with ``mosaic build``. If it is present, check the installed executable and the
shell journal. ``Application did not open a window`` means the process
started but missed the :doc:`window readiness deadline <compositor>`.

Missing data or alerts
----------------------

For a service, check its status and logs using its unit name.

.. code-block:: sh

   systemctl status <service>.service
   journalctl -b -u <service>.service --no-pager

For access errors, check the account and the manifest's ``notifications``
flag. If a normal alert was accepted, unlock and dismiss critical alerts, as it may
be under those.
