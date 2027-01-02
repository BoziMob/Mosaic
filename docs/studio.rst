Mosaic Studio
=============

Mosaic Studio is a desktop tool for creating, browsing, editing and validating
independent Mosaic projects. You can use these workflows on macOS and Linux
without Docker. See :doc:`projects` for the project format and command-line
build workflow.

Install a package
-----------------

Studio and the ``mosaic`` CLI ship together with the matching framework.
Packages are produced by the manually dispatched **Studio packages** GitHub
Actions workflow. Workflow artifacts are development candidates, not published
or signed releases. Choose the artifact for your host OS and CPU architecture.
The Linux archive is built on Ubuntu 24.04 and requires a compatible glibc
system. It is not a universal Linux binary. The macOS artifact is built on
macOS 15. Other OS versions and architectures need separate verification.

On macOS, mount the ``mosaic-studio-<version>-macos-<arch>.dmg`` and copy
**Mosaic Studio.app** to Applications before opening it. The application is
unsigned and not notarized. Only approve it in macOS Privacy & Security if you
trust its source. Do not disable system security checks globally. To use its
CLI in a terminal with this PATH.

.. code-block:: bash

   export PATH="/Applications/Mosaic Studio.app/Contents/MacOS:$PATH"
   mosaic --version

On Linux, extract ``mosaic-studio-<version>-linux-<arch>.tar.gz`` to a writable
location and keep the complete extracted directory together. Start
``bin/mosaic-studio`` and add that directory's ``bin`` to your terminal PATH.
For example, after changing into the extracted directory.

.. code-block:: bash

   export PATH="$PWD/bin:$PATH"
   mosaic --version
   mosaic-studio

Do not copy the executables out of their package. Studio and CLI locate their
framework alongside them. Projects belong outside the installation and pin
its exact release. Updating a package does not upgrade existing projects.
See :doc:`projects` for explicit project upgrades and :doc:`verification` for
release checks and unverified scenarios.

Install from Git
----------------

For source development, install Git and stable Rust, then check out the
release tag or exact commit you intend to use. Initialize the pinned
submodules before building an image or assembling a complete package.

.. code-block:: bash

   git clone https://github.com/bozimob/Mosaic.git
   cd Mosaic
   git checkout "<release-tag-or-commit>"
   git submodule update --init --recursive

On Ubuntu 24.04, install the desktop development dependencies before compiling.

.. code-block:: bash

   sudo apt-get install build-essential pkg-config libwayland-dev libxkbcommon-dev

On macOS, install the Xcode command line tools. From the checkout, compile and
launch with stable Rust.

.. code-block:: bash

   cargo build --locked --release -p mosaic-cli -p mosaic-studio
   export PATH="$PWD/target/release:$PATH"
   mosaic --version
   mosaic-studio

Keep the checkout in place when running these binaries. To assemble the same
package layout used by CI from already built release executables.

.. code-block:: bash

   bash studio/package-release.sh target/release dist

The packaging script requires Git and tar, plus ``hdiutil`` and ``sips``
on macOS. The onboarding smoke check also requires Python 3.
It packages pinned framework sources and generated JSON schemas, without
running Docker or Yocto. There is no automatic framework update or release
publication step.

Desktop requirements
--------------------

On Linux, run Studio in a desktop session with D-Bus and an
``xdg-desktop-portal`` file chooser backend for your desktop.
Studio uses the installed SF Pro interface font on macOS and Fontconfig's
default sans-serif font on Linux. Install ``fontconfig`` on Linux to enable
font discovery through ``fc-match``. Studio falls back to its bundled interface
font when the system font is unavailable.

On macOS, Studio's File, Edit, View, Build, Tools and Help menus appear in
the system menu bar. On Linux, open these menus at the top of the Studio
window. Keyboard shortcuts work on both platforms, with shortcut labels
shown in the in-window menus. To see the version, choose
**Help > About Mosaic Studio**.

Create or open a project
------------------------

From Welcome, choose **New Project…** or press **Cmd+N** on macOS or
**Ctrl+N** on Linux. Enter a name and select a new or empty folder outside
the Mosaic installation. Use **Empty project** for a scaffold, or **Hello World**
for a scaffold with a sample application. **Minimal Example…** starts the
creation dialog with **Hello World** selected.

Choose **Open Project…** and select the project's ``mosaic-project.json``.
Studio checks the project against its Mosaic release before opening it.
Each Studio window holds one project, and a second instance reports an error
if the same project is already open.

If the project pins an older release that Studio can upgrade, Welcome shows
**Upgrade Project…**. Review the current and new Mosaic versions, then
choose **Upgrade and Open** to validate the project and its variants, update
the release pin, and open the project.

Successfully opened projects appear under **Recent Projects**. Select a
project row to open it. When a project path is unavailable, choose
**Locate…** and select ``mosaic-project.json`` at its new location. Studio
updates the recent entry after the project opens. Select **×** at the end
of a row to remove the entry and keep the project files.

Use the workspace
-----------------

The Explorer opens in **Project** view. **Bundles** appears above registered
Yocto layers. Expand **Bundles**, then a bundle, to see its manifest,
application, and services. Select source files to open editor tabs. Excluded
bundles remain available for editing.
**Project Settings** and each **Manifest** open in specialized editing tabs.
In **Project Settings**, **Project version** is your product's version.
**Mosaic release** shows the framework version pinned by the project and
updates when you upgrade it.

Bundle settings apply to the entire bundle. Use **Enabled** and
**Include in production** to control image selection while keeping sources
available in the Explorer.

In **Project** view, open the Explorer’s **…** menu to create a bundle,
generate a manifest for an existing directory under ``apps``, create a local
layer or add a custom target.
**Create Custom Layer** previews the directory as you type. Enter ``board``
to create ``layers/meta-board``. Expand **meta-board** in **Project** view
to browse and edit the layer's files.

Managed Yocto layers
~~~~~~~~~~~~~~~~~~~~

Open **Managed Layers** in **Project Settings**, or choose **Import External Layer**
from the Explorer menu. In **Add Layer…**, search the OpenEmbedded Layer
Index and select a layer to see its description in the details pane. Studio
caches the layer catalog for each Yocto release for up to 24 hours. Choose
**Refresh Layers** to fetch the latest catalog and clear the current selection.

For layers from ``meta-openembedded``, Studio uses the copy that ships with
Mosaic. For example, adding ``meta-perl`` enables its directory without fetching
a second copy of the repository. The same rule applies when another layer
requires it. These layers follow the framework revision. Update Mosaic to
change that revision.

For external repositories, Studio preselects the branch mapped to the project's Yocto release. The
**Branch** dropdown lists the repository's current branches. Choose a branch
if the Index has no match, and specify the repository subdirectory when the
layer is nested.

Choose **Whole project** or select specific variants. Leave **Add required
dependencies** checked to include missing dependencies in the review. Studio
reuses providers already enabled for the selected builds. Discovery uses
``curl`` and checkouts use Git.

Choose **Apply** to save the reviewed changes without starting Docker or
contacting a build server. After saving, choose **Done** to finish or
**Validate** to check the saved configuration with the selected builder.
Validation runs ``bitbake -p`` for both profiles of the base project and each
variant. It parses metadata without building an image. Studio shows the
current step and identifies the configuration being parsed. Cancelling
validation or encountering an error leaves the saved layers in place.
To check them later, open **Managed Layers** and select **Validate Saved Layers…**.

Use **Check for updates** in **Managed Layers** to review a newer commit.
The review shows which layers and variants use that repository. Apply the update
to save the new pin, or use managed change undo to return to the previous
revision. Studio keeps cached revisions for update previews and Undo and Redo
during the session. When you close or reopen the project, Studio removes clean
checkouts that the saved project no longer references, including those left by
cancelled previews. If a build holds the project lock, cleanup waits for a later
open or close. Studio keeps the shared Git cache so cached commits can be
restored without a network connection. Use **Restore Missing Layers** if a
pinned checkout is missing. Store product overrides in a project-owned layer.

.. _studio-git-bundles:

Import Git bundles in Studio
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

In the Explorer's **Project** view, open the **…** menu and choose
**Import from Git…**. Enter the repository URL, a revision and, if needed,
the bundle directory within the repository. Use **Cancel** in the status bar
to stop a transfer. The imported bundle appears in the Explorer when the
operation succeeds.

To update an imported bundle, choose **Update from Git…** from the bundle's
context menu. Studio shows the current commit and uses the recorded repository
and bundle path. Enter the revision to import. An update requires the copy on
disk to match the previously imported source tree. See :ref:`git-bundles` for
supported layouts, Git authentication and sharing the imported files.

Bundles and files
~~~~~~~~~~~~~~~~~

For an existing bundle, open its context menu to add a service with a supplied
systemd unit, regenerate its manifest, rename or remove it. Service context
menus provide rename and removal. Renaming updates shared references, and
removing a referenced service is rejected. Use the same menu to undo or redo
managed changes. Save or discard open edits before making managed changes.

Project and bundle forms share their drafts with **Raw JSON** when global
advanced mode is enabled. A shared service reference can open its owning
manifest. Under **Profiles**, add settings for development or production.
Edit each setting as a JSON value and apply it to the draft, or remove it.
Existing values retain their JSON types. Save validates changes and preserves
the previous file on failure.
An incomplete bundle can be kept as a draft, but a build selecting it is
rejected.

Use the Explorer view selector to switch to **User files** for project-owned
files or **Full filesystem** to include workspace and build paths and browse
the framework installation. Framework text files open in read-only editor tabs.
Use **Refresh Explorer** to reload directory listings after changes outside
Studio. In a narrow Explorer, find it in the **…** menu. The same menu offers
file and folder creation in filesystem views when the project permits it.

Explorer icons distinguish folders and common file types. If Git is installed
and the project is in a working tree, colors highlight uncommitted changes.
Hover over a highlighted file to see its Git status. Save editor changes
before checking their status in the Explorer.

Drag the right edge of the Explorer to resize it. Scroll horizontally inside
the tree to see long names and deeply nested entries in a narrow panel.

Right-click a file to open it or copy its path. Folders also offer
**Copy Relative Path** and **Copy Path**. Relative paths start at the project
root or, for framework entries, at the framework installation.

Right-click blank space in the Explorer to refresh the tree. This menu also
offers the project's managed actions in **Project** view or creation actions
at the project root in **User files** and **Full filesystem**.

Use the context menu on eligible rows to rename them, delete a file or empty
folder, or create a file or folder. Close any open tabs under a path before
renaming or deleting it. Studio protects bundle manifests, bundle directories,
and paths referenced by bundle manifests from these operations. Use
**Delete File…** to remove project-local ``.DS_Store`` files.

Show or hide the tree with the Explorer icon at the left edge or
**View > Toggle Project Explorer**. Use the minimize button at the right end
of the Details tab bar to collapse it and **Details** in the status bar to
reopen it. The default **Close Active Pane** shortcut is **Shift+Esc**.
From the editor, it closes Details first and then the Explorer.

The build configuration picker on the right of the project toolbar shows
the active profile and target selection. Open it to choose **Development**
or **Production** and to check individual targets or select **All targets**.

Choose **File > Close Project** to save the local workspace and return to
Welcome. Quitting Studio
also saves the workspace. After an unexpected exit, Studio uses the last
successfully saved layout. When you reopen the project, Studio restores
open tabs, the active tab, the explorer view and expanded tree entries,
panel sizes and visibility, selected targets, and the profile. Missing
entries are dropped. If the saved workspace cannot be read, Studio opens
with defaults and reports the problem.

If saving fails while quitting, choose **Retry**, **Return to Studio**, or
**Quit Without Saving**. Quitting without saving discards changes to the
workspace layout.

The project keeps this data in ``.mosaic/workspace.json`` and uses
``.mosaic/studio.lock`` to coordinate access between instances. Keep the
``.mosaic/`` directory out of version control.

Edit source files
-----------------

Select a project file in the Explorer to open it in a tab. Source tabs
support plain-text UTF-8 files up to 1 MiB. Studio highlights recognized file
types automatically, including BitBake recipes and configuration, systemd
units, QML, CMake, C, C++, Rust, Python, JSON, and shell scripts. Files with
unrecognized types or lines longer than 16 KiB display as plain text.

Project Settings and bundle manifests use forms with optional raw JSON. Use **File > Save File** or
**Cmd+S** on macOS and **Ctrl+S** on Linux to save the active draft. The
**Edit** menu provides undo and redo. Use **File > Close Tab**, **Cmd+W**
on macOS or **Ctrl+W** on Linux to close the active tab. Studio asks before
closing a tab, project or window that contains unsaved changes.
Right-click a document tab to copy its relative or absolute path or close that
tab. Opening the menu leaves the active tab selected.
Press **Ctrl+Tab** for the next tab or **Ctrl+Shift+Tab** for the previous
tab. Both shortcuts wrap around the tab strip and are available in the
**View** menu.
Right-click in a source editor to find **Undo**, **Redo**, **Cut**, **Copy**,
**Paste**, and **Select All**. Read-only tabs support copying and selecting text.

If a file changes on disk, Studio shows the conflict in its tab. Reload the
disk version to discard the draft, or explicitly overwrite with the draft.
Studio rechecks the disk version on every save. Git can help you reconcile
the two versions before choosing how to proceed.

Use **Edit > Find in Project** for case-sensitive literal search across
project text files and open drafts. Select a result to jump to its location.
**Stage Replacements** applies changes to drafts in editable files, opening
tabs for any affected files. Review and save those drafts from their tabs.
The workspace restores the tab layout after restarting. Drafts live in
memory until you save them.

Validate a project
------------------

Opening a project automatically validates it using the restored workspace
selection. Read the result in **Details > Validation**. If Details was hidden
when the workspace was saved, use **Details** in the status bar to show it.
An invalid project can fail to open before the workspace appears. In that
case, review the error on Welcome. To validate the open project again, choose
**File > Validate Project**, press **Cmd+O** on macOS or **Ctrl+O** on Linux,
or use the validation button in **Details > Validation**. Studio reveals the
Validation tab and saves open drafts before checking the current project with
its selected profile, variant and targets.

When no project is open, **Validate Project** prompts for a
``mosaic-project.json`` file and runs a standalone check using the default
development profile. A successful check displays the project name and path.
A failed check displays the path and diagnostic.

While validation runs, use **Cancel** in the task status bar to end the check.
Studio shows **Validation cancelled** and makes **Validate Project** available
again. Open **View > Command Palette**, or press **Cmd+Shift+P** on macOS or
**Ctrl+Shift+P** on Linux, to find available commands. Select a command and
press **Enter** to run it.

Preferences
-----------

Choose the settings cog at the top right of Welcome or **View > Settings**.
Select a section in the sidebar, or use **Search settings** to find
preferences across sections.
In narrow panes, choose a section from the dropdown.

In **Keyboard Shortcuts**, search by command name or shortcut. Choose **Add**
to bind an unassigned command or add an alternate shortcut. Choose **Edit**
beside a shortcut to replace it. Press a key combination or a function key
and save it. If another command already uses the combination, Studio shows
the current assignment and lets you reassign it. **Remove** clears one
shortcut. **Reset** restores a command's defaults when they are available.
**Reset All Shortcuts** restores every default.

Bindings apply to all projects for your Studio user account. Each binding
uses one key combination. The desktop and clipboard retain their reserved
shortcuts. When a terminal has focus, Studio passes through control keys
except for tab switching and the command palette. Command availability still
depends on the current workspace.

**Reset Preferences…** restores preference defaults, including keyboard
shortcuts, while keeping recent projects and per-project workspaces.
**Clear Recent Projects…** clears only the recent-project list.

Studio stores preferences and recent locations in ``studio.sqlite3`` beneath
``~/Library/Application Support/mosaic-studio/`` on macOS and
``$XDG_DATA_HOME/mosaic-studio/`` on Linux. If ``XDG_DATA_HOME`` is unset or
relative, Linux uses ``~/.local/share/mosaic-studio/``.

Build an image
--------------

For SSH-connected Linux build servers, see :doc:`remote-builds`.

Open the build configuration in the project toolbar to select a profile,
variant and targets. Choose **Build Image** to build the selected targets
together. The **Build actions** menu and the **Build** menu also provide
**Build SDK**, **Build Image and SDK**, validation, cleanup and rebuild.
Studio saves open drafts before starting and stops if a save or validation
fails. Editing is locked during the build. External tools can still change
project files.

The status bar shows the current phase and progress. Choose **Cancel Build**
to stop the local job. If stopping takes too long, use **Force Stop Build**.
Closing Studio during a build asks whether to stop the build and close.
There is no build queue or background continuation after closing.

In **Details > Builds**, use **Build output** for the command and summary,
**Problems** for diagnostics, and **Raw logs** to search and copy log text.
The missing recipe explanation points to the recipe name and enabled layers.
The completion notice opens the build history. **Build > Build History**
shows the recorded targets, profile, variant, revision when available, and
versions. Open a retained log from its history entry.
Use **Clear Build Logs** in **Details > Builds** or in the **Build** menu
to delete the open project's retained logs. Studio asks for confirmation
and keeps the build history and exported artifacts.

Choose **Build > Build Artifacts** to find the current successful exports and
reveal their locations. Outputs live under ``build/artifacts/``, grouped by
variant, target and profile. A failed build keeps the previous successful
export. A replaced export no longer belongs to its earlier history entry.
Cleanup removes the selected or project build workspace data and retains
shared caches and exported artifacts.

In **Settings**, choose a published builder image or build from framework
source, set the parallel job count, and choose how many recent logs to retain.
Zero parallel jobs uses the builder default. Save changes with
**Save Build Settings**. History metadata remains available after older logs
are removed. Docker is checked when a build starts. Install and start a local
Docker engine with Compose if Studio reports it unavailable.
Each log retains up to 8 MiB. When a log exceeds that limit, Studio keeps
the beginning and recent end and marks the omitted middle lines.

In **Settings > Build > Yocto Mirrors**, add shared-state or source download
mirrors and optionally set an upstream hash equivalence server. These
preferences apply to both local builds and remote submissions. The selected
builder must be able to access each location. See :ref:`yocto-mirrors` for
supported formats.

Analyze image size and packages
-------------------------------

Open **Tools > Image Analysis** after a local Studio or CLI image build.
For a remote job, first choose **Download** in **Build > Build Artifacts**.
Each successful image publication retains one JSON report per target under
``build/artifacts/reports/<publication>/``. The publication ID is the local
Unix time in nanoseconds. Repeated downloads get distinct publications.
Reports survive image replacement and log cleanup. Remove old publication
directories when you no longer need them. SDK-only builds produce no report.

Choose a **Report** by target, variant, profile and Studio build number,
remote job ID or CLI publication. Select an optional **Baseline** to compare
builds, including across variants or development and production profiles.
Signed image changes in bytes are the selected report minus the baseline
for each format present in both. **Changes only** shows added, removed and
changed packages. A change includes differences in version, architecture
or recorded metadata. Removed rows show baseline values. Hover over a row
to inspect exact sizes and both versions. Search by package name, version,
recipe or dependency. Click a column heading to sort or reverse the order.
The five largest installed packages with known positive sizes appear in bold.

Read the measurements independently.

* Each format shows the complete exported file length. A compressed
  ``wic.bz2`` is the download size of that image. An uncompressed ``wic``
  includes the partition layout and padding. An ``ext4`` filesystem includes
  free space and filesystem metadata. Sparse files may occupy fewer host
  disk blocks. Studio does not add formats or aliases together or estimate
  an uncompressed length from a compressed file.
* Package count and versions come from the matching Yocto ``.manifest``.
  The image recipe exports ``mosaic-packages.json`` with package data from
  ``PKGSIZE``, ``PN`` and ``RDEPENDS``. Installed size measures packaged file
  bytes before image construction. Summing those sizes cannot account for
  filesystem layout, image postprocessing or compression. Dependencies are
  declared runtime requirements and can include virtual providers.
* One KiB is 1,024 bytes and one MiB is 1,048,576 bytes. Hover over an image
  size for exact bytes. Missing package data appears as unknown. An absent
  or invalid manifest disables package comparisons for that report.

Choose **Export Analysis** to save the full report, optional baseline and
comparison as JSON, regardless of the table filters. Image lengths and
package sizes use bytes. To check a report against an export, compare each
image length with ``wc -c < image-file``, check the package rows against the
matching manifest and look up installed sizes by name in
``mosaic-packages.json``. Use the separate SBOM viewer for SPDX documents.

View and export an SBOM
-----------------------

Open **Tools > Software Bill of Materials** to inspect the SPDX 3 document
from the latest published image for the active variant, profile and selected
target. For a remote build, choose **Download** in **Build > Build Artifacts**
first. Filter the document's software packages by name, version or purpose.
The document may also include recipes and build dependencies. Choose
**Export SPDX** to save a copy of the complete Yocto document.

**Open SPDX File** also accepts Yocto SPDX 3 files from other builds or from
recipe metadata. From a configured Yocto build environment, run
``bitbake <recipe> -c create_recipe_sbom`` and open the resulting
``<recipe>-recipe-sbom.spdx.json`` from ``DEPLOY_DIR_IMAGE``. The recipe report
describes the recipe and its metadata dependencies. Studio opens and exports
both types of report without starting BitBake.

See the `Yocto SBOM guide <https://docs.yoctoproject.org/wrynose/dev-manual/sbom.html>`_.

Export and use an SDK
---------------------

Select the desired profile, variant and target in the build configuration.
Choose **Build SDK** to export only the SDK, or **Build Image and SDK** to
export both. After success, use **Build > Build Artifacts** to locate the
``<profile>-sdk`` directory under the selected target. The base project uses
``build/artifacts/base/<target>/<profile>-sdk/``. A named variant uses
``build/artifacts/variants/<name>/<target>/<profile>-sdk/``.

Copy the complete directory to a compatible Linux host and install the
toolchain there. Studio does not install or manage SDKs. A macOS Studio
instance can export the SDK through Docker, but the Linux installer and
compiler must run on a compatible Linux host. See :doc:`projects` for the
installation commands and :doc:`notifications` for the CMake IDE preset and
target verification.

Run QEMU and discover devices
-----------------------------

Open a project and include **QEMU** in its active target selection. Build an
image for the profile and variant you want to run. Install host QEMU with the
``qemu-system-aarch64`` executable and graphical display support (Cocoa on
macOS or GTK on Linux), then choose **Launch QEMU** under **Tools > Devices**
or **Settings > Devices**.
QEMU opens the image in a separate window and keeps guest writes temporary.
Guest networking is disabled by default. To connect from Studio, select
**Forward QEMU SSH to localhost** before launching and choose an unused host
port. The guest must have SSH and the Mosaic device management service
configured. The forwarding binds to the host loopback interface.
Close that window to launch it again. Closing the project also stops QEMU.

Use **Build > Build Artifacts** to find the export for the active variant,
the ``qemu`` target and the active profile. It must contain ``Image`` and
``mosaic-image-<profile>-qemuarm64.rootfs.ext4``. Rebuild the QEMU image if an
older export has only a compressed root filesystem.

Both Devices views share discovery results, connection settings, live device
status and management operations. Discovery shows
readable Mosaic root filesystems mounted locally on the host. On Linux,
Studio checks local block-backed ext filesystems. On macOS, the root
filesystem needs a driver that mounts it as a local volume.
Mount the root partition of your device media on the host, then select
**Refresh Discovery**. Studio shows the mount path and reports the Mosaic
distro version when the volume provides it. An empty list means Studio
found no readable Mosaic roots.

Enter the SSH host, port, user, trusted known hosts file, expected device ID
and matching Mosaic version under **Connection**. An identity file is optional
when SSH authentication is already configured. Use **Save Connection** to
retain the non-secret settings, then **Connect** to verify the target.
Unknown host keys are never accepted automatically.

The connected view shows resource metrics and installed items. Service actions,
deployment and rollback are enabled only when the target advertises support.
Application lifecycle remains under the Mosaic shell. Device and item logs
can be streamed, and **Remote Terminal** opens an interactive session.
Debugging is limited to logs and the terminal.

See :doc:`device-management` for target setup, security boundaries and
development and production capabilities.

.. _studio-flash-sd-card:

Flash an SD card
----------------

An SD card flash erases the selected drive. Use a spare card and disconnect
other removable drives before starting. The card must have room for the
uncompressed disk image. Studio supports WIC images and cards with
512-byte logical sectors.

#. Open the Mosaic project and choose the intended profile and variant in
   the build configuration. Build the image for the intended hardware. If
   it was built remotely, find that run in **Build > Build History**, check
   its target, profile and variant, then choose **Download**. Wait until
   the download publishes the local export.
#. Open **Tools > Devices > Flash SD Card** or **Settings > Devices**.
   Choose the hardware target and select its disk image. Studio lists
   local exports under ``build/artifacts/base/<target>/<profile>/`` or
   ``build/artifacts/variants/<variant>/<target>/<profile>/``. Supported
   formats are ``.wic``, ``.wic.gz``, ``.wic.bz2`` and ``.wic.zst``.
   QEMU root filesystem exports, SDKs and WIC block maps are excluded.
#. Insert the card, choose **Refresh Images and Cards** if needed, then
   select the disk image and the removable drive. Match the displayed
   model, capacity and device identifier to the card you intend to erase.
#. Choose **Review Flash**. Studio checks the image and its uncompressed
   size before showing the destructive confirmation. Verify the image
   path and drive again, then choose **Erase and Flash**.
#. Keep the card connected while Studio writes, flushes and reads back the
   written data for verification. Wait for the result before removing the
   card. If you close Devices, the status bar opens the flash result.

On Linux, use a host with kernel disk sequence support (Linux 5.15 or
later). Unmount every filesystem on the selected card in the host file
manager while keeping the device connected. Studio needs write access to
the card's whole block device. If access is denied, ask the host
administrator to configure scoped device access for the removable reader
or card. Studio checks the mounts again and opens the card exclusively.
After verification, Studio releases the card and Linux may rescan its
partitions. If the desktop mounts the card again, use the host's **Safe
Removal** action before unplugging it.

On macOS, Studio uses the system disk tools to unmount the selected drive
and eject it after verification. Remove the card after Studio reports that
it was ejected. Close files or applications using the
card if unmounting fails. If macOS prompts for access to removable volumes,
allow access for Studio. See `Apple's guide to app file access
<https://support.apple.com/guide/security/controlling-app-access-to-files-secddd1d86a6/web>`_.

The account running Studio also needs read and write access to the card's
raw device node. An administrator can grant temporary access to that node
while Studio runs under your regular account:

#. Use ``diskutil info /dev/diskN`` with the identifier shown in Studio.
   Confirm that it is the removable whole disk with the expected model and
   capacity. Keep that card connected while granting access and flashing.
#. Use ``ls -l /dev/rdiskN`` to record its current owner and confirm the
   owner has read and write permissions. With host policy approval, the
   administrator can run ``sudo chown -h STUDIO_USER /dev/rdiskN``. Replace
   ``STUDIO_USER`` with your account's short name and ``rdiskN`` with the
   raw counterpart of the confirmed disk identifier. The change applies
   only to that connected card's raw device node.
#. Refresh and select the card in Studio. If the flash fails or is cancelled
   and the card remains connected, eject it in Finder or Disk Utility after
   the operation stops. To keep the same card connected, have the
   administrator confirm its identity again and restore the recorded owner
   with ``sudo chown -h ORIGINAL_OWNER /dev/rdiskN``.

Studio excludes system and internal disks and checks that the detected
device still matches the selection before writing. If a reader does not
identify its media as safely removable, try a reader that does. If the
drive changes, reconnect the correct card and refresh the list. **Cancel
Flash** asks before stopping because an interrupted write can leave the
card partially written and unbootable. Flash the card again before use if
Studio warns it may have been modified. A successful write still requires
a boot test on the selected hardware to confirm that the image is suitable
for that board.

Verify on physical hardware
~~~~~~~~~~~~~~~~~~~~~~~~~~~

Repeat the workflow with a spare card on a macOS host and on a Linux host
using the same known-good export for a supported board. For example, use
the Raspberry Pi 4 development image built for ``raspberrypi4-64``. After
each verified flash, boot the board from that card. Check that the Mosaic
lock screen appears, unlock, and launch an application. Record the host OS
version, reader, card, exact image, Mosaic version and boot result for each
host.

Use the terminals
-----------------

In **Details**, select **Host Terminal** or **Builder Terminal**, then
choose **Start Shell**. Type directly at the prompt. The terminal displays
formatted output and supports the shell's keyboard shortcuts, including its
arrow-key history and editing controls. Press Ctrl+C to interrupt a command
or Ctrl+D at an empty prompt to send end-of-file. Scroll up to review earlier
output, or drag to select text for copying.

The host shell opens in the project directory and uses ``$SHELL`` or
``/bin/sh``. It works without Docker. The builder shell requires a local Docker
engine with Compose, prepared Mosaic sources and a compatible builder image
already in the local image store. It uses ``ghcr.io/bozimob/mosaic-builder`` tagged with
the installed Mosaic version by default. Set ``MOSAIC_BUILDER_IMAGE`` before starting Studio or set the
image in the project's local Compose override to use another compatible image.

The builder mounts the project read-only at ``/project`` and sources
``setup-build-env`` in the build volume for the selected profile. The shell
can use project-specific configuration and generated layers from earlier CLI
builds in that volume. The builder terminal holds the project build lock while
it is running. Use **Stop Shell** before starting a build or cleanup from
Studio or the CLI. Switching tabs keeps both shells running. Closing the
project or quitting Studio stops them.
