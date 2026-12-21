# Mosaic Yocto

- `sources/`: pinned upstream Git submodules.
- `layers/meta-mosaic/`: shell and Weston window policy recipes.
- `layers/meta-mosaic-octavo/`: OSD32MP15x machine support for Wrynose using
  the pinned `sources/meta-octavo-osd32mp1/` BSP.
- `layers/meta-mosaic-product/`: product images, build profiles, application
  selection, graphical session, and machine configuration.

See the [build guide](../docs/building.rst).
