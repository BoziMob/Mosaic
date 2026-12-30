Remote build servers
====================

Mosaic Studio and the CLI can submit a project to a trusted Linux build
server over SSH. The server runs Mosaic's existing Docker builder. The
desktop does not need a running Docker engine or enough space for a Yocto
workspace when using a remote server.

Server setup
------------

Prepare a dedicated non-root Linux account on a systemd-based x86-64 host:

* Install OpenSSH, rsync, Git, Docker Engine with Compose, and the exact
  Mosaic release used by the client.
* Ensure the non-interactive SSH environment can find the ``mosaic``
  executable and its matching framework has prepared pinned Yocto sources.
* Ensure the build account can run Docker without interactive authentication.
  Docker-capable accounts have extensive host privileges; this is a trusted
  development service, not a hostile multi-tenant isolation boundary.
* An administrator must configure user lingering for the build account
  with ``loginctl enable-linger <build-user>``, so the systemd user manager
  remains available after logout. Verify this on your actual server.
* Provision adequate storage for Yocto workspaces, downloads, sstate,
  and retained images and SDKs. The server checks for at least 10 GiB free
  in its workspace filesystem; that minimum is not a full build-space estimate.
  Limit simultaneous work to the server capacity.

The default server root is ``$XDG_DATA_HOME/mosaic-remote`` or
``$HOME/.local/share/mosaic-remote``. Path components must use ASCII letters,
digits, dots, underscores or hyphens to support macOS rsync. By default the
server retains the last five successful artifact sets per project; set
``MOSAIC_REMOTE_KEEP_ARTIFACTS`` to a positive number in the build account's
non-interactive SSH environment to change this limit. Event logs have bounded
retention and may report a gap when older events expire.

Use an SSH configuration alias, for example ``mosaic-builder``, with
your normal SSH key or agent. Establish and verify the SSH host key before
using Mosaic. The client enforces SSH host-key checking and does not save
passwords or private keys. Do not expose the Docker API to the network.

On the development machine, ensure ``ssh`` and ``rsync`` are installed,
and test the server:

.. code-block:: bash

   mosaic remote check mosaic-builder

The client and server must have the exact same release. To use a 0.6.0 project
with 0.7.0, explicitly upgrade the project:

.. code-block:: bash

   mosaic project upgrade ./my-project

Build from Studio
-----------------

In the project toolbar, open the builder picker and choose
**+ Add remote builder** to open **Settings > Build > Build Servers**.
Add the SSH alias or ``user@host`` and choose **Save Build Settings**.
Select the saved server in the builder picker to submit jobs there.
Use the existing image, SDK, rebuild and cleanup actions.

Configured Yocto mirror URLs must be reachable from the remote builder
container. See :ref:`yocto-mirrors` for supported formats.

The Builds view displays the connection, progress and logs. Closing during
synchronization can cancel the transfer. After submission, choose Leave
Running to detach without cancelling the server job, or Cancel and Close
to request cancellation. Reopening the project resumes the recorded job.
Managed layer changes are saved locally. Choosing **Validate** after saving
runs the optional BitBake check on the selected backend. The builder terminal
is only available for Local builds.
The remote server uses the matching published builder image; custom images,
source builds and local Compose overrides are not supported in remote mode.

Select Download from a completed remote history or artifact entry to
retrieve the job's complete retained output set. The remote build result
and local artifact availability are separate. A failed download cannot
replace the previous good local export.

Build from the command line
---------------------------

Submit a development image job:

.. code-block:: bash

   mosaic remote start mosaic-builder ./my-project --target qemu --profile dev

The command prints the project and job identifiers before submission.
Keep the job ID. If a connection fails during submission, inspect that
same job first. Retry with the same ``--job`` ID and unchanged inputs
rather than blindly creating a second job.

Inspect, follow and fetch the job:

.. code-block:: bash

   mosaic remote status mosaic-builder ./my-project <job-id>
   mosaic remote wait mosaic-builder ./my-project <job-id>
   mosaic remote fetch mosaic-builder ./my-project <job-id>

For SDKs use ``--action sdk`` or ``--action image-and-sdk``.
The same target, variant, profile and job-count options apply, along with the
:ref:`Yocto mirror flags <yocto-mirrors>`. Use
``--action rebuild``, ``clean-selected`` or ``clean-project`` for
server-side rebuild or scoped cleanup.

Closing the client or interrupting the status follower does not cancel the
server job. Use an explicit cancellation request:

.. code-block:: bash

   mosaic remote cancel mosaic-builder ./my-project <job-id>

Use ``--force`` only when cooperative cancellation does not complete.
Follow job status to determine the confirmed outcome.

Synchronization and artifacts
-----------------------------

Remote builds use current working-tree files, including uncommitted and
untracked sources that are not ignored. Keep required application code,
custom layers and initialized submodules inside the independent project.
For non-Git projects, ordinary project files are included. The server
uses its installed Mosaic framework for bundled layers and restores external
layers from their pinned revisions. Local managed checkouts,
VCS metadata, local workspace data and build exports are not copied.
Environment files, standard credential filenames and common private-key
extensions are excluded. Relative symlinks must resolve to included files
or directories inside the project. Never put authentication secrets into
the project tree or rely on exclusion rules to sanitize sensitive data.

The client verifies the transferred file manifest. The remote job retains
its artifact set, and downloading is separate from building. Downloads are
verified and published into the existing project artifact hierarchy in
:doc:`projects`. QEMU requires a downloaded image.

After retrieving a job's outputs, remove its remote retained artifacts:

.. code-block:: bash

   mosaic remote delete-artifacts mosaic-builder ./my-project <job-id>

No automatic privileged setup, public build server, distributed scheduling,
remote builder terminal, or device deployment is included. Live remote
execution, host-specific systemd persistence, boot and SDK behavior must
be verified on a dedicated Linux builder before promoting a release.
