User applications
=================

Each application lives under ``apps/`` with a ``mosaic-app.json`` manifest,
Qt/CMake application code, and a license. You can optionally write services, 
systemd units, and tests  alongside the application.

Build selection uses the manifest:

- ``enabled``: enable or exclude the bundle in both profiles.
- ``include_in_prod``: also include the enabled bundle in PROD.

Selection includes the bundle's required services. Applications start when
selected from the launcher after unlock; services run independently.

Manifest fields
---------------

The parser reads ``apps/*/mosaic-app.json`` in directory order and validates all
bundles, including disabled ones. Unknown fields and duplicate JSON keys are
errors. Each error identifies the manifest and affected field.

The following top-level fields are required:

- ``schema_version`` is the integer ``1``.
- ``id`` is unique across bundles and contains lowercase letters, digits, and
  hyphens, starting with a letter or digit.
- ``name`` is a nonempty display name.
- ``version`` starts with a digit and contains letters, digits, dots, ``+``, or
  ``~``.
- ``enabled`` and ``include_in_prod`` are booleans with the selection behavior
  described above.
- ``license`` is a nonempty Yocto license identifier or expression.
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
are plain names without version constraints or BitBake expressions. Provider
availability is checked by BitBake.

``services`` is an optional list, defaulting to ``[]``. Each service requires:

- ``id``, following the application ID format and unique within the bundle.
- ``source_dir``, containing the service's ``CMakeLists.txt``.
- ``unit``, a path or nonempty list of paths to systemd unit files. Unit filenames
  must be unique across bundles and contain only letters, digits, dots,
  underscores, ``@``, ``:``, ``+``, or hyphens.
- ``start``, currently accepting only ``"boot"``.

All source, license, and unit paths are relative to the manifest's directory.
They must exist and stay within that directory after resolving symlinks. Text
fields other than arguments reject control characters. The parser checks file
presence, not CMake code, license validity, or systemd unit contents.

``profiles`` is an optional object, defaulting to ``{}``, with optional ``dev``
and ``prod`` entries. Each entry contains a required ``settings`` object holding
application-defined JSON values. The parser preserves these settings without
interpreting them.

CMake build and installation
----------------------------

Application recipes inherit ``qt6-cmake`` and use its standard configure,
compile, and install tasks. The entire bundle is fetched locally, preserving its
directory structure. The recipe uses the declared ``license`` and an MD5 checksum 
of ``license_file``.

The recipe passes ``-DMOSAIC_APP_EXECUTABLE=<app.executable>`` to CMake. Apply this
variable to the executable target's ``OUTPUT_NAME`` and install the target into
``${CMAKE_INSTALL_BINDIR}``. Install required resources through CMake into
``${CMAKE_INSTALL_DATADIR}/mosaic/apps/<id>`` so the generated package includes
them. For example, an application with ID ``example``, ``main.cpp``, and
``resources/`` can use:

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

After CMake installation, the recipe requires an executable file at
``${D}${bindir}/<app.executable>``. A missing or non-executable file fails the
build with guidance to check the naming and installation rules.

The renderer adds ``qtbase``, ``qtdeclarative``, and ``qtdeclarative-native`` to
build dependencies. Runtime dependencies include ``qtbase-plugins``,
``qtdeclarative-qmlplugins``, and ``qtwayland-plugins``. Manifest declarations
extend these lists. Required service packages use the reserved names
``mosaic-service-<app-id>-<service-id>``. Dependency lists are deduplicated and
sorted. Service-specific dependencies belong to the service recipes.

Example manifest
----------------

.. literalinclude:: ../apps/dummy-application/mosaic-app.json
   :language: json

Parser interface
----------------

``tools/app_manifest.py`` exposes ``load_manifest(path)`` for one bundle and
``load_manifests(apps_dir)`` for all bundles. They return typed Pydantic models with
optional defaults filled in, source and file paths resolved to absolute
``Path`` objects, and ``unit`` normalized to a list. Fields are accessed as
attributes, such as ``manifest.app.executable``. Each model exposes
``manifest_path`` for diagnostics. An empty application directory returns an
empty list. Invalid input raises ``ManifestError`` without writing files.

Install the development dependencies once in the build tools environment
described in :doc:`building`, then run all Python tooling tests from the
repository root:

.. code-block:: bash

   .venv-tools/bin/python -m pip install -r tools/requirements-dev.txt
   .venv-tools/bin/python -m pytest

Pytest discovers tests under ``tools/tests/``. It does not scan upstream Yocto
sources. To run only the manifest tests, append
``tools/tests/test_app_manifest.py`` to the pytest command.
