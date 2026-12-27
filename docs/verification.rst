Verification
============

Studio release candidates
-------------------------

A successful package workflow establishes archive assembly and CLI onboarding
on the CI runner. It does not establish a clean desktop installation or a
working embedded image. Packages are unsigned development candidates. Signing,
notarization, automatic updates and automatic publication are not implemented.
See :doc:`studio` for package and Git installation instructions.

Run the lightweight check against an extracted Linux package directory or a
copied macOS application. It needs Python 3 and Git, but no Docker, Rust
compiler or Yocto build.

.. code-block:: bash

   python3 studio/smoke-package.py /path/to/extracted-package
   # On macOS:
   python3 studio/smoke-package.py "/Applications/Mosaic Studio.app"

The check verifies packaged release identities and schemas, framework discovery
from an unrelated directory, empty and Hello World project creation,
development and production validation, a fresh Git clone without local state,
and rejection of a mismatched release without changing its project file.
Temporary projects are removed when the check finishes.

Before promoting a candidate, record the release, commit, host OS and
architecture, target, exact command or UI steps, expected outcome, actual
outcome and an evidence link. Mark every untested scenario explicitly. Repeat
these checks on clean macOS and Linux hosts.

#. Install the package, confirm the Studio name, version and website, and
   create an empty project with Docker stopped. Open the minimal example and
   edit, save, validate and reopen it. Repeat from a fresh project clone.
#. Try a project pinned to another release. Verify rejection and that declining
   an upgrade changes no project files. Verify an accepted, supported upgrade
   separately with a disposable copy.
#. Add an application and a service, exclude and re-enable their bundle, repair
   an invalid path, rename and undo, then reopen. Confirm relative references
   and saved files survive. Test invalid saves and external changes without
   losing the previous file.
#. Follow Studio's builder guidance to build QEMU development and every target
   you intend to claim. Inspect exports and boot each claimed image. Force a
   failure, search its logs and confirm previous exports survive. Cancel a
   build and close during another, checking cleanup and editing recovery.
#. Export an SDK and compile an example on a compatible Linux host. Verify a
   notification on the target. Exporting on macOS is not evidence of native
   macOS SDK execution.
#. Reopen build history, inspect retained logs and reset preferences while
   preserving artifacts. Check real device discovery and disabled placeholder
   controls. Have a new developer complete Hello World without coaching and
   record any missing guidance.

GUI launch, clean-host dependencies, image builds and boots, SDK execution,
device discovery and the hardware acceptance checks below require separate
evidence. The automated onboarding smoke check does not cover them.

Remote build acceptance
-----------------------

Host-side Rust tests use controlled inputs, simulated commands, and isolated
temporary directories. They do not establish an actual network connection,
container build, or detached systemd service's behavior on a real server.

Before promoting a remote-build release, follow :doc:`remote-builds` using
a clean Linux builder and both supported desktop platforms:

* Build the Hello World QEMU development image from a client that has no
  local Docker engine. Download and boot it. Modify an uncommitted source,
  rebuild, and verify the updated behavior and reuse of server caches.
* Start a build; disconnect SSH and close Studio. Reopen it and confirm the
  same job ID and log cursor resume. Cancel another build, verify its
  containers stop, and check force cancellation only on that job.
* Use two independent projects with the same name and separate account
  workspaces. Verify one cannot overwrite another project's inputs or artifacts.
* Generate a production image and SDK, download them, and exercise a
  multi-target build. Test a failed build, interrupted download and
  deliberately corrupted transfer: none may replace a good local export.
* Add or update a managed layer through the remote candidate check. Verify
  failed validation preserves the local project configuration.
* Check server disk usage, log and artifact retention, and behavior after
  a server restart. Record actual result, revision, server/client versions
  and hardware or VM evidence.

All these checks require a real dedicated server. Passing the host tests or
creating a draft PR is not release acceptance.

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

Use the STM32MP135F-DK with 512 MiB RAM, a test application and its
notification-enabled background service. Record the image revision, profile,
resolution, workload, startup time and idle CPU usage. Verify boot, touch,
keyboard, failed and successful login, and logout.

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
