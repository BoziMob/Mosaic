Application lifecycle
=====================

Mosaic starts apps on demand and runs one user app at a time. When you
switch apps, the shell waits for the active app's process group to exit
before starting the next app. Selecting the running app reuses its window.
Closing the app or logging out stops it. Background services run independently.

When upgrading from Mosaic 0.1.0, remove any ``MOSAIC_APP_LIFECYCLE``
setting from your Yocto configuration. Mosaic 0.2.0 stops the active
app when you switch to another app.

Process states
--------------

``ApplicationController`` tracks the requested app separately from the
foreground app. A new run ID identifies each launch so that late callbacks
from an earlier run cannot change the new one.

* **Idle** — the catalogue entry has no active launch.
* **Starting** — the runner starts the executable in its own process group.
* **Running** — the process has started. :doc:`compositor` describes when
  its window can receive focus.
* **Stopping** — the runner sends ``SIGTERM`` to the group, then ``SIGKILL``
  if processes remain after one second.

When the run finishes, the controller removes it and checks the latest
selection. If the selected app fails to start or crashes, the selection
clears and the operator can retry from the launcher.
