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

The build template enables BitBake disk monitoring with ``BB_DISKMON_DIRS``.
BitBake stops scheduling tasks when free space or inodes run low and halts the
build at critical thresholds. If the monitor stops a build, free space on the
filesystem named in the message and retry.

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
   * - ``osd32mp1-red-dev``
     - ``osd32mp1-red``
     - dev
   * - ``osd32mp1-red-prod``
     - ``osd32mp1-red``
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

Octavo Systems OSD32MP1-RED
---------------------------

The ``osd32mp1-red`` target is for **Rev 1.1** with an STM32MP157C,
512 MiB DDR, HDMI and microSD. Check the revision next to the SiP using
the photo under `Design Files <https://octavosystems.com/octavo_products/osd32mp1-red/>`_.
The `Octavo BSP <https://github.com/octavosystems/meta-octavo-osd32mp1/tree/24620c639dd55bd1148bb26e5f9eae55ed72e03e>`_
lists Rev 1.2 and the 1 GiB variant separately as unsupported.

The ``meta-mosaic-octavo`` layer connects the Wrynose ST recipes to the
pinned ``yocto/sources/meta-octavo-osd32mp1`` submodule. Keep the upstream
Scarthgap layer out of ``BBLAYERS``. Its patches are read directly from
the submodule, with board selection handled by the Wrynose layer.

The BRK prerequisites provide Makefile entries and OP-TEE board registration
needed by the RED patches. The SD image boots the RED device tree with
OP-TEE. The kernel command line disables the unused DSI panel.

For existing build directories, add ``yocto/layers/meta-mosaic-octavo``
to ``build/conf/bblayers.conf`` using the same path prefix as
``meta-mosaic-product``. Add the two profile names to
``BBMULTICONFIG`` in ``build/conf/local.conf`` if missing.
From the initialized build directory:

.. code-block:: bash

   mosaic-build mc:osd32mp1-red-dev:mosaic-image
   mosaic-build mc:osd32mp1-red-prod:mosaic-image

Find the development ``.wic`` image under
``tmp-osd32mp1-red-dev/deploy/images/osd32mp1-red/``.
Write it to a spare microSD card, which erases its contents.
Select SD boot, connect HDMI and USB input, then power on.
Check the serial console for the RED board name and memory size.
Verify that the lock screen appears on HDMI, unlock and launch an app.
For display issues, inspect ``/sys/class/drm/*/status`` and
``journalctl -b -u mosaic-weston -u mosaic-shell``.

Custom Octavo OSD32MP15x boards
-------------------------------

Use a separate Yocto machine for each board design. The SiP family include
provides the STM32MP15 CPU tune, Octavo DDR definitions and Mosaic session
compatibility. The SD card include adds the OP-TEE boot scheme and partition
layout. Only the RED machine selects the RED device trees, HDMI bridge
configuration and DSI override.

For example, a product layer with an SD-booting board can define
``conf/machine/stm32mp157c-panel.conf`` as follows:

.. code-block:: text

   require conf/machine/include/osd32mp15x-sdcard.inc
   EXTERNAL_DEVICETREE_SDCARD = "${OSD32MP15X_DT}"

``OSD32MP15X_DT`` defaults to the machine name. Set it explicitly if the
device-tree basename differs. Use one basename without a file extension.
The SD image uses it to select the board's TF-A and FIP binaries.

Supply the board's device trees through ST's ``external-dt`` recipe.
For example, add ``recipes-extended/external-dt/external-dt_%.bbappend``
in the product layer:

.. code-block:: text

   FILESEXTRAPATHS:prepend := "${THISDIR}/files:"
   SRC_URI:append:stm32mp157c-panel = " file://panel.patch"

Place ``panel.patch`` under the adjacent ``files/`` directory. It must add
the board files to the ST source tree under ``stm32mp1/tf-a/``,
``stm32mp1/optee/``, ``stm32mp1/u-boot/`` and ``stm32mp1/linux/``.
Match the exact SiP, DDR size and timings, regulators, clocks, boot pins,
storage and display wiring. Enable the required DRM and input drivers in
the board's kernel configuration.

Register the product layer in ``bblayers.conf``. For a standalone build,
set ``MACHINE = "stm32mp157c-panel"`` and ``MOSAIC_BUILD_PROFILE = "dev"``
in ``local.conf``, then run ``mosaic-build mosaic-image``. Verify memory
size and the selected device tree on the serial console before testing
the display and input. The example requires your board files.

For eMMC or a different boot layout, require
``conf/machine/include/osd32mp15x.inc`` directly and supply the storage
configuration and partition layout in the product layer.

Raspberry Pi
------------

Use the BSP machine name followed by **-dev** or **-prod**. From the
initialized build directory, for example:

.. code-block:: bash

   mosaic-build mc:raspberrypi4-64-dev:mosaic-image
   mosaic-build mc:raspberrypi5-prod:mosaic-image

``mosaic-build`` registers only the requested Pi profiles for each invocation.
For direct BitBake use, add the desired names to ``BBMULTICONFIG`` in
``build/conf/local.conf`` instead.

.. list-table:: Raspberry Pi build targets
   :header-rows: 1

   * - Hardware
     - 32-bit machine
     - 64-bit machine
   * - Pi 1 / Zero / Zero W
     - ``raspberrypi`` / ``raspberrypi0`` / ``raspberrypi0-wifi``
     - —
   * - Zero 2 W
     - ``raspberrypi0-2w``
     - ``raspberrypi0-2w-64``
   * - Pi 2
     - ``raspberrypi2``
     - ``raspberrypi2-64`` (BCM2837 only)
   * - Pi 3
     - ``raspberrypi3``
     - ``raspberrypi3-64``
   * - Pi 4 / 400 / CM4
     - ``raspberrypi4``
     - ``raspberrypi4-64``
   * - Pi 5
     - —
     - ``raspberrypi5``
   * - CM1 / CM3
     - ``raspberrypi-cm`` / ``raspberrypi-cm3``
     - —
   * - CM5 IO Board
     - —
     - ``raspberrypi-cm5-io-board``
   * - Multi-board BSP images
     - ``raspberrypi-armv7``
     - ``raspberrypi-armv8``

Verify each board and carrier before deployment. The profiles use full KMS
with Pixman and the BSP's SD card layout. Wireless firmware with the
``synaptics-killswitch`` license flag requires separate acceptance.
See ``meta-raspberrypi/docs/ipcompliance.md``.

For the Pi 4 development example, locate the ``.wic.bz2`` disk image and
``.wic.bmap`` block map under
``tmp-raspberrypi4-64-dev/deploy/images/raspberrypi4-64/``.
Write the image to the intended SD card with ``bmaptool``. This erases
the destination. Connect HDMI and a USB keyboard before powering on.
Verify the lock screen, unlock, launch an application and return home.
Development images allow root access over serial. Check startup with
``journalctl -b -u mosaic-weston -u mosaic-shell`` and verify that the
production root is mounted read-only in ``/proc/mounts``.

Graphical session and QEMU
--------------------------

Mosaic images start Weston with Mosaic's window policy, then the locked
Qt Widgets shell. Weston owns DRM, VT1 and input devices through seatd and uses
the Pixman software renderer. The shell and applications share a Wayland display.

Start QEMU from the repository root:

.. code-block:: bash

   docker compose run --rm -p 127.0.0.1:5900:5900 builder \
     runqemu tmp-qemu-dev/deploy/images/qemuarm64/mosaic-image-dev-qemuarm64.rootfs.qemuboot.conf \
     slirp snapshot publicvnc serialstdio

Connect a VNC viewer to ``localhost:5900``. The terminal provides the guest's
serial console for administration. ``snapshot`` discards guest changes on exit.

Display settings are installed as ``/etc/mosaic/weston.ini`` and
``/etc/mosaic/session.env``. The latter sets the shared Qt environment:

.. literalinclude:: ../yocto/layers/meta-mosaic-product/recipes-shell/mosaic-session/files/session.env
   :language: text

``mosaic-weston.service`` runs as ``mosaic-weston``. ``mosaic-shell.service`` and
its applications run as ``mosaic`` after the compositor is ready. Systemd creates
their runtime directories and cleans up application processes when restarting
the shell. Fatal display errors return to a fresh login screen.

From the guest's root console, inspect both services with:

.. code-block:: bash

   journalctl -b -u mosaic-weston.service -u mosaic-shell.service --no-pager

Native shell development
------------------------

For Wayland development, use the target's Qt release with Widgets, Concurrent,
Test, WaylandClient and matching GUI private headers. Also install CMake, C and
C++17 compilers, PAM and Wayland client development files, ``pkg-config`` and
``wayland-scanner``. Build from the repository root:

.. code-block:: bash

   qt-cmake -S shell -B shell/build -DBUILD_TESTING=ON
   cmake --build shell/build
   ctest --test-dir shell/build --output-on-failure
   ./shell/build/app

For desktop development without Wayland integration, add
``-DMOSAIC_WAYLAND_CONTROL=OFF`` to the configure command and use the native Qt
desktop platform, without the target's session environment.
The tests use a fake authentication backend. The application uses the real PAM
backend and does not provide a development password or bypass. Native UI checks
do not require changing the host's PAM configuration and do not establish target
authentication or graphics behavior.

Target resource verification
----------------------------

On a Linux builder, inspect the production image package manifest with all
application bundles disabled. Confirm the shell-only dependency path does not
install Qt Quick/QML or Mesa. Repeat with a Widgets application and a Quick
application selected, checking that each includes its required services and
runtime. Investigate transitive dependencies and recommendations rather than
assuming that removing an explicit package removes it from the image.

On the reference device, verify boot, display, keyboard input and PAM.
Measure platform memory against the below-100 MiB normal-use and below-150 MiB
scenario limits. Include the kernel, required platform services, Qt and any
compositor, excluding product-specific applications and services. Report total
device memory separately, with consistent shared-memory and cache accounting.
Record image revision, resolution, workload, startup time and idle CPU usage.
When compositor and notification integration is available, verify critical-event
receipt-to-visible latency below one second while an application is active.

Native builds cannot verify the final package closure, Linux display startup,
embedded memory savings or notification latency.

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
product recipe provisions that account's password, and the service permits PAM's
password-checking helper. On a dev image, set the device password with
``passwd mosaic`` from the root console. The prod image mounts its root
filesystem read-only, so provision the password when building the image.
The graphical shell continues running as ``mosaic`` after unlocking.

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

- ``terminate`` (default) terminates applications when closed and waits for
  termination before starting another application.
- ``background`` retains applications when closed or switched away from, so
  selecting them again reuses their running processes.
