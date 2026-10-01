# Mosaic

[Some smart words here explaining what Mosaic is]

## Yocto build setup

With Docker and Docker Compose installed, run from the cloned repository:

```bash
printf 'HOST_UID=%s\nHOST_GID=%s\n' "$(id -u)" "$(id -g)" > .env
docker compose build
docker compose run --rm builder
```

The container initializes the pinned upstream submodules and enters the BitBake
environment. Reuse `docker compose run --rm builder` for subsequent sessions.
See [yocto/README.md](yocto/README.md) for target build commands, storage details,
and setup without Docker.
