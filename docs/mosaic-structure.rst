Mosaic project structure
========================

Mosaic is a Yocto-based embedded Linux project for industrial devices.
It builds a bootable image with a Qt 6 Widgets shell, a Weston compositor
and the applications and services selected for the product.

Repository layout
-----------------

.. code-block:: text

   Mosaic/
   ├── apps/                    Application bundles and their services
   ├── compositor/              Weston module, Wayland protocol and tests
   ├── crates/                  Projects, manifests, Docker builds and Yocto generation
   ├── docs/                    Sphinx documentation and diagrams
   ├── shell/                   Qt shell, notification clients and tests
   ├── studio/                  Mosaic Studio desktop application
   ├── tools/mosaic-cli/        Mosaic command-line interface and tests
   ├── yocto/
   │   ├── ci/                  Automated build configuration
   │   ├── layers/
   │   │   ├── meta-mosaic/     Reusable shell and Weston module recipes
   │   │   └── meta-mosaic-product/
   │   │                        Product images, profiles and machine settings
   │   └── sources/             Pinned upstream sources and layers
   ├── .github/workflows/       Build, test and documentation workflows
   ├── Dockerfile               Linux builder image
   ├── compose.yml              Containerised build environment
   ├── compose.project.yml      Independent project builder
   ├── setup-build-env          Native build environment setup
   ├── Cargo.toml               Host Rust workspace
   ├── Cargo.lock               Locked host Rust dependencies
   ├── README.md                Project introduction
   └── LICENSE                  Project licence

From source to device
---------------------

The Yocto build combines upstream Linux, board support and Qt layers
with Mosaic's own recipes. The product layer selects the target machine,
build profile and graphical session. Keep device-specific choices here
so the same shell can run on all targets.

Each bundle in ``apps/`` declares its executable, dependencies and optional
services in ``mosaic-app.json``. Before invoking BitBake, ``mosaic build``
validates the manifests and generates recipes in
``build/generated/meta-mosaic-apps/``. BitBake builds the selected packages
and assembles the image. Change the manifests or product layer to customise
the image. The ``build/`` directory contains generated files.

See :doc:`building` to build and run an image, :doc:`applications` to add
a bundle and :doc:`app-generation` for the generated layer.

Runtime architecture
--------------------

At boot, systemd starts Weston (Mosaics chosen wayland compositor) and the 
locked Mosaic shell. The shell reads ``/usr/share/mosaic/apps/<id>/info.json``
for each installed application to populate the launcher. After login, 
selecting an entry starts the application in a separate process.

The shell manages the application processes. Weston controls the window placement,
visibility and keyboard focus. Both the shell and applications use Wayland.
The shell also uses a custom, private protocol to tell the Mosaic module in Weston
which application to display and when to lock the session.

Systemd manages background services independently of the launcher.
A service can continue collecting data and posting alerts over the system
D-Bus while its application is closed.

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
