Application layer generation
============================

Application bundles become part of a Mosaic image through a generated BitBake
layer. Developers supply a manifest, application code, and any required services
under the project’s ``apps/`` without editing shared shell source or writing BitBake recipes.

Build flow
----------

``mosaic build`` runs the generator before invoking BitBake:

1. The generator parses ``apps/*/mosaic-app.json`` and validates identifiers,
   required fields, dependency declarations, source paths, licenses, and systemd
   unit files.
   It validates all manifests before writing output. Invalid input reports the
   manifest and failing field, and stops the build before BitBake runs.
2. It generates recipes and layer configuration in
   ``build/generated/meta-mosaic-apps/``. Repeated generation produces consistent
   output and removes obsolete generated files within this layer.
3. ``mosaic build`` forwards the build arguments to BitBake, which builds the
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

Cargo lockfiles are parsed locally by the manifest library. The renderer adds sorted,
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

Each application package installs ``/usr/share/mosaic/apps/<id>/info.json``.
The launcher reads this file to discover the application and its launch command.

Validate and generate locally
-----------------------------

With stable Rust installed, run these commands from the Mosaic checkout,
substituting your project directory:

.. code-block:: bash

   cargo run --locked -p mosaic-cli -- validate --apps-dir /path/to/project/apps
   cargo run --locked -p mosaic-cli -- layer generate --apps-dir /path/to/project/apps --output build/generated/meta-mosaic-apps

The checkout has no bundled applications. Without ``--apps-dir``, these
commands use the checkout's ``apps/`` directory if present, or an empty
bundle list otherwise. Use a dedicated
output directory for generation. Each successful generation replaces that
directory in full, including any files placed there manually.
For a CLI running outside the checkout,
set ``MOSAIC_ROOT`` to the Mosaic checkout or pass ``--rust-clients-dir`` to
``layer generate`` to locate the Rust notification client used by Cargo recipes.

The ``mosaic-manifest`` crate loads and validates bundles, normalizes unit
declarations, and reads service lockfiles. The ``mosaic-yocto`` crate generates
the layer from the validated manifests. The ``mosaic`` CLI exposes both
operations and returns a nonzero exit status on error.

Verification
------------

Run the host workspace checks from the repository root:

.. code-block:: bash

   cargo fmt --all --check
   cargo clippy --locked --workspace --all-targets -- -D warnings
   cargo test --locked --workspace

Tests cover manifest validation, recipe rendering, generated layer replacement
and CLI build argument forwarding. With CMake, a native C compiler, and Python 3
installed, run the native recipe installation checks separately:

.. code-block:: bash

   cargo test --locked -p mosaic-yocto --test native_install -- --ignored

Yocto builds and target checks verify
cross-compilation, packaging, crate fetching and service startup.

Bundle manifest generation
--------------------------

Use the CLI to infer a version 2 manifest from conventional bundle sources.
Supply metadata that cannot be detected from source files, including the
license when no SPDX identifier is present.

.. code-block:: bash

   mosaic manifest generate --bundle apps/example --metadata metadata.json
   mosaic manifest generate --bundle apps/example --regenerate
   mosaic schema manifest-v2

The metadata file is a JSON object containing explicit manifest fields.
Regeneration retains existing settings and refreshes detected source fields.
The command validates the result before replacing the manifest. Generation
never creates systemd units. Studio uses the same inference and validation
libraries.

For project builds, only eligible selected bundles and their referenced
services are included. The generator rejects selected drafts and references
to disabled or production-ineligible owners. Python service recipes inherit
``python_setuptools_build_meta``.
