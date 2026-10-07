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
Recipes use standard Yocto classes for Qt/CMake builds and systemd integration.
They reference the bundle's sources and license file. CMake and BitBake own compilation,
installation, and packaging.

Applications and services explicitly declare their additional build and runtime
dependencies in the manifest. Build dependency recipe names map to ``DEPENDS``.
Runtime package names map to ``RDEPENDS``. The generator supplies the standard Qt
application dependencies rather than inferring dependencies from source code.

Each application package depends on its required service packages. Service
recipes install the supplied systemd unit file or files and enable services
declared with ``start: boot``. Systemd runs services independently of application
selection and termination.

Layer configuration supplies ``MOSAIC_APPS_COMMON`` and
``MOSAIC_APPS_DEV_ONLY`` to the existing application packagegroup. Disabled
bundles are excluded. Enabled bundles with ``include_in_prod: true`` are included
in both profiles, while the remaining enabled bundles are included only in dev.
Selecting an application also includes its required service packages.

Each application recipe generates Qt Application Manager (QAM) metadata during
installation at ``${datadir}/mosaic/apps/<id>/info.yaml`` (normally
``/usr/share/mosaic/apps/<id>/info.yaml``). The application package includes this
directory. See :doc:`applications` for the CMake contract and metadata fields.
Shell integration must configure QAM discovery of this directory and display
installed application names. Native QAM applications require Wayland support
in the distro and compositor integration in the shell.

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

Verification
------------

Verification covers an application with a service, multiple unit files,
dependency mapping, dev/prod selection, invalid manifests, repeatable generation,
and stale output removal. BitBake parsing and an image build validate the
generated recipes.
Launcher integration checks cover installed applications appearing by name and
starting on selection while their services run independently.
