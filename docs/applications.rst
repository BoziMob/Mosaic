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
