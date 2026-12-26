# Builds and checks the Rust code.
FROM rust:1.100.1-slim-trixie
RUN rustup component add clippy rustfmt && apt-get update && apt-get install -y --no-install-recommends git && rm -rf /var/lib/apt/lists/*
# A test runs the Node script that fetches and checks a release.
COPY --from=node:26.15.1-trixie-slim /usr/local/bin/node /usr/local/bin/node
WORKDIR /src
