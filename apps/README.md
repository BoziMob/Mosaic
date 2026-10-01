# User Applications

Applications here will automatically be parsed at build time,
compiling and installing them onto the final image created
with Yocto.

Applications must contain application code (source code), a
license. Applications may contain services with systemd units
and tests as well.

An application can be configured to be only included in dev
builds, or in both development and production builds.
