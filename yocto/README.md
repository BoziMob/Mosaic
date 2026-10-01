# Mosaic Yocto

The upstream sources in `sources/` are Git submodules on the Yocto 6.0
(`wrynose`) release line.

## Set up the build environment

Use a supported Linux build host with the
[Yocto host dependencies](https://docs.yoctoproject.org/6.0/ref-manual/system-requirements.html)
installed. From the repository root, in Bash or Zsh:

```bash
source ./setup-build-env
```

The wrapper initializes submodules using `git submodule update --init --recursive`,
selects `layers/meta-mosaic-product/conf/templates/mosaic`, and sources
OpenEmbedded-Core's `oe-init-build-env`. It creates `build/` at the repository
root and changes the current directory there, with BitBake available in the
current shell. The first run needs network access if submodules are missing.

Always source the wrapper. Executing it in a child shell cannot initialize your
current shell. You can also source it by absolute path from another directory:

```bash
source /path/to/Mosaic/setup-build-env
```

Use the same command to re-enter the environment. Existing `build/conf/` files
are preserved.

## Build a target

After setup:

```bash
bitbake-layers show-layers
bitbake-getvar DISTRO

bitbake mc:qemu:core-image-minimal
```

The template also enables `stm32mp135f-dk`:

```bash
bitbake mc:stm32mp135f-dk:core-image-minimal
```

Permanent project metadata lives under `yocto/layers/`; upstream submodules live
under `yocto/sources/`. The root `build/` directory is generated and Git-ignored.
