Verification
============

Image dependencies
------------------

On a Linux builder, inspect the production image package manifest with all
application bundles disabled. Confirm the shell-only dependency path does not
install Qt Quick/QML or Mesa. Repeat with a Widgets application and a Quick
application selected, checking that each includes its required services and
runtime. Investigate transitive dependencies and recommendations rather than
assuming that removing an explicit package removes it from the image.

Reference device
----------------

Use the STM32MP135F-DK with 512 MiB RAM, ``terminate``, a test application
and its notification-enabled background service. Record the image revision, profile, resolution,
workload, startup time and idle CPU usage. Verify boot, touch, keyboard,
failed and successful login, and logout.

* **Recovery** — crash the active test app. Check that the launcher returns,
  the shell and background service retain their PIDs, a new alert appears
  and the app can be relaunched manually.
* **Alerts** — send a :doc:`critical alert <notifications>` from the launcher
  and over a running app with a normal alert visible. Measure from shell
  receipt to the first visible critical frame using synchronised timestamps.
  Check the one-second limit and confirm the app PID stays unchanged.
* **Memory** — sample at home, during app use and alerts, and throughout
  launch, shutdown and crash recovery. Record the sampling interval and
  peak per scenario. Include the kernel, Weston, Qt and required services.
  Exclude product apps and services, account for shared pages once and
  document cache treatment. Report total device use separately. Platform
  use must stay below 100 MiB in normal use and 150 MiB across all scenarios.

For a 24-hour stability test, repeat launches, closes and alerts. Record
restarts, missed responses and memory peaks. QEMU results alone cannot
establish hardware acceptance.
