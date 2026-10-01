# Mosaic

[Some smart words here explaining what Mosaic is]

## Yocto build setup

On a Linux build host with the required Yocto dependencies, run from the cloned
repository:

```bash
source ./setup-build-env
```

This initializes the pinned upstream submodules, creates the root `build/`
directory from the Mosaic template, and enters the BitBake environment.
Use the same command for subsequent sessions. See [yocto/README.md](yocto/README.md)
for target build commands.
