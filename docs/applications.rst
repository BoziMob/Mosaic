User applications
=================

To add an application:

1. Create ``apps/<your-app>/`` with a ``mosaic-app.json`` manifest, Qt/CMake
   application code, and a license file. Use ``apps/dummy-application/`` as an
   example.
2. Set the manifest's application ID, display name, source directory, and
   executable name. Add any dependencies and optional services.
3. Add the CMake installation rules shown below, then build your chosen image
   using the commands in :doc:`building`.

Build selection uses the manifest:

- ``enabled``: enable or exclude the bundle in both profiles.
- ``include_in_prod``: also include the enabled bundle in PROD.

Selection includes the bundle's required services. Applications start when
selected from the launcher after unlock. Services run independently.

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

``app`` requires ``source_dir`` and ``executable``. The source directory contains
``CMakeLists.txt``. The executable is an installed program name, starting with
a letter or digit and containing only letters, digits, dots, underscores,
hyphens, or ``+``. Arguments are supplied separately in the optional
``arguments`` string list, which defaults to ``[]``. Empty argument strings are
allowed, while NUL characters are rejected.

Both ``app`` and each service accept optional ``build_dependencies`` and
``runtime_dependencies`` lists, defaulting to ``[]``. These contain Yocto recipe
names and runtime package names respectively. Names start with a lowercase letter
or digit and contain lowercase letters, digits, dots, hyphens, or ``+``. Entries
are plain names without version constraints or BitBake expressions and must be
available in your configured Yocto layers. The application's standard Qt Quick
dependencies are already included. Declare any additional libraries, and declare
service dependencies separately.

``services`` is an optional list, defaulting to ``[]``. Each service requires:

- ``id``, following the application ID format and unique within the bundle.
- ``source_dir``, containing exactly one of ``CMakeLists.txt`` or ``Cargo.toml``.
  Cargo services also require ``Cargo.lock`` in the same directory.
- ``unit``, a path or nonempty list of paths to systemd unit files. Unit filenames
  must be unique across bundles and contain only letters, digits, dots,
  underscores, ``@``, ``:``, ``+``, or hyphens.
- ``start``, currently accepting only ``"boot"``.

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
sets it from ``app.executable``. Install the target into
``${CMAKE_INSTALL_BINDIR}`` and required resources into
``${CMAKE_INSTALL_DATADIR}/mosaic/apps/<id>``. For example, an application with ID
``example``, ``main.cpp``, and ``resources/`` can use:

.. code-block:: cmake

   cmake_minimum_required(VERSION 3.16)
   project(example LANGUAGES CXX)
   include(GNUInstallDirs)
   find_package(Qt6 REQUIRED COMPONENTS Quick)

   set(MOSAIC_APP_EXECUTABLE "example" CACHE STRING "Installed application name")
   qt_add_executable(example_target main.cpp)
   target_link_libraries(example_target PRIVATE Qt6::Quick)
   set_target_properties(example_target PROPERTIES
       OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
   install(TARGETS example_target RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
   install(DIRECTORY resources/
       DESTINATION "${CMAKE_INSTALL_DATADIR}/mosaic/apps/example")

The installed executable must match ``app.executable`` or the build fails.

Example manifest
----------------

.. literalinclude:: ../apps/dummy-application/mosaic-app.json
   :language: json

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
