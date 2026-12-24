User applications
=================

To add an application:

1. Create ``apps/<your-app>/`` with a ``mosaic-app.json`` manifest, Qt/CMake
   application code, and a license file in your project. The Hello World project
   template provides a starting point.
2. Set the manifest's application ID, display name, source directory, executable
   name and UI toolkit. Add any dependencies and optional services.
3. Add the CMake installation rules shown below, then build your chosen image
   using the commands in :doc:`building`.

Build selection uses the manifest:

- ``enabled``: enable or exclude the bundle in both profiles.
- ``include_in_prod``: also include the enabled bundle in PROD.

Selection includes the bundle's required services. Services run independently.
See :doc:`notifications` to post alerts from an application service.

Application lifecycle
---------------------

After unlocking, tap an application or select it and press **Enter**.
Use **Close** in the top bar or **Super+Home** to return to the launcher.
Choose **Log out** or press **Super+L** to lock the session. If the active
app crashes, you can reopen it from the launcher.

Each app has at most one running instance. Set ``MOSAIC_APP_LIFECYCLE`` at
:doc:`build time <building>` to control what happens when you return to the
launcher, switch apps or log out.
The default (``terminate``) stops the active app first. With ``background``,
apps keep running even after logout. Reopening an app reuses its process
and windows. Press **Delete** in the launcher to stop the selected app in
either mode.

Each application starts in its own process group. Keep application helpers in
that group so Mosaic can stop them with the application. Use a systemd service
for work that must continue after the application closes.

UI toolkit and display compatibility
------------------------------------

Mosaic's shell uses Qt Widgets. Application bundles may use Qt Widgets or
Qt Quick, selected by the required ``app.ui_toolkit`` field. This controls build
and runtime dependencies, not application launch or display ownership.

Applications use standard Qt Wayland windows and inherit the display environment
from the shell. Primary windows fill the area below the top bar. Size layouts
to the window dimensions. For example, a 480 × 272 display leaves 480 × 236
pixels for the application. Weston keeps dialogs and popups with their
application and controls visibility and keyboard focus. Apps do not
need to implement Mosaic's private control protocol.

Applications must work without a GPU. For Qt Quick, use
``QT_QUICK_BACKEND=software`` and avoid shader and particle effects. Widgets
applications must also avoid GPU-dependent components such as ``QOpenGLWidget``.
Test scrolling, animation, scaling and responsiveness on the intended device.
See `Qt's software renderer limitations
<https://doc.qt.io/qt-6.11/qtquick-visualcanvas-adaptations-software.html>`_.

Manifest fields
---------------

All manifests must be valid, including disabled bundles. Unknown fields and
duplicate JSON keys are errors. Errors identify the manifest and affected field.

The following top-level fields are required:

- ``schema_version`` is the integer ``1``.
- ``id`` is unique across bundles and contains lowercase letters, digits, and
  hyphens, starting with a letter or digit.
- ``name`` is a nonempty display name.
- ``version`` starts with a digit and contains letters, digits, dots, ``+``, or
  ``~``.
- ``enabled`` and ``include_in_prod`` are booleans with the selection behavior
  described above.
- ``license`` is a nonempty Yocto license identifier or expression, without
  quotes, backslashes, or dollar signs.
- ``license_file`` points to the bundle's license file.
- ``app`` describes the application build and executable.

``app`` requires ``source_dir``, ``executable``, and ``ui_toolkit``.
``ui_toolkit`` accepts exactly ``"widgets"`` or ``"quick"``, with no default.
Missing or invalid values are errors, including in disabled bundles. The source
directory contains ``CMakeLists.txt``. The executable is an installed program
name, starting with a letter or digit and containing only letters, digits, dots, underscores,
hyphens, or ``+``. Arguments are supplied separately in the optional
``arguments`` string list, which defaults to ``[]``. Empty argument strings are
allowed, while NUL characters are rejected.

Both ``app`` and each service accept optional ``build_dependencies`` and
``runtime_dependencies`` lists, defaulting to ``[]``. These contain Yocto recipe
names and runtime package names respectively. Names start with a lowercase letter
or digit and contain lowercase letters, digits, dots, hyphens, or ``+``. Entries
are plain names without version constraints or BitBake expressions and must be
available in your configured Yocto layers. The toolkit's standard dependencies
are included:

.. list-table:: Automatic application dependencies
   :header-rows: 1

   * - ``ui_toolkit``
     - Build recipes
     - Explicit runtime packages
   * - ``widgets``
     - ``qtbase``
     - ``qtbase-plugins``
   * - ``quick``
     - ``qtbase``, ``qtdeclarative``, ``qtdeclarative-native``
     - ``qtbase-plugins``, ``qtdeclarative-qmlplugins``

Yocto also resolves linked-library dependencies and upstream package
recommendations. These are aggregate Qt packages, not individual plugin
selections. Additional dependencies extend this baseline and are deduplicated.
Declare service dependencies separately. Display-platform dependencies belong
to the product session.

``services`` is an optional list, defaulting to ``[]``. Each service requires:

- ``id``, following the application ID format and unique within the bundle.
- ``source_dir``, containing exactly one of ``CMakeLists.txt`` or ``Cargo.toml``.
  Cargo services also require ``Cargo.lock`` in the same directory.
- ``unit``, a path or nonempty list of paths to systemd unit files. Unit filenames
  must be unique across bundles and contain only letters, digits, dots,
  underscores, ``@``, ``:``, ``+``, or hyphens.
- ``start``, currently accepting only ``"boot"``.

Services may set ``qt: true`` to use Qt's CMake cross-compilation setup. It
defaults to ``false`` and is only supported for CMake services. Declare the
required target Qt recipes, such as ``qtbase``, in ``build_dependencies``.

Services may set ``"notifications": true`` to post :doc:`notifications`.
It defaults to ``false``. Opted-in services require at least one ``.service``
unit. Leave ``User=`` and ``DynamicUser=`` unset in those units so Mosaic
can provision the service account.

All source, license, and unit paths are relative to the manifest's directory.
They must exist and stay within that directory after resolving symlinks, as must
service build files and lockfiles. Use ASCII letters, digits, underscores, dots,
slashes, ``+``, or hyphens in bundle, source, and license paths. Unit paths also
allow ``@`` and ``:``. Text fields other than arguments reject control characters.

``profiles`` is an optional object, defaulting to ``{}``, with optional ``dev``
and ``prod`` entries. Each entry contains a required ``settings`` object holding
application-defined JSON values.

CMake build and installation
----------------------------

Use ``MOSAIC_APP_EXECUTABLE`` as the executable target's ``OUTPUT_NAME``. Mosaic
sets it from ``app.executable`` and supplies ``MOSAIC_APP_ID`` from the manifest's
top-level ``id``. Install the target into
``${CMAKE_INSTALL_BINDIR}`` and required resources into
``${CMAKE_INSTALL_DATADIR}/mosaic/apps/<id>``. For example, an application with ID
``example`` and an ``app/`` source directory containing ``main.cpp`` and
``resources/`` can use:

.. code-block:: cmake

   cmake_minimum_required(VERSION 3.19)
   project(example LANGUAGES CXX)
   include(GNUInstallDirs)
   find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
   qt_standard_project_setup(REQUIRES 6.5)

   set(MOSAIC_APP_EXECUTABLE "example" CACHE STRING "Installed application name")
   if(NOT DEFINED MOSAIC_APP_ID)
       set(manifest "${CMAKE_CURRENT_SOURCE_DIR}/../mosaic-app.json")
       set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${manifest}")
       file(READ "${manifest}" manifest_contents)
       string(JSON MOSAIC_APP_ID GET "${manifest_contents}" id)
   endif()

   qt_add_executable(example_target main.cpp)
   target_link_libraries(example_target PRIVATE Qt6::Widgets)
   target_compile_definitions(example_target PRIVATE MOSAIC_APP_ID="${MOSAIC_APP_ID}")
   set_target_properties(example_target PROPERTIES
       OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
   install(TARGETS example_target RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
   install(DIRECTORY resources/
       DESTINATION "${CMAKE_INSTALL_DATADIR}/mosaic/apps/${MOSAIC_APP_ID}")

The fallback reads the same manifest for native builds and requires CMake 3.19.
Set Qt's identity after creating the application:

.. code-block:: cpp

   QApplication app(argc, argv);
   QGuiApplication::setDesktopFileName(QStringLiteral(MOSAIC_APP_ID));

This example uses ``ui_toolkit: "widgets"`` and shows a widget.
For ``ui_toolkit: "quick"``, replace the Qt
discovery and executable setup above with:

.. code-block:: cmake

   find_package(Qt6 6.5 REQUIRED COMPONENTS Quick)
   qt_standard_project_setup(REQUIRES 6.5)
   qt_add_executable(example_target main.cpp)
   qt_add_qml_module(example_target
       URI Example
       QML_FILES Main.qml)
   target_link_libraries(example_target PRIVATE Qt6::Quick)

Keep the same identity definition, output-name and installation rules. The Quick entry point creates
a ``QGuiApplication`` and ``QQmlApplicationEngine``, then loads ``Example.Main``
with ``engine.loadFromModule("Example", "Main")``. Declare additional Qt modules
in CMake when used.

The installed executable must match ``app.executable`` or the build fails.

Example manifest
----------------

.. literalinclude:: ../crates/mosaic-project/templates/hello-world/mosaic-app.json
   :language: json

Create a project with ``mosaic project new <directory> --hello-world`` to
copy this bundle into your project.

Adding services
---------------

Add each service to the manifest's ``services`` list. Provide a CMake or Cargo
project and systemd units with ``ExecStart`` paths matching the installed
executables. Include an appropriate ``[Install]`` section so systemd can start
the service at boot. Mosaic installs and enables the declared units for you.

CMake service example
~~~~~~~~~~~~~~~~~~~~~

Inside an existing application bundle, add:

.. code-block:: text

   services/collector/
     CMakeLists.txt
     main.c
     collector.service

Add this entry to the manifest's ``services`` array:

.. code-block:: json

   {
     "id": "collector",
     "source_dir": "services/collector",
     "unit": "services/collector/collector.service",
     "start": "boot",
     "build_dependencies": ["zlib"],
     "runtime_dependencies": []
   }

``CMakeLists.txt`` owns executable naming and installation:

.. code-block:: cmake

   cmake_minimum_required(VERSION 3.16)
   project(collector LANGUAGES C)
   include(GNUInstallDirs)
   find_package(ZLIB REQUIRED)
   add_executable(collector main.c)
   target_link_libraries(collector PRIVATE ZLIB::ZLIB)
   install(TARGETS collector RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

For a minimal ``main.c`` that prints the linked library version:

.. code-block:: c

   #include <stdio.h>
   #include <zlib.h>
   int main(void) { puts(zlibVersion()); return 0; }

Use this ``collector.service`` for the one-shot example:

.. code-block:: ini

   [Unit]
   Description=Collector example

   [Service]
   Type=oneshot
   ExecStart=/usr/bin/collector

   [Install]
   WantedBy=multi-user.target

Qt CMake services
~~~~~~~~~~~~~~~~~

For a service that calls ``find_package(Qt6 ...)``, set ``"qt": true`` in its
manifest entry and declare its Qt build dependencies. For example:

.. code-block:: json

   {
     "id": "telemetry",
     "source_dir": "services/telemetry",
     "unit": "services/telemetry/systemd/example-application-telemetry.service",
     "start": "boot",
     "qt": true,
     "build_dependencies": ["qtbase"]
   }

The generated recipe inherits ``qt6-cmake``, which adds ``qtbase-native`` and
sets ``QT_HOST_PATH`` to the recipe's native sysroot. These host tools are
required when cross-compiling against Qt. Ordinary CMake and Cargo services
retain their existing build classes.

Rust service example
~~~~~~~~~~~~~~~~~~~~

A standalone Cargo package can use this layout:

.. code-block:: text

   services/reporter/
     Cargo.toml
     Cargo.lock
     src/main.rs
     reporter.service

Add this manifest entry:

.. code-block:: json

   {
     "id": "reporter",
     "source_dir": "services/reporter",
     "unit": "services/reporter/reporter.service",
     "start": "boot",
     "build_dependencies": [],
     "runtime_dependencies": []
   }

``Cargo.toml`` defines the executable through Cargo's normal naming rules:

.. code-block:: toml

   [package]
   name = "reporter"
   version = "0.1.0"
   edition = "2021"

Use ``fn main() { println!("Reporter ready"); }`` in ``src/main.rs``. Generate
and commit ``Cargo.lock`` by running ``cargo generate-lockfile --offline`` in
``services/reporter``. Copy the unit example above to ``reporter.service``,
changing its description and ``ExecStart`` to ``/usr/bin/reporter``. Rust
executables are installed into ``/usr/bin`` in the standard image configuration.

``source_dir`` may also identify a Cargo workspace root containing its lockfile.
Builds use Cargo's default package, target, and feature selection. Keep workspace
members and path dependencies inside the application bundle, including dependencies
outside ``source_dir``.

Declare Rust crate dependencies in ``Cargo.toml`` and update ``Cargo.lock`` with
Cargo before building. Native library recipe dependencies belong in the service's
``build_dependencies`` and additional runtime packages in ``runtime_dependencies``.
For example, a crate using system OpenSSL needs ``openssl`` in
``build_dependencies``.

Use crates.io dependencies or bundled path dependencies. Git dependencies and
alternative registries are not supported. Keep ``Cargo.lock`` committed and up
to date, including the checksums Cargo records for registry dependencies.

See :doc:`app-generation` for how Mosaic generates recipes and packages bundles.

Sharing service data
--------------------

Choose a data interface that fits the application best. For example, a service
can atomically replace a JSON snapshot in its runtime directory. The application
can reopen the path for each update and read the complete snapshot. The service
continues collecting data while the application is closed.

Use :doc:`notifications` for operator alerts.

Bundle manifest version 2
-------------------------

Version 2 also supports service-only bundles and incomplete drafts. Omit
``app`` for a service-only bundle and supply at least one entry in
``services``. An empty bundle must set ``draft: true``. Selected drafts
cannot be built. Existing version 1 manifests remain supported.

A bundle can reference an independently owned service with
``"service_refs": [{"bundle": "telemetry", "service": "collector"}]``.
The owning bundle must be enabled and, for production builds, included in
production. Referenced services are packaged once even when several bundles
use them. Removing a referenced service requires updating its consumers.

Version 2 services may specify ``build_system`` as ``cmake``, ``cargo``
or ``python``. The declaration must match the source files. Python services
require a setuptools-compatible ``pyproject.toml``. Supply systemd unit
files for every service.
