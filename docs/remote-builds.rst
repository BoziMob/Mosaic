Remote build servers
====================

Mosaic Studio and the CLI can submit a project to a trusted Linux build
server over SSH. The server runs Mosaic's existing Docker builder. The
desktop does not need a running Docker engine or enough space for a Yocto
workspace when using a remote server.

Server setup
------------

Prepare a dedicated, non-root Linux account on a systemd-based x86-64 host:

* Install OpenSSH, rsync, Git, Docker Engine with Compose, and the exact
  Mosaic release used by the client.
* Ensure the server's non-interactive SSH environment can find the
  ``mosaic`` executable, and its framework has prepared, pinned Yocto
  sources. Use the release distribution or a matching source checkout with
  all submodules initialized.
* Ensure the build account can run Docker without interactive authentication.
  A Docker-capable account has extensive host privileges. Only allow
  trusted users; this is not an isolation boundary for hostile tenants.
* Ensure the systemd user manager remains available when the last login
  session closes. An administrator can configure user lingering for this
  account using ``loginctl enable-linger <build-user>``. Test this on
  your actual host before relying on detached jobs.
* Provision sufficient storage for the Yocto workspace, download and
  shared-state caches, and retained images and SDKs. Monitor free space and
  limit simultaneous builds to the capacity of your host. By default the
  server retains the last five successful artifact sets per project. Set
  ``MOSAIC_REMOTE_KEEP_ARTIFACTS`` to a positive number in the server
  account environment to change this limit.

Use an SSH configuration alias, for example ``mosaic-builder``, with
your usual SSH key or agent. Establish and verify the SSH host key before
using Mosaic. The client uses OpenSSH authentication and does not store
private keys or passwords. Do not expose the Docker API to the network.
Server data paths must use ASCII letters, digits, dots, underscores and
hyphens in each path component for compatibility with macOS rsync.

On the development machine, ensure ``ssh`` and ``rsync`` are
available and test the configured server:

.. code-block:: bash

   mosaic remote check mosaic-builder

The client requires an exact release match. Upgrade independently created
0.4.0 projects explicitly before using a 0.5.0 installation:

.. code-block:: bash

   mosaic project upgrade ./my-project

Build from Studio
-----------------

Open the builder picker in the project toolbar and choose
**+ Add remote builder** to open **Settings > Build > Build Servers**.
Add the SSH host alias or ``user@host`` and choose **Save Build Settings**.
Select the saved server in the builder picker to submit jobs there.

Any configured Yocto mirror URLs must be reachable from the remote builder
container. See :ref:`yocto-mirrors` for supported formats.

Use the normal image, SDK, rebuild and cleanup actions. The Builds view
shows progress and diagnostics while connected. If the connection is
interrupted, leave the job running and reconnect rather than resubmit it.
Closing Studio during a remote job offers the choice to leave the job
running or cancel it before closing. Opening the same project again
reattaches to the recorded remote job.

Choose Download from the remote history/artifact entry to retrieve the
completed output set. Previous local outputs remain available until a
verified download replaces them. Managed-layer changes that require a BitBake candidate check use the
selected builder. The remote builder terminal is unavailable.

Build from the command line
---------------------------

On the client, start a remote image job:

.. code-block:: bash

   mosaic remote start mosaic-builder ./my-project --target qemu --profile dev

The command prints the project and job identifiers before submitting the
job. Keep the job ID. If the connection is lost during submission, inspect
that same job before deciding to submit another. Retry with the same
``--job`` ID and unchanged inputs rather than blindly creating a second job.

Use the printed job ID in the following commands:

.. code-block:: bash

   mosaic remote status mosaic-builder ./my-project <job-id>
   mosaic remote wait mosaic-builder ./my-project <job-id>
   mosaic remote fetch mosaic-builder ./my-project <job-id>

For SDKs use ``--action sdk`` or ``--action image-and-sdk``.
The same target, variant, profile and job-count options apply to the remote
submission. The :ref:`Yocto mirror flags <yocto-mirrors>` also apply. Use
``--action rebuild``, ``clean-selected`` or
``clean-project`` for the respective server-side operations.

Disconnecting or closing the client is not cancellation. Use an explicit
request to stop the job:

.. code-block:: bash

   mosaic remote cancel mosaic-builder ./my-project <job-id>

Force cancellation is available with ``--force``; use it only when
cooperative cancellation does not complete. Follow the job status to
confirm its actual outcome.

Synchronization and artifacts
-----------------------------

Remote builds use the working-tree files, not just committed Git content.
Keep required application code, custom layers and initialized submodules
inside the independent project. The server restores managed layers from
their pinned metadata. Local build state, VCS internals and exports are
not copied. Standard credential filenames, environment files and common
private-key extensions are excluded, and relative symlinks must point
to included content inside the project. Local Compose overrides are not
supported in remote mode.
Never put authentication secrets into the project tree or rely on
synchronization to sanitize sensitive source files.

The client validates the transferred contents and receives the remote job's
artifact manifest. Downloading is separate from building. A failed build
or interrupted download does not replace the previous good local export.
Downloaded files use the existing project artifact hierarchy described in
:doc:`projects`; QEMU requires a downloaded image. A successful remote job
can be deleted on the server after retrieving its outputs:

.. code-block:: bash

   mosaic remote delete-artifacts mosaic-builder ./my-project <job-id>

No automatic privileged setup, public build service, remote builder
terminal, distributed scheduling or device deployment is included. Live
remote execution, host-specific systemd persistence, boot and SDK behavior
must be verified using a dedicated builder before promoting a release.
