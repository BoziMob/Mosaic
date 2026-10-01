Building Mosaic
===============

The upstream sources in ``yocto/sources/`` are Git submodules on the Yocto 6.0
(``wrynose``) release line.

Build with Docker
-----------------

You need Docker with the Compose plugin to start.

From the repository root, create local user settings and build the host-tools image:

.. code-block:: bash

   printf 'HOST_UID=%s\nHOST_GID=%s\n' "$(id -u)" "$(id -g)" > .env
   docker compose build

On macOS, ensure the checkout's path is allowed under Docker Desktop → Settings
→ Resources → File Sharing. A ``mounts denied`` error means Docker cannot access
the checkout. Add its directory there before running the container.
For builds to work on macOS, you also need to have the code in a case-sensitive
filesystem, which macOS does not use. Create a new macOS case-sensitive APFS
volume and clone the repo there.

Matching the host UID/GID allows the non-root container user to initialize
submodules in the mounted checkout.

Open an initialized build shell:

.. code-block:: bash

   docker compose run --rm builder

The container automatically sources ``setup-build-env``, then starts a shell in
``/workspace/build``. You can also invoke a build directly:

.. code-block:: bash

   docker compose run --rm builder bitbake mc:qemu-dev:mosaic-image

The repository is mounted at ``/workspace``, and ``/workspace/build`` is a persistent
Docker volume. This keeps temporary build files, downloads, and sstate on a
Linux filesystem, including on macOS. The volume hides the host's ``build/``
directory inside the container. Docker build outputs are stored in the volume and
not in the host checkout. Removing a container with ``--rm`` preserves that volume.

To export QEMU DEV deploy artifacts to the host's root ``build/`` directory:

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

The namespace settings allow BitBake's task network isolation with no privileged
container, host networking, or display/device mounts needed for builds.

Set up without Docker
---------------------

Use a supported Linux build host with the
`Yocto host dependencies <https://docs.yoctoproject.org/6.0/ref-manual/system-requirements.html>`_
installed. From the repository root, in Bash or Zsh:

.. code-block:: bash

   source ./setup-build-env

The wrapper initializes submodules using ``git submodule update --init --recursive``,
selects ``yocto/layers/meta-mosaic-product/conf/templates/mosaic``, and sources
OpenEmbedded-Core's ``oe-init-build-env``. It creates ``build/`` at the repository
root and changes the current directory there, with BitBake available in the
current shell. The first run needs network access if submodules are missing.

Always source the wrapper. Executing it in a child shell cannot initialize your
current shell. You can also source it by absolute path from another directory:

.. code-block:: bash

   source /path/to/Mosaic/setup-build-env

Use the same command to re-enter the environment. Existing ``build/conf/`` files
are preserved.

Build DEV and PROD images
-------------------------

After setup:

.. code-block:: bash

   bitbake-layers show-layers
   bitbake-getvar DISTRO

   bitbake mc:qemu-dev:mosaic-image

The available profiles for the targets are:

.. list-table:: Supported build configurations
   :header-rows: 1

   * - Multiconfig
     - Yocto ``MACHINE``
     - Profile
   * - ``qemu-dev``
     - ``qemuarm64``
     - DEV
   * - ``qemu-prod``
     - ``qemuarm64``
     - PROD
   * - ``stm32mp135f-dk-dev``
     - ``stm32mp13-disco``
     - DEV
   * - ``stm32mp135f-dk-prod``
     - ``stm32mp13-disco``
     - PROD

The profile is selected once for the whole build by ``MOSAIC_BUILD_PROFILE``.
The shared profile includes live in ``conf/distro/include/``. Recipes can use
``:mosaic-dev`` and ``:mosaic-prod`` overrides for configuration differences.
DEV does not imply an unoptimized compiler build or different GUI startup.
Installed user applications start only when selected after unlock.

Image filenames include the profile, for example a basename of
``mosaic-image-dev`` or ``mosaic-image-prod``, followed by the machine and normal
Yocto artifact suffixes. Use the corresponding multiconfig directory when
exporting artifacts.

Add another machine
-------------------

Add a base file under ``conf/multiconfig/`` containing the Yocto ``MACHINE`` selection
and ``TMPDIR .= "-${BB_CURRENT_MC}"``. Add DEV and PROD wrappers requiring that
base file and the respective shared profile include. Register both wrappers
in the template's ``BBMULTICONFIG``.
Keep hardware-specific configuration in the BSP machine configuration or
product integration, and profile policy in the shared profile includes.

Permanent project metadata lives under ``yocto/layers/``; upstream submodules live
under ``yocto/sources/``. The root ``build/`` directory is generated and Git-ignored.

Distribution policy
-------------------

``yocto/layers/meta-mosaic-product/conf/distro/mosaic.conf`` defines the shared
DEV and PROD policy. Mosaic uses Poky with glibc, systemd for init and device
management, and journald for logging. Kernel selection and essential hardware
packages follow the machine configuration.

Size optimizations include ``-Os``, unused-section removal through Poky's
``gcsections.inc``, and an explicit distro feature list. Default distro features
are opted out; add required features in the product distro configuration.
Only ``en_US.UTF-8`` is generated and installed (``IMAGE_LINGUAS = "en-us"``),
and translated message catalogs are disabled with ``USE_NLS = "no"``.
Wide-character support remains available.
