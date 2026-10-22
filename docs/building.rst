Building Mosaic
===============

Build with Docker
-----------------

From the repository root, create local user settings and build the host-tools image:

.. code-block:: bash

   printf 'HOST_UID=%s\nHOST_GID=%s\n' "$(id -u)" "$(id -g)" > .env
   docker compose build

Matching the host UID/GID allows the non-root container user to initialize
submodules in the mounted checkout.

.. raw:: html

   <details>
   <summary>macOS setup notes</summary>

.. note::

   On macOS, ensure the checkout's path is allowed under Docker Desktop → Settings
   → Resources → File Sharing. A ``mounts denied`` error means Docker cannot access
   the checkout. Add its directory there before running the container.

   The checkout also needs a case-sensitive filesystem. If your macOS filesystem
   is case-insensitive, create a case-sensitive APFS volume and clone the repo there.

.. raw:: html

   </details>

Open an initialized build shell:

.. code-block:: bash

   docker compose run --rm builder

The container automatically sources ``setup-build-env``, then starts a shell in
``/workspace/build``. You can also invoke a build directly by running:

.. code-block:: bash

   docker compose run --rm builder mosaic-build mc:qemu-dev:mosaic-image

The repository is mounted at ``/workspace``, and ``/workspace/build`` is a persistent
Docker volume. This keeps temporary build files, downloads, and sstate on a
Linux filesystem (including on macOS). The volume hides the host's ``build/``
directory inside the container. Docker build outputs are stored in the volume and
not in the host checkout. Removing a container with ``--rm`` preserves that volume.

To copy the image and related build outputs for the QEMU development profile
from the Docker volume to ``build/artifacts/`` in your local checkout, from outside of
Docker run:

.. code-block:: bash

   mkdir -p build/artifacts
   docker compose run --rm --entrypoint /bin/bash \
     --volume "$PWD/build/artifacts:/artifacts" builder -c \
     'cp -a /workspace/build/tmp-qemu-dev/deploy/images/. /artifacts/'

The default builder architecture is ``linux/amd64``, providing the same host
architecture across devs. Docker Desktop uses emulation on Apple Silicon,
which is slower than a native Linux x86-64 builder. For a native Arm64 builder,
set ``BUILD_PLATFORM=linux/arm64`` in ``.env`` before building. Use a separate Compose
project (for example ``docker compose -p mosaic-arm64 ...``) to keep its build
volume separate from x86-64 builds.

Set up without Docker
---------------------

Use a supported Linux build host with the
`Yocto host dependencies <https://docs.yoctoproject.org/ref-manual/system-requirements.html>`_
installed. From the repository root, in Bash or Zsh:

.. code-block:: bash

   source ./setup-build-env

The wrapper creates and activates ``.venv-tools``, retaining access to the host's
Yocto Python dependencies. It installs ``tools/requirements.txt`` on first setup
and when that file changes. Unchanged environments skip package installation.
The first install may need network access. Pytest remains an optional development
dependency, installed as described in :doc:`applications`.

Docker uses its prepared Python environment. If its dependencies no longer match
the checkout, setup asks you to rebuild it with ``docker compose build``.

The wrapper initializes submodules using ``git submodule update --init --recursive``,
selects ``yocto/layers/meta-mosaic-product/conf/templates/mosaic``, and sources
OpenEmbedded-Core's ``oe-init-build-env``. It creates ``build/`` at the repository
root and changes the current directory there, with BitBake and ``mosaic-build``
available on ``PATH`` in the current shell. The first run needs network access
if submodules are missing.

Always source the wrapper. Executing it in a child shell cannot initialize your
current shell. You can also source it by absolute path from another directory:

.. code-block:: bash

   source /path/to/Mosaic/setup-build-env

Use the same command to re-enter the environment. Existing ``build/conf/`` files
are preserved.

Build dev and prod images
-------------------------

From the ``build/`` directory entered by setup, run ``mosaic-build`` to generate
the application layer and then invoke BitBake:

.. code-block:: bash

   mosaic-build mc:qemu-dev:mosaic-image

The available profiles for the targets are:

.. list-table:: Supported build configurations
   :header-rows: 1

   * - Multiconfig
     - Yocto ``MACHINE``
     - Profile
   * - ``qemu-dev``
     - ``qemuarm64``
     - dev
   * - ``qemu-prod``
     - ``qemuarm64``
     - prod
   * - ``stm32mp135f-dk-dev``
     - ``stm32mp13-disco``
     - dev
   * - ``stm32mp135f-dk-prod``
     - ``stm32mp13-disco``
     - prod

Each multiconfig sets ``MOSAIC_BUILD_PROFILE`` to ``dev`` or ``prod``.
Without an explicit selection, the profile defaults to ``prod``.
``mosaic.conf`` loads ``conf/distro/include/mosaic-${MOSAIC_BUILD_PROFILE}.inc``
after the shared distro settings. Profile includes own profile-specific distro
policy. Both profiles disable ``ptest`` because Mosaic images do not install
upstream package test suites. This avoids building unused test packages and
generating their additional locales. The dev image still includes debugging
tools and debug symbols through ``tools-debug`` and ``dbg-pkgs``.
Recipes can use ``:mosaic-dev`` and ``:mosaic-prod`` overrides for image contents
and package configuration differences.

Image filenames include the profile, for example a basename of
``mosaic-image-dev`` or ``mosaic-image-prod``, followed by the machine and normal
Yocto artifact suffixes. Use the corresponding multiconfig directory when
exporting artifacts.

QEMU startup
----------------------

QEMU images boot to ``graphical.target``, which starts ``mosaic-shell.service``.
The service runs ``/usr/bin/mosaic-shell`` on VT1 as the locked,
non-login ``mosaic`` account with ``video``, ``input``, and ``render`` group membership. It waits
for DRM card0, VT1, and systemd user-session initialization, and conflicts with
``getty@tty1.service``. If VT1 already has a controlling process, startup fails
instead of waiting for that process to release it. Use the serial console for
administration and diagnostics.
systemd creates ``/run/mosaic`` with mode ``0700`` and sets ``XDG_RUNTIME_DIR``
to that directory.
It also creates ``/var/lib/mosaic`` with mode ``0750`` as ``HOME`` and
``/var/cache/mosaic`` with mode ``0700`` as ``XDG_CACHE_HOME``. These directories
are owned by ``mosaic`` and persist across service restarts and boots.
Output goes to journald, and failures restart after two seconds, with at most
five starts per minute.

The product layer installs ``/etc/mosaic/session.env`` with:

.. code-block:: text

   QT_QPA_PLATFORM=eglfs
   QT_QPA_EGLFS_INTEGRATION=eglfs_kms
   QT_QPA_EGLFS_KMS_CONFIG=/etc/mosaic/eglfs_kms.json
   QT_QPA_EGLFS_HIDECURSOR=1
   QSG_RHI_BACKEND=opengl
   QT_SHADER_CACHE_PATH=/var/cache/mosaic

These settings select EGLFS/KMS and Qt Quick's OpenGL renderer. The installed
``/etc/mosaic/eglfs_kms.json`` selects ``/dev/dri/card0`` and disables the hardware
cursor. The session hides the pointer and stores shader cache files in its
persistent cache directory. Udev rules grant the ``video`` group access to card0
and the ``render`` group access to DRM render nodes.

The QEMU distro override enables ``opengl``. The pinned Qt recipe then enables
``gbm``, ``gles2``, and ``eglfs`` alongside ``kms``, ``libinput``, and ``udev``;
Mesa provides EGL, GLES, GBM, and runtime drivers. The session includes Mesa's
runtime drivers explicitly because they are loaded dynamically, along with Qt
platform/QML plugins and DejaVu Sans. The standard virtio GPU uses Mesa's
software rendering fallback, so host GPU acceleration is not required.
This uses the OpenGL rendering pipeline rather than Qt Quick's software backend.
STM32 graphics configuration is unchanged.

Product graphics policy belongs in ``meta-mosaic-product``, including the service,
environment file, KMS configuration, and udev rules under
``recipes-shell/mosaic-session/``. To change the display setup on a running image,
edit ``/etc/mosaic/session.env`` or ``/etc/mosaic/eglfs_kms.json`` and restart the service.
A missing environment file or failed display/QML startup fails the service.

Lock-screen authentication
--------------------------

The shell package installs ``/etc/pam.d/mosaic-shell``. The authentication backend
selects this PAM service to check the current process user's password and account
status using the system's ``common-auth`` and ``common-account`` stacks, like sudo.
The backend rejects empty passwords and does not open a new login session or
change passwords. ``libpam-runtime`` supplies the common policies, authentication
modules, and password-checking helper. Local edits to the Mosaic policy are
preserved during package upgrades.

Under ``mosaic-shell.service``, the authenticated user is ``mosaic``. The current
boot configuration still locks that account's password and sets
``NoNewPrivileges=yes``. Password provisioning and permission for PAM's
``unix_chkpwd`` helper must be configured before unlocking can work in the image.

Add another machine
-------------------

Add a base file under ``conf/multiconfig/`` containing the Yocto ``MACHINE`` selection
and ``TMPDIR .= "-${BB_CURRENT_MC}"``. Add dev and prod wrappers requiring that
base file and setting ``MOSAIC_BUILD_PROFILE`` to ``dev`` or ``prod``. Register both wrappers
in the template's ``BBMULTICONFIG``.
Keep hardware-specific configuration in the BSP machine configuration or
product integration, and profile policy in the shared profile includes.

Distribution policy
-------------------

``yocto/layers/meta-mosaic-product/conf/distro/mosaic.conf`` defines the shared
dev and prod policy. Mosaic uses Poky with glibc, systemd for init and device
management, and journald for logging.

``MOSAIC_APP_LIFECYCLE`` selects the application lifecycle policy:
``terminate`` (default) for running only one application at a time, or
``background`` for keeping applications running in the background after closing
or switching away from them. Override it in ``build/conf/local.conf``. This changes
reponsiveness and resource use of the system based on needs.
