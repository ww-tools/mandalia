# Toolchain for building and checking. Nothing here ships. The base is pinned by
# digest (spec 09 section 2.14); the Windows programs are cross-compiled with MinGW,
# the kernel is a static musl binary, and GTK and WebKit let the window program
# compile and lint for Linux. The engine client (docker-cli, buildx) is for the end-to-end
# stage, which builds the two images and starts containers through the engine socket.
# rust:1.100.1-trixie (Debian 13), the multi-platform index digest
FROM rust@sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f

RUN apt-get update \
 && apt-get install -y --no-install-recommends mingw-w64 libgtk-3-dev libwebkit2gtk-4.1-dev musl-tools docker-cli docker-buildx \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add x86_64-pc-windows-gnu x86_64-unknown-linux-musl \
 && rustup component add clippy rustfmt

# The advisory check (ADR 0006 section 6), built from source at an exact version.
RUN cargo install --locked cargo-audit@0.23.0 && rm -rf /usr/local/cargo/registry

ENV CARGO_TARGET_DIR=/target \
    GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=*
WORKDIR /src
