# The step image with Rust, for products whose mandalia.json says "tools": "rust".
# The packages of this repository's Cargo.lock are inside, already built: a step has no way to fetch others.
ARG STEP=mandalia/step
FROM rust:1.100.1-slim-trixie AS rust
RUN rustup component add clippy rustfmt

# Petal, at the version web/ has: the Rust code reads two of its files.
FROM node:26.15.1-trixie-slim AS petal
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --omit=dev --omit=optional --ignore-scripts --no-audit --no-fund

FROM ${STEP}
USER 0
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev && rm -rf /var/lib/apt/lists/*
COPY --from=rust /usr/local/rustup /opt/rustup
COPY --from=rust /usr/local/cargo /opt/cargo
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo CARGO_TARGET_DIR=/opt/target CARGO_INCREMENTAL=0 PATH=/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN mkdir -p /opt/target /workspace && chown -R 1000:1000 /opt/target /opt/cargo /workspace
USER 1000
WORKDIR /workspace
# The crates are fetched before the code is copied, so that a change of the code does not download them again.
# cargo wants each package to have a source file: empty ones stand in. Without HTTP/2
# multiplexing: with it downloads can hang behind Docker's network.
ENV CARGO_HTTP_MULTIPLEXING=false
COPY images/fetch-crates.sh /opt/
COPY --chown=1000:1000 Cargo.toml Cargo.lock ./
COPY --chown=1000:1000 crates/app/Cargo.toml crates/app/
COPY --chown=1000:1000 crates/domain/Cargo.toml crates/domain/
COPY --chown=1000:1000 crates/engine/Cargo.toml crates/engine/
COPY --chown=1000:1000 crates/store/Cargo.toml crates/store/
RUN for c in crates/*; do mkdir $c/src && touch $c/src/lib.rs; done \
 && sh /opt/fetch-crates.sh --locked && rm -rf crates
# From here on, and in the finished image, cargo stays off the network.
ENV CARGO_NET_OFFLINE=true
COPY --chown=1000:1000 clippy.toml ./
COPY --chown=1000:1000 crates crates
COPY --chown=1000:1000 roles roles
COPY --chown=1000:1000 --from=petal /web/node_modules/petal/tokens.css web/node_modules/petal/
COPY --chown=1000:1000 --from=petal /web/node_modules/petal/ui/look.js web/node_modules/petal/ui/
COPY --chown=1000:1000 mandalia.json ./
COPY --chown=1000:1000 template/mandalia.json template/CLAUDE.md template/biome.json template/
COPY --chown=1000:1000 template/docs/map/README.md template/docs/map/
# Our own crates are taken out again, so that a step always builds the ones it was given.
RUN cargo clippy -q --locked --all-targets && TS_RS_EXPORT_DIR=/tmp/types cargo test -q --locked --no-run \
 && cargo clean -q -p app -p engine -p store -p domain && rm -rf /workspace/* /tmp/types
