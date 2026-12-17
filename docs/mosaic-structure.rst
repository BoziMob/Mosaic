Mosaic architecture
===================

The Qt Widgets shell decides which applications run. Weston controls
window placement, visibility and focus. Background services run under
systemd, so closing an application leaves its data sources and notification
producers running.

.. figure:: diagrams/architecture.svg
   :width: 100%
   :alt: Services send alerts to the shell and data to apps. The shell manages app processes and controls windows through Weston.

   Process ownership and communication on the device.

Inside the shell
----------------

``shell/src/main.cpp`` connects controllers and widgets through Qt
signals and slots. Start with the component that owns the behaviour you
want to change.

* ``shell-core`` loads the application catalogue, tracks the session and
  manages processes. ``ApplicationController`` decides when to start or
  stop an app. ``ApplicationProcessRunner`` executes those decisions.
* ``shell-ui`` presents the lock screen, launcher, top bar and notification
  cards. Widgets forward operator actions to the controllers.
* ``shell-notification-service`` receives system bus calls.
  ``NotificationController`` selects the next :doc:`alert <notifications>`
  and handles dismissal and application requests.
* ``shell-window-control`` coordinates session and application state with
  the :doc:`Weston module <compositor>` in ``compositor/``.

Switching applications
----------------------

With the default ``terminate`` policy, the shell waits for A's process
group to exit before starting B. Starting a process and displaying its
window are separate steps.

.. figure:: diagrams/switching.svg
   :width: 100%
   :alt: The shell stops A, starts B and requests activation once Weston reports B's window ready.

   Successful switch from A to B. Registration and window creation can overlap.

See :doc:`application-lifecycle` for process states, failure handling and
the ``background`` comparison policy.

Building a product
------------------

Under ``yocto/layers/``, ``meta-mosaic`` packages the reusable shell.
``meta-mosaic-product`` defines the image, machine integration and
distribution policy. Keep product-specific choices in the product layer.

Each bundle in ``apps/`` supplies a manifest, application code and optional
services. The :doc:`layer generator <app-generation>` turns these into
recipes. At runtime the shell reads installed catalogue entries from
``/usr/share/mosaic/apps/<id>/info.json``. To add a bundle, follow
:doc:`applications`.
