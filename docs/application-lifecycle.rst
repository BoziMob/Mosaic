Application lifecycle
=====================

Set ``MOSAIC_APP_LIFECYCLE`` in the product distribution configuration
before :doc:`building`. Both policies start apps on demand. Selecting a
running app reuses its window. **Delete** in the launcher stops the
selected app under either policy.

.. list-table::
   :header-rows: 1

   * - Action
     - ``terminate`` (default)
     - ``background`` (comparison)
   * - Close
     - Stop the active app
     - Hide the active app
   * - Switch apps
     - Wait for the previous app to exit
     - Keep the previous app running
   * - Log out
     - Stop the active app and lock
     - Lock and retain running apps

Only ``terminate`` enforces the single-application requirement. With
``background``, application state remains available after the next unlock.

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
