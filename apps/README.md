# User Applications

Each application folder contains a `mosaic-app.json` manifest, Qt/CMake
application code, and a license. Bundled services, systemd units, and tests
belong alongside the application.

Build selection uses the manifest:

- `enabled`: enable or exclude the bundle in both profiles.
- `include_in_prod`: also include the enabled bundle in PROD.

Selection includes the bundle's required services.
