Portable Mosaic projects
========================

A project contains product configuration and its own application bundles and
Yocto layers. Keep it outside the Mosaic installation and share it through
Git. The project pins the exact Mosaic release in ``mosaic_version``. Opening
with a different release fails until you use the matching installation or
explicitly upgrade a supported project.

Create and validate
-------------------

Build the CLI from the Mosaic checkout with stable Rust.

.. code-block:: bash

   cargo build --locked -p mosaic-cli
   export PATH="$PWD/target/debug:$PATH"

Create projects outside the checkout. The destination must be new or empty,
and its parent must exist. The following commands use a temporary directory.

.. code-block:: bash

   cd "$(mktemp -d)"
   mosaic project new kitchen --name "Kitchen Display" --hello-world
   mosaic project new empty
   mosaic project validate kitchen
   mosaic project validate empty --profile prod

The Hello World option copies the example bundle into the project. Without it,
the project starts without bundles. Validation prints JSON describing the
effective project, profile, targets and selected bundle IDs. Errors produce a
nonzero exit status. Creation and validation require no Docker or Yocto build.

The project root includes a ``.gitignore`` for local ``.mosaic/`` state and
``build/artifacts/`` exports. To share a project, initialize a repository and
commit its files. A local clone can then be validated with the same release.

.. code-block:: bash

   git -C kitchen init
   git -C kitchen add .
   git -C kitchen commit -m "Add kitchen project"
   git clone kitchen kitchen-clone
   mosaic project validate kitchen-clone

Configuration
-------------

The root file is ``mosaic-project.json``. A new project defaults to version
``0.1.0``, target ``qemu``, no custom layers and the installed release pin.
A sample project file follows.

.. code-block:: json

   {
     "schema_version": 1,
     "name": "Kitchen Display",
     "version": "0.1.0",
     "mosaic_version": "0.1.0",
     "organization": "Example",
     "targets": ["qemu"],
     "layers": []
   }

``organization``, ``description``, ``author`` and ``license`` are optional metadata.
The project version starts with a digit and may contain ASCII letters,
digits, dots, plus signs, tildes and hyphens.
The optional ``bundles`` list selects the IDs declared in bundle manifests.
Omit it to select all enabled bundles, or use an empty list
to select none. Bundles live under ``apps/<bundle>/mosaic-app.json``. See
:doc:`applications` for the v1 manifest and source integration contract.

Use ``--profile dev`` (the default) or ``--profile prod``. Disabled bundles
are always excluded. Production additionally requires ``include_in_prod``.
Target selection is independent of bundle selection. Repeat ``--target`` to
select a subset of the configured targets. For example, the following command
selects QEMU.

.. code-block:: bash

   mosaic project validate kitchen --profile dev --target qemu

Built-in targets have development and production multiconfigs in the
framework. Examples include ``qemu``, ``raspberrypi4`` and
``stm32mp135f-dk``. See :doc:`building` for checkout build commands.

Custom layers are project-relative directories containing ``conf/layer.conf``.
Register a custom target in a layer using
``conf/machine/<target>.conf`` or ``conf/multiconfig/<target>.conf``.
Project paths must remain inside the project, including after resolving symlinks.

Variants
--------

Place named variants in ``variants/<name>.json``. Each requires
``schema_version`` 1 and can override the name, version, optional metadata,
targets, layers and bundles. Lists replace the entire base list. Variants
leave the release pin unchanged. Names start with a lowercase ASCII letter or
digit and may also contain hyphens and underscores. Omitted fields retain
their base values. Use ``null`` to clear optional metadata or reset
``bundles`` to all enabled bundles. Required fields cannot be null.
Save this example as ``kitchen/variants/preview.json``.

.. code-block:: json

   {
     "schema_version": 1,
     "name": "Kitchen Preview",
     "bundles": ["hello-application"]
   }

.. code-block:: bash

   mosaic project validate kitchen --variant preview --profile prod

Schemas and upgrades
--------------------

These commands print the independently versioned Draft 2020-12 schemas to
standard output.

.. code-block:: bash

   mosaic schema project > project.schema.json
   mosaic schema variant > variant.schema.json
   mosaic schema manifest > manifest.schema.json

Schemas describe JSON structure. Use project validation as well to check
release compatibility, filesystem paths, bundle references and contents.
Unknown fields are rejected in v1 project, variant and manifest objects.
Manifest profile settings remain application-defined JSON objects. Manifest
validation also checks build files, license files, unit files and duplicate IDs.
Each v1 bundle requires an application. Optional services belong to that
bundle. Empty or service-only bundles require a future manifest format.
Add new fields only when the corresponding schema version supports them.

Run the following command to upgrade explicitly.

.. code-block:: bash

   mosaic project upgrade kitchen

The supported migration is schema 1 with release pin ``0.1.0-rc.1`` to
``0.1.0``. This is a compatibility path for that pin. A project already
using the current release is validated without rewriting it. Unsupported
pins require the matching Mosaic installation. Upgrade validates the project
and variants before replacing the project file.

Builds
------

The existing :doc:`building` instructions build from the Mosaic checkout.
Independent project Docker builds and artifact export are not yet available.
The project commands provide creation, validation and schema inspection.
