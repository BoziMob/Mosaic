Mosaic Studio
=============

Mosaic Studio is a desktop tool for checking independent Mosaic projects.
The current interface validates projects in read-only development mode.
It does not yet edit workspaces or build images with Docker.

Start Studio
------------

From the Mosaic checkout, use a stable Rust toolchain to start Studio.

.. code-block:: bash

   cargo run --locked -p mosaic-studio

On Linux, run Studio in a desktop session with D-Bus and an
``xdg-desktop-portal`` file chooser backend for your desktop. The native
file dialog uses the desktop portal.

Validate a project
------------------

1. Create or obtain an independent project as described in :doc:`projects`.
2. Choose **File > Validate Project** or press **Cmd+O** on macOS or
   **Ctrl+O** on Linux.
3. Select the project's ``mosaic-project.json`` file. Studio checks the
   project against the installed Mosaic release using the default development
   profile.
4. Look under **Project validation** for the result. A valid project shows
   its name and path. A failure shows the path and an error message.

Use **View > Toggle Details** to show the details panel and the selected
path. **View > Toggle Theme** switches between light and dark appearances.
Open **View > Command Palette** or press **Cmd+Shift+P** or
**Ctrl+Shift+P**. Select a command and press **Enter** to run it.

Cancellation and command availability
-------------------------------------

While a validation is in progress, **Validate Project** is unavailable and
**Cancel** is available in the task status bar. Cancel a running validation
and check that the result shows **Validation cancelled**. Once the task ends,
validation becomes available again and **Cancel** is disabled. Open the
command palette while busy to check the same command availability there.
