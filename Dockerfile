FROM --platform=linux/amd64 docker.io/lukemathwalker/cargo-chef:latest-rust-1.100.1-slim-trixie AS amd64-chef
FROM --platform=linux/arm64 docker.io/lukemathwalker/cargo-chef:latest-rust-1.100.1-slim-trixie AS arm64-chef

# Base image for the build stage. It runs on the build platform: CI builds each image on a runner of
# its own architecture (native build), and amd64 hosts can also cross-compile the arm64 image.
FROM --platform=$BUILDPLATFORM docker.io/lukemathwalker/cargo-chef:latest-rust-1.100.1-slim-trixie AS chef
WORKDIR /app

# sbom-attest, used to write an SPDX SBOM of the built binary into the image.
# Separate stage so it builds in parallel with the app and stays cached.
FROM chef AS sbom-tool
ARG SBOM_ATTEST_VERSION=0.4.9
RUN cargo install sbom-attest --version "${SBOM_ATTEST_VERSION}" --locked

# Planner stage
FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# Builder stage
FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json

ARG TARGETPLATFORM
ARG TARGETARCH
ARG BUILDARCH
ARG CARGO_FEATURES=""
ENV CARGO_FEATURES=${CARGO_FEATURES}

# Copy runtime dependencies for specific target platform/architecture
# ARM specific folders
WORKDIR /all-files/linux/arm64/lib/aarch64-linux-gnu

# AMD64 specific folders
WORKDIR /all-files/linux/amd64/lib/x86_64-linux-gnu
WORKDIR /all-files/linux/amd64/lib64

# Common folders
WORKDIR /all-files/${TARGETPLATFORM}/etc/ssl/certs
WORKDIR /all-files/${TARGETPLATFORM}/app

# ARM64
COPY --from=arm64-chef \
    /lib/aarch64-linux-gnu/libgcc_s.so.1 \
    /lib/aarch64-linux-gnu/libm.so.6 \
    /lib/aarch64-linux-gnu/libc.so.6 \
    /lib/aarch64-linux-gnu/libz.so.1 \
    /all-files/linux/arm64/lib/aarch64-linux-gnu/

COPY --from=arm64-chef \
    /lib/ld-linux-aarch64.so.1 \
    /all-files/linux/arm64/lib

# AMD64
COPY --from=amd64-chef \
    /lib/x86_64-linux-gnu/libgcc_s.so.1 \
    /lib/x86_64-linux-gnu/libm.so.6 \
    /lib/x86_64-linux-gnu/libc.so.6 \
    /lib/x86_64-linux-gnu/libz.so.1 \
    /all-files/linux/amd64/lib/x86_64-linux-gnu/

COPY --from=amd64-chef \
    /lib64/ld-linux-x86-64.so.2 \
    /all-files/linux/amd64/lib64/

# Common files - certs
COPY --from=amd64-chef \
    /etc/ssl/certs/ca-certificates.crt \
    /all-files/linux/amd64/etc/ssl/certs/
COPY --from=arm64-chef \
    /etc/ssl/certs/ca-certificates.crt \
    /all-files/linux/arm64/etc/ssl/certs/

WORKDIR /app

# Install protobuf, plus the arm64 cross toolchain when cross-compiling (amd64 host, arm64 image)
RUN set -eux; \
    case "${BUILDARCH}-${TARGETARCH}" in \
        amd64-amd64|arm64-arm64) cross_pkgs="" ;; \
        amd64-arm64) dpkg --add-architecture arm64; cross_pkgs="g++-aarch64-linux-gnu libc6-dev-arm64-cross" ;; \
        *) echo "unsupported build/target: ${BUILDARCH} -> ${TARGETARCH}"; exit 1 ;; \
    esac; \
    apt-get update; \
    apt-get install -y protobuf-compiler ca-certificates ${cross_pkgs}; \
    if [ -n "${cross_pkgs}" ]; then \
        rustup target add aarch64-unknown-linux-gnu; \
        rustup toolchain install stable-aarch64-unknown-linux-gnu --force-non-host; \
    fi; \
    rm -rf /var/lib/apt/lists/*

# Build dependencies - this is the caching Docker layer!
RUN set -eux; \
    feature_flags=""; \
    if [ -n "${CARGO_FEATURES}" ]; then \
        feature_flags="--features ${CARGO_FEATURES}"; \
    fi; \
    case "${BUILDARCH}-${TARGETARCH}" in \
        amd64-arm64) PKG_CONFIG_SYSROOT_DIR=/ CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc cargo chef cook --target=aarch64-unknown-linux-gnu --release --recipe-path recipe.json ${feature_flags} ;; \
        amd64-amd64|arm64-arm64) cargo chef cook --release --recipe-path recipe.json ${feature_flags} ;; \
        *) exit 1 ;; \
    esac

# Copy the source code
COPY . /app

# Build application - this is the caching Docker layer!
RUN set -eux; \
    feature_flags=""; \
    if [ -n "${CARGO_FEATURES}" ]; then \
        feature_flags="--features ${CARGO_FEATURES}"; \
    fi; \
    case "${BUILDARCH}-${TARGETARCH}" in \
        amd64-arm64) PKG_CONFIG_SYSROOT_DIR=/ CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc cargo build --target=aarch64-unknown-linux-gnu --release ${feature_flags} ;; \
        amd64-amd64|arm64-arm64) cargo build --release ${feature_flags} ;; \
        *) exit 1 ;; \
    esac

# Copy all the dependencies to a separate folder
RUN set -ex; \
    # Determine target (source folder for the binary and env files)
    case "${BUILDARCH}-${TARGETARCH}" in \
    amd64-arm64) target='/app/target/aarch64-unknown-linux-gnu/release';; \
    amd64-amd64|arm64-arm64) target='/app/target/release';; \
    *) exit 1 ;; \
    esac; \
    # Copy files from the target folder to app folder
    cp $target/unleash-edge     /all-files/${TARGETPLATFORM}/app

# Write an SPDX SBOM for the binary into the image so image scanners (syft with
# `--select-catalogers +sbom-cataloger`) report the Rust crates compiled into it.
# Resolved for the same target and features as the build above, and hashes the binary itself.
# The binary's shared libraries are resolved against this stage's system libraries and dpkg
# database, which describe the shipped libraries only in a native build (BUILDARCH == TARGETARCH),
# as CI does. In a local amd64 -> arm64 cross build they stay unversioned platform dependencies.
COPY --from=sbom-tool /usr/local/cargo/bin/sbom-attest /usr/local/bin/sbom-attest
RUN set -eux; \
    case ${TARGETARCH} in \
    arm64) triple='aarch64-unknown-linux-gnu';; \
    amd64) triple='x86_64-unknown-linux-gnu';; \
    *) exit 1 ;; \
    esac; \
    feature_flags=""; \
    if [ -n "${CARGO_FEATURES}" ]; then \
        feature_flags="--features ${CARGO_FEATURES}"; \
    fi; \
    mkdir -p /all-files/${TARGETPLATFORM}/app/sbom; \
    sbom-attest generate --locked \
        --package unleash-edge \
        --target "${triple}" ${feature_flags} \
        --binary /all-files/${TARGETPLATFORM}/app/unleash-edge \
        --name "unleash-edge-${triple}" \
        --author "Bricks Software AS" \
        --producer "Bricks Software AS" \
        --spdx "/all-files/${TARGETPLATFORM}/app/sbom/unleash-edge-${triple}.spdx.json"

# Always include MIT license in the image (OSS + enterprise)
RUN cp /app/LICENSE /all-files/${TARGETPLATFORM}/LICENSE

# Only include enterprise license for enterprise builds
RUN set -eux; \
    if echo ",${CARGO_FEATURES}," | grep -q ",enterprise,"; then \
        cp /app/LICENSE-ENTERPRISE.md /all-files/${TARGETPLATFORM}/LICENSE-ENTERPRISE.md; \
    fi

## Create a passwd to avoid running as root
FROM --platform=$BUILDPLATFORM ubuntu:25.04 AS passwdsource

RUN useradd -u 10001 edgeuser

FROM node:24-trixie-slim AS node-source

# Debian package records for the shared libraries copied into the enterprise image below
# (libdl/libpthread are from libc6, libstdc++ from libstdc++6), in the distroless
# /var/lib/dpkg/status.d layout that syft's dpkg cataloger reads. os-release lets syft
# give them debian-12 purls so vulnerability matching works; copyright files carry licenses.
RUN set -eux; \
    mkdir -p /dpkg/var/lib/dpkg/status.d /dpkg/etc; \
    for pkg in libc6 libstdc++6; do \
        dpkg-query -s "$pkg" > "/dpkg/var/lib/dpkg/status.d/$pkg"; \
        mkdir -p "/dpkg/usr/share/doc/$pkg"; \
        cp "/usr/share/doc/$pkg/copyright" "/dpkg/usr/share/doc/$pkg/copyright"; \
    done; \
    cp /etc/os-release /dpkg/etc/os-release

# Create a single layer image
FROM scratch AS runtime-base

# Make build arguments available in the runtime stage
ARG TARGETPLATFORM
ARG TARGETARCH

WORKDIR /app

# Copy the binary and the environment files from the pre-runtime stage as a single layer
COPY --from=builder /all-files/${TARGETPLATFORM} /
COPY --from=passwdsource /etc/passwd /etc/passwd

USER edgeuser
# Expose the port that the application listens on.
EXPOSE 3063

ENTRYPOINT ["/app/unleash-edge"]

FROM runtime-base AS enterprise-runtime

COPY --from=node-source /usr/local/bin/node /usr/local/bin/node
COPY --from=node-source \
    /lib/*-linux-gnu/libdl.so.2 \
    /lib/*-linux-gnu/libpthread.so.0 \
    /lib/*-linux-gnu/libstdc++.so.6 \
    /usr/local/lib/node/
COPY crates/enterprise/unleash-edge-context-enrichers/worker_script.js /app/worker_script.js

COPY --from=node-source /dpkg/ /

ENV LD_LIBRARY_PATH=/usr/local/lib/node

FROM runtime-base AS runtime
