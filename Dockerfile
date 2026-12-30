FROM rust:1.95-bookworm AS mosaic-tools

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY yocto/bundled-repositories.toml yocto/bundled-repositories.toml
COPY crates/mosaic-build/Cargo.toml crates/mosaic-build/Cargo.toml
COPY crates/mosaic-build/src/ crates/mosaic-build/src/
COPY crates/mosaic-manifest/Cargo.toml crates/mosaic-manifest/Cargo.toml
COPY crates/mosaic-manifest/src/ crates/mosaic-manifest/src/
COPY crates/mosaic-project/Cargo.toml crates/mosaic-project/Cargo.toml
COPY crates/mosaic-project/src/ crates/mosaic-project/src/
COPY crates/mosaic-project/templates/ crates/mosaic-project/templates/
COPY crates/mosaic-yocto/Cargo.toml crates/mosaic-yocto/Cargo.toml
COPY crates/mosaic-yocto/src/ crates/mosaic-yocto/src/
COPY studio/Cargo.toml studio/Cargo.toml
COPY studio/src/ studio/src/
COPY studio/crates/studio-core/Cargo.toml studio/crates/studio-core/Cargo.toml
COPY studio/crates/studio-core/src/ studio/crates/studio-core/src/
COPY studio/crates/studio-editor/Cargo.toml studio/crates/studio-editor/Cargo.toml
COPY studio/crates/studio-editor/src/ studio/crates/studio-editor/src/
COPY tools/mosaic-cli/Cargo.toml tools/mosaic-cli/Cargo.toml
COPY tools/mosaic-cli/src/ tools/mosaic-cli/src/
RUN cargo build --release --locked -p mosaic-cli

FROM debian:12-slim@sha256:3783cc01769c7b2b1b83a5c5ad96c815348e28ed7da68e2e3687004faa906251

ARG HOST_UID=1000
ARG HOST_GID=1000

# Yocto 6.0 headless build dependencies, plus HTTPS and SSH fetch support.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential ca-certificates chrpath cpio debianutils diffstat file \
        gawk gcc git iputils-ping libacl1 libcrypt-dev locales openssh-client \
        python3 python3-git python3-jinja2 python3-pexpect python3-pip \
        python3-subunit python3-venv python3-websockets socat texinfo unzip util-linux passwd wget xz-utils zstd \
    && rm -rf /var/lib/apt/lists/* \
    && echo 'en_US.UTF-8 UTF-8' > /etc/locale.gen \
    && locale-gen

COPY --from=mosaic-tools /src/target/release/mosaic /usr/local/bin/mosaic
ENV MOSAIC_PREBUILT_CLI=/usr/local/bin/mosaic

RUN if ! getent group "${HOST_GID}" > /dev/null; then \
        groupadd --gid "${HOST_GID}" builder; \
    fi \
    && useradd --uid "${HOST_UID}" --gid "${HOST_GID}" \
        --create-home --shell /bin/bash builder \
    && mkdir -p /workspace/build \
    && chown builder:"${HOST_GID}" /workspace/build

ENV LANG=en_US.UTF-8
ENV LC_ALL=en_US.UTF-8

USER builder
WORKDIR /workspace

ENTRYPOINT ["/bin/bash", "-c", "source /workspace/setup-build-env && exec \"$@\"", "--"]
CMD ["/bin/bash"]
