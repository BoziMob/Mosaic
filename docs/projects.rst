Portable Mosaic projects
========================

A project contains product configuration and its own application bundles and
Yocto layers. Keep it outside the Mosaic installation and share it through
Git. The project pins the exact Mosaic release in ``mosaic_version`` so
collaborators can build with the same framework and default builder. Use the
matching installation or explicitly upgrade the project when moving to a new
release.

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
:doc:`applications` for the manifest and source integration contract.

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

In Studio, project settings edit the metadata and hardware lists. Create a
local layer to register its directory automatically, then add a target by
selecting that layer and supplying the Yocto machine name. Studio writes a
multiconfig that selects the supplied machine. Edit the generated configuration
in the layer for advanced hardware settings.

Mosaic supplies ``meta-openembedded`` under ``yocto/sources/``. The default
configuration already enables ``meta-oe`` and ``meta-python``. For optional
layers such as ``meta-perl``, the project records the bundled source,
subdirectory and variant scope in ``mosaic-project.json``. Each build host
resolves that selection against its own installation of the pinned framework.
Projects with independent Git pins for this repository must remove those
entries and add the layers again. There is no automatic migration.

External managed layers record the repository, tracked branch, pinned commit, layer
subdirectories and variant scope in ``mosaic-project.json``. Commit this file to
share the chosen revisions. The Studio and command-line build paths restore
missing pins under the ignored ``.mosaic/`` directory before running Yocto. They
reuse clean pinned checkouts when available. A project-wide layer applies to all
variants, including variants that override their custom layer paths.

For a third-party BSP, check out the layer inside the project, for example
at ``layers/meta-vendor``. A Git submodule lets the project record the layer's
exact commit. Initialize the submodule before opening or building the project.
In **Project Settings**, add the layer directory under **Custom layers** and
add its machine name under **Targets** if the layer provides a matching
``conf/machine/<target>.conf``. Register any required layers that the
framework does not already provide. Keep product-specific overrides in a
project-owned layer. Studio uses the checked-out directories on disk.

Bundles and recovery
~~~~~~~~~~~~~~~~~~~~

Studio can create an application bundle using Qt Widgets or Qt Quick, adopt an
existing CMake bundle under ``apps/``, or create an incomplete draft. Add a
Rust, C++, Qt Core or Python service with a supplied systemd unit. A service
can live in its own bundle. Shared services remain in their owning bundle and
consumers refer to the owning bundle and service IDs. A build cannot select
an incomplete draft.

The bundle manifest controls inclusion for the whole bundle. Excluding it
keeps its files available for editing. Rename updates project and variant
selections and shared service references. Managed operations can be undone and
redone. Removed content is kept under the project’s local ``.mosaic/trash/``
until explicitly discarded. Changes made outside Studio can prevent undo from
overwriting a file. Save validates the draft and preserves the previous file
when validation fails or the file changed externally.

.. _git-bundles:

Import bundles from Git
-----------------------

Import a compatible application or service bundle from a Git repository on
the Mosaic host. The selected directory, at the repository root or nested
inside it, must contain a tracked ``mosaic-app.json``, the license and every
source file referenced by the manifest. See :doc:`applications` for the bundle
contract. Mosaic detects one manifest automatically. If the revision contains
several manifests, supply the repository-relative bundle directory with
``--path``. Use ``--path .`` to select the repository root explicitly.

The import copies tracked regular files and preserves executable bits. Mosaic
rejects symlinks, submodules and Git LFS pointers in the selected bundle. Put
all source and resources needed by the bundle inside that directory.

Pass a branch, tag, ``HEAD`` or full commit ID as the revision. For a SHA-256
repository, pass the full commit ID. Mosaic resolves the revision to an exact
commit and copies the bundle into ``apps/<id>``, using the ID from the manifest.
The resolved commit, repository and bundle path are recorded
in ``apps/<id>/mosaic-git.json``. The command reports the commit as part of its
progress output. Validation and local or remote builds use the imported files
directly. Later changes to the upstream branch take effect when you update the
bundle explicitly.

.. code-block:: bash

   mosaic bundle import kitchen https://git.example.org/team/sensor-panel.git \
     --revision v1.2.0 --path packages/sensor-panel
   mosaic bundle update kitchen sensor-panel --revision v1.3.0

The update uses the recorded repository and directory. Pass ``--path`` on the
update if the bundle moved within the repository. The manifest must still
declare the same bundle ID. Mosaic refuses an update when the imported files or
their provenance have changed or when local files have been added. Preserve
those changes before restoring the original snapshot and retrying. To carry
changes into the next snapshot, commit them to the source repository and update
to that revision. Press **Ctrl+C** to cancel a transfer.

Commit the complete ``apps/<id>`` directory, including ``mosaic-git.json``, in
the product repository so collaborators can validate and build a clean clone
with the matching Mosaic release. If ignore rules match files that were tracked
upstream, explicitly stage those imported files with ``git add -f -- apps/<id>``
from the project root. Configure the product checkout to preserve the imported
file bytes and executable bits for reproducible builds and updates. Product
Git attributes, including imported ``.gitattributes``, filters and line-ending
conversion can transform files when staging or checking out the snapshot and
count as local edits.
Fetch access to the upstream repository is required for explicit imports and
updates. Use a shared repository URL if your collaborators will update the bundle
themselves. The usual :doc:`remote-builds` synchronization rules apply to imported
files.

The Git executable on the Mosaic host does the fetching. Use an HTTPS URL with
a configured Git credential helper, an SSH URL with host configuration and an
agent, or a local Git path or ``file://`` URL. Set up access in Git first because
imports run without terminal prompts. Keep credentials out of the URL because
Mosaic records it in the project files. Review imported source files, build
scripts and service units before building or running the application. Mosaic
copies files from the selected commit without running their code during import.
Builds can execute code supplied by the bundle, including on a remote build
server.

See :ref:`studio-git-bundles` for the Studio workflow.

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
   mosaic schema manifest > manifest-v1.schema.json
   mosaic schema manifest-v2 > manifest-v2.schema.json

Schemas describe JSON structure. Use project validation as well to check
release compatibility, filesystem paths, bundle references and contents.
Unknown fields are rejected in project, variant and manifest objects.
Manifest profile settings remain application-defined JSON objects. Manifest
validation also checks build files, license files, unit files and duplicate IDs.
Each v1 bundle requires an application. The v2 manifest also supports
service-only bundles, explicit incomplete drafts and shared service references.
Add new fields only when the corresponding schema version supports them.

In Studio, open the project from Welcome and choose **Upgrade Project…**
when offered. Review the versions and confirm **Upgrade and Open**. From
the CLI, run the following command.

.. code-block:: bash

   mosaic project upgrade kitchen

Schema 1 projects can upgrade from an older release in the same major
series after project and variant validation. A successful upgrade updates
``mosaic_version`` in ``mosaic-project.json``. Projects already using the
current release are validated without rewriting their pins. Install the
matching Mosaic release to open a project with a newer or unsupported pin.

Mosaic keeps its release version in the root Cargo workspace manifest.
Studio, the CLI, and the default builder tag use that release. The standard
build setup also passes the CLI version through to the Yocto distro.

Build a project with Docker
---------------------------

Use a local Docker engine with Compose and enough space in its Linux storage
for Yocto. Run the CLI as an ordinary user. The preflight checks for at
least 10 GiB free on the project filesystem and in Docker build storage.
A complete image can require considerably more space. On macOS, share both
the framework and project directories with
Docker Desktop and use case-sensitive storage. See :doc:`building` for the
separate checkout workflow and platform notes.

Prepare a source installation once, from the matching Mosaic checkout.
This downloads the pinned layers. The container uses the prepared installation
read-only and runs the Linux CLI included in the builder image.

.. code-block:: bash

   git submodule update --init --recursive
   export MOSAIC_ROOT="$PWD"

From the parent of the example project, build the QEMU development image.
Use ``--source`` to create the builder from the installation's Dockerfile.
This works without access to a published builder. The optional positive
``--jobs`` value sets both BitBake's task limit and the parallel Make limit
for the entire invocation.

.. code-block:: bash

   mosaic project build kitchen --source --target qemu --jobs 4
   ls kitchen/build/artifacts/base/qemu/dev/

To use a published builder, omit ``--source``. The default image reference is
``ghcr.io/bozimob/mosaic-builder`` with the installed Mosaic version as its tag.
Use ``--image`` to specify a
trusted alternative for the matching release. The registry must contain the image
for the requested platform. If the pull fails, check registry access or use
``--source``. If Docker is missing, follow the
`Docker installation guide <https://docs.docker.com/get-started/get-docker/>`_.
If the engine is stopped, start Docker Desktop or the local Docker service.

The same variant, profile and target rules apply as for validation. To build
two targets, set ``"targets": ["qemu", "raspberrypi4"]`` in the project
configuration and run the following command. Both targets run in one
BitBake invocation. Omitting ``--target`` builds all configured targets.

.. code-block:: bash

   mosaic project build kitchen --source --profile prod --target qemu --target raspberrypi4

The CLI writes one JSON event per line to standard output. The ``type`` field
identifies ``preparing``, ``progress``, ``log``, ``published`` or ``failed``.
Log events include the line and a flag identifying standard error.
Progress covers all targets. A null percentage means that the current phase
has no measurable task count. A failed build or export returns a
nonzero exit status. Wait for success before consuming the new files.
Base builds publish to ``build/artifacts/base/<target>/<profile>/``.
Named variants publish to ``build/artifacts/variants/<name>/<target>/<profile>/``.
The exporter stages all selected targets before replacing previous outputs.

Storage and cleanup
~~~~~~~~~~~~~~~~~~~

Compose uses the framework's ``compose.project.yml``. Put optional local
overrides in ``.mosaic/compose.override.yml`` inside the project. Review
overrides, layers and application sources before building. They can run code
and change what the container can access.

Each project location has its own build storage. Moving a project or cloning
it elsewhere starts a separate workspace, even when the name is unchanged.
Compatible projects reuse downloads and shared state. To remove the default
development workspace while retaining exported files, run

.. code-block:: bash

   mosaic project clean kitchen

Use the same ``--profile`` and ``--variant`` as the build to clean another
configuration. Run cleanup before moving the project or changing its
configuration. Add ``--shared-cache`` only when you intend to remove the
compatible downloads and shared state as well. Other projects using these
caches will need to fetch and rebuild missing content.

.. _yocto-mirrors:

Yocto mirrors
~~~~~~~~~~~~~

Use a shared-state mirror to reuse compatible task output and a source mirror
to fetch recipe downloads before trying their original locations. Mosaic
adds shared-state locations to ``SSTATE_MIRRORS`` and source locations to
``PREMIRRORS``. The builder continues to use its local writable caches.
With hash equivalence enabled, you can also query an upstream service that
matches the shared-state mirror.

.. code-block:: bash

   mosaic project build kitchen --target qemu \
       --sstate-mirror https://cache.example.com/sstate \
       --source-mirror https://cache.example.com/sources \
       --hash-server-upstream hash.example.com:8686

Repeat either mirror flag to add more locations. Use HTTP, HTTPS, FTP or an
absolute ``file:///`` URL and omit credentials, query strings and fragments.
Enter the shared-state base directory and Mosaic supplies BitBake's ``PATH``
mapping. File URLs refer to paths inside the builder container. For a local
builder, mount a host directory read-only with a Compose override before
referencing it with a file URL. An upstream hash server accepts
``host:port``, ``ws://`` or ``wss://``. Use mirrors and hash servers you trust.

Build kinds and rebuilds
~~~~~~~~~~~~~~~~~~~~~~~~

Image is the default build kind. Use ``--kind sdk`` to generate an SDK or
``--kind both`` to generate an image and SDK in one multiconfig invocation.
For example, after preparing the framework source as described above, run
from the parent of ``kitchen``.

.. code-block:: bash

   mosaic project build kitchen --source --kind sdk --target qemu
   mosaic project build kitchen --source --kind both --target qemu
   mosaic project rebuild kitchen --source --kind both --target qemu

Wait for a successful exit. For the default profile and variant the installer
and companion files are in
``kitchen/build/artifacts/base/qemu/dev-sdk/``. Other targets, profiles and
variants use the same grouping described above. Copy the entire SDK directory
to a compatible Linux host. The SDK runs on the host architecture for which
it was built. The target architecture can be different. macOS can export the
SDK using Docker, but cannot run the Linux installer or cross compiler natively.

On the Linux host, inspect the installer name and choose an installation path.
The following assumes the export contains one installer and the destination
is new. The installer prompts before installing.

.. code-block:: bash

   SDK_EXPORT=/path/to/kitchen/build/artifacts/base/qemu/dev-sdk
   set -- "$SDK_EXPORT"/*.sh
   test "$#" -eq 1 && test -f "$1" && sh "$1" -d "$HOME/mosaic-sdk/qemu-dev"

In a fresh Bash shell, source the installed environment script before using
the compiler or CMake. Use the actual script name if more than one is present.

.. code-block:: bash

   source "$HOME/mosaic-sdk/qemu-dev"/environment-setup-*
   printf '%s\n' "$OECORE_NATIVE_SYSROOT" "$SDKTARGETSYSROOT"

See :doc:`notifications` for a standalone C++ example and target verification.
The generated SDK is specific to the selected project configuration. Rebuild
and reinstall it after changing dependencies or switching target or profile.

Rebuild clears the selected build work directories first. It keeps published
artifacts and shared caches. A failed or cancelled build leaves the previous
exports in place. Image and SDK exports can be replaced independently.

Clean only selected targets using repeated --target options. Omitting
targets cleans the selected configuration. To remove all configurations for
this project location, use --scope project. Both operations retain
published artifacts and compatible shared caches.

.. code-block:: bash

   mosaic project clean kitchen --target qemu
   mosaic project clean kitchen --scope project

Cleaning a subset of targets uses a locally available builder image. Use
--image to select a custom image or --source to select the locally built
framework image. The default is the published builder image shown above.
Project cleanup removes only workspaces belonging to the specified project
location. Use the explicit --shared-cache option on a selected configuration
only when other projects can tolerate losing shared downloads and state.
