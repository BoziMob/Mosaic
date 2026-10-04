FROM debian:12-slim@sha256:3783cc01769c7b2b1b83a5c5ad96c815348e28ed7da68e2e3687004faa906251

ARG HOST_UID=1000
ARG HOST_GID=1000

# Yocto 6.0 headless build dependencies, plus HTTPS and SSH fetch support.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential ca-certificates chrpath cpio debianutils diffstat file \
        gawk gcc git iputils-ping libacl1 libcrypt-dev locales openssh-client \
        python3 python3-git python3-jinja2 python3-pexpect python3-pip \
        python3-subunit python3-venv python3-websockets socat texinfo unzip wget xz-utils zstd \
    && rm -rf /var/lib/apt/lists/* \
    && echo 'en_US.UTF-8 UTF-8' > /etc/locale.gen \
    && locale-gen

COPY tools/requirements.txt /tmp/mosaic-tools-requirements.txt
RUN python3 -m venv --system-site-packages /opt/mosaic-tools \
    && /opt/mosaic-tools/bin/python -m pip install --no-cache-dir \
        -r /tmp/mosaic-tools-requirements.txt \
    && cp /tmp/mosaic-tools-requirements.txt /opt/mosaic-tools/.mosaic-requirements.txt

ENV MOSAIC_PREBUILT_TOOLS=/opt/mosaic-tools
ENV PATH="/opt/mosaic-tools/bin:${PATH}"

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
