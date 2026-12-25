Window management
=================

On the device, systemd starts Weston with the Mosaic module, then the
locked shell. Both the shell and apps draw Wayland surfaces. Only the
shell needs the private control protocol defined in
``compositor/protocol/mosaic-window-manager-v1.xml``.

Session and focus
-----------------

``SessionController`` checks the password through PAM. A failed check
leaves the session locked. After successful authentication,
``WindowController`` requests an unlock through ``WindowControlClient``.
Weston enforces the lock and reports its state to the shell.

Home returns focus to the launcher and stops the active application. Logout
locks the session and stops the active application. See
:doc:`application-lifecycle` for process handling.

Window activation
-----------------

The shell registers each launch with its application ID, run ID and process
ID. Weston reports window availability through ``application_window``.
Once the selected run is ready and the session is unlocked, the shell
requests ``activate_application``. Weston confirms the result using the
request serial. If no first window becomes ready within ten seconds,
the shell requests a stop and reports an application error.

The shell registers the top bar and notification overlay as separate
surfaces. While locked, it draws critical alerts on the lock screen.
See :doc:`notifications` for priority and handling rules.
