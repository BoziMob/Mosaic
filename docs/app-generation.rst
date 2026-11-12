Application layer generation
============================

Application bundles become part of a Mosaic image through a generated BitBake
layer. Developers supply a manifest, application code, and any required services
under ``apps/`` without editing shared shell source or writing BitBake recipes.

Build flow
----------

``mosaic-build`` runs the generator before invoking BitBake:

1. The generator parses ``apps/*/mosaic-app.json`` and validates identifiers,
   required fields, dependency declarations, source paths, licenses, and systemd
   unit files.
   It validates all manifests before writing output. Invalid input reports the
   manifest and failing field, and stops the build before BitBake runs.
2. It generates recipes and layer configuration in
   ``build/generated/meta-mosaic-apps/``. Repeated generation produces consistent
   output and removes obsolete generated files within this layer.
3. ``mosaic-build`` forwards the build arguments to BitBake, which builds the
   selected applications, services, dependencies, and image in dependency order.

Recipe and image integration
----------------------------

The generator creates one recipe per application and one per bundled service.
Application recipes inherit ``qt6-cmake``. Service recipes inherit ``cmake``
or ``cargo`` according to the files in ``source_dir``, together with ``pkgconfig``
and ``systemd``. CMake services with ``qt: true`` inherit ``qt6-cmake`` instead of
``cmake`` to provide Qt's host tools and cross-compilation configuration. Each recipe fetches
the complete local bundle, sets ``S`` to its component's source directory, and
uses the bundle's version, license, and license-file checksum. The inherited
classes own compilation and installation, and BitBake owns packaging.

Cargo lockfiles are parsed locally with ``tomllib``. The renderer adds sorted,
deduplicated crates.io URLs and named SHA-256 checksums to the recipe. Parsing and
rendering invoke neither Cargo nor the network. Yocto fetches the crates, and
Cargo retains its standard frozen build and executable installation tasks.

Manifest build and runtime dependencies extend ``DEPENDS`` and ``RDEPENDS:${PN}``,
with duplicate names removed and lists sorted. ``app.ui_toolkit`` selects the
automatic Qt dependencies listed in :doc:`applications`. Widgets applications
do not automatically depend on Qt Quick. Services declare target Qt dependencies
explicitly; ``qt: true`` supplies ``qtbase-native`` through ``qt6-cmake``.
Display-platform packages are supplied by the product session.
Linked libraries and upstream package recommendations also contribute to the
final image.

Each application package depends on its required service packages, named
``mosaic-service-<app-id>-<service-id>``. Service recipes append installation of
the declared units into ``${systemd_system_unitdir}``, preserving contents and
filenames with mode ``0644``. They include the units in the package and set
``SYSTEMD_SERVICE:${PN}`` and ``SYSTEMD_AUTO_ENABLE:${PN}`` to enable them.
Systemd runs services independently of application selection and termination.

Layer configuration supplies ``MOSAIC_APPS_COMMON`` and
``MOSAIC_APPS_DEV_ONLY`` to the existing application packagegroup. Disabled
bundles are excluded. Enabled bundles with ``include_in_prod: true`` are included
in both profiles, while the remaining enabled bundles are included only in dev.
Selecting an application also includes its required service packages.

Each application recipe generates JSON metadata during installation at
``${datadir}/mosaic/apps/<id>/info.json`` (normally
``/usr/share/mosaic/apps/<id>/info.json``). It contains the application ID,
display name, version, absolute executable path, and argument list. This is the
only generated application metadata file; no YAML copy is installed. The
application package includes this directory. See :doc:`applications` for the
application authoring contract. Multi-process display integration requires a
compositor, its client platform plugins, and a launcher that discovers the
installed application metadata.

Tool files
----------

The tool uses Pydantic for manifest validation and Python's standard library for
file handling. It consists of three files under ``tools/``:

``generate_app_layer.py``
    Accepts ``--apps-dir`` and ``--output``, coordinates parsing and generation,
    and reports errors with a nonzero exit status.

``app_manifest.py``
    Reads and validates manifests, returning validated application and service
    data without writing generated files.

``app_layer.py``
    Generates recipes and layer configuration from the
    validated data, and removes obsolete output.

Parser and renderer interfaces
------------------------------

``load_manifest(path)`` and ``load_manifests(apps_dir)`` return Pydantic models
with defaults filled in, paths resolved to absolute ``Path`` objects, and units
normalized to lists. Invalid input raises ``ManifestError`` with the manifest
path and affected field. All bundles are validated before selection.

Service models expose derived ``build_system`` and ``crates`` properties. Crate
records contain ``name``, ``version``, and ``checksum``. These properties are not
manifest JSON fields.

``render_application_files(manifest)`` and
``render_service_files(manifest, service)`` return lists of layer-relative
``(Path, str)`` pairs without writing files. Unsupported recipe literals raise
``ValueError`` identifying the field.

Verification
------------

Install the development dependencies in the environment described in
:doc:`building`, then run the tooling tests from the repository root:

.. code-block:: bash

   .venv-tools/bin/python -m pip install -r tools/requirements-dev.txt
   .venv-tools/bin/python -m pytest

Tests live under ``tools/tests/``. They cover manifest validation, recipe
rendering, native installation, and generated layer replacement. Yocto builds
and target checks are needed to verify cross-compilation, packaging, crate
fetching, and service startup.
