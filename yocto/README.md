# Mosaic Yocto

The upstream sources in `sources/` are Git submodules on the Yocto 6.0
(`wrynose`) release line.

## Build with Docker

Install Docker with the Compose plugin. From the repository root, create
local user settings and build the host-tools image:

```bash
printf 'HOST_UID=%s\nHOST_GID=%s\n' "$(id -u)" "$(id -g)" > .env
docker compose build
```

On macOS, ensure the checkout's path is allowed under Docker Desktop → Settings
→ Resources → File Sharing. A `mounts denied` error means Docker cannot access
the checkout. Add its directory there before running the container.
For builds to work on macOS, you also need to have the code in a case-sensive
filesystem, which macOS does not use. Create a new macOS case-sensitive APFS
volume and clone the repo there.

Matching the host UID/GID allows the non-root container user to initialize
submodules in the mounted checkout.

Open an initialized build shell:

```bash
docker compose run --rm builder
```

The container automatically sources `setup-build-env`, then starts a shell in
`/workspace/build`. You can also invoke a build directly:

```bash
docker compose run --rm builder bitbake mc:qemu:core-image-minimal
```

The repository is mounted at `/workspace`, and `/workspace/build` is a persistent
Docker volume. This keeps temporary build files, downloads, and sstate on a
Linux filesystem, including on macOS. The volume hides the host's `build/`
directory inside the container. Docker build outputs are stored in the volume and
not in the host checkout. Removing a container with `--rm` preserves that volume.

To export QEMU deploy artifacts to the host's root `build/` directory:

```bash
mkdir -p build/artifacts
docker compose run --rm --entrypoint /bin/bash \
  --volume "$PWD/build/artifacts:/artifacts" builder -c \
  'cp -a /workspace/build/tmp-qemu/deploy/images/. /artifacts/'
```

The default builder architecture is `linux/amd64`, providing the same host
architecture across devs. Docker Desktop uses emulation on Apple Silicon,
which is slower than a native Linux x86-64 builder. For a native Arm64 builder,
set `BUILD_PLATFORM=linux/arm64` in `.env` before building. Use a separate Compose
project (for example `docker compose -p mosaic-arm64 ...`) to keep its build
volume separate from x86-64 builds.

The namespace settings allow BitBake's task network isolation with no privileged
container, host networking, or display/device mounts needed for builds.

## Set up without Docker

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
