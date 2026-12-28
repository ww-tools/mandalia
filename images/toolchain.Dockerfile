# Builds and checks the Rust code.
FROM rust:1.100.1-slim-trixie
RUN rustup component add clippy rustfmt && apt-get update && apt-get install -y --no-install-recommends git && rm -rf /var/lib/apt/lists/*
# A test runs the Node script that fetches and checks a release, and two pack and install with npm.
COPY --from=node:26.15.1-trixie-slim /usr/local/bin/node /usr/local/bin/node
COPY --from=node:26.15.1-trixie-slim /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm
WORKDIR /src
