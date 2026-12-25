# Builds and checks the Rust code.
FROM rust:1.100.1-slim-trixie
RUN rustup component add clippy rustfmt && apt-get update && apt-get install -y --no-install-recommends git && rm -rf /var/lib/apt/lists/*
WORKDIR /src
