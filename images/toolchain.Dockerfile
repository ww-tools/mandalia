# Builds and checks the Rust code.
# In a release the Rust tests run here: what they or release/ start is needed, even if the step image has it.
# procps is for ps, which ends a step of a release that takes too long (release/within.mjs).
FROM rust:1.100.1-slim-trixie
RUN rustup component add clippy rustfmt && apt-get update && apt-get install -y --no-install-recommends git procps && rm -rf /var/lib/apt/lists/*
# A test runs the Node script that fetches and checks a release, and two pack and install with npm.
COPY --from=node:26.15.1-trixie-slim /usr/local/bin/node /usr/local/bin/node
COPY --from=node:26.15.1-trixie-slim /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm
# Downloads can hang behind Docker's network: no HTTP/2 multiplexing. For cargo.sh and the engine too,
# which download with fetch-crates.sh: it limits the time of each try.
ENV CARGO_HTTP_MULTIPLEXING=false
COPY fetch-crates.sh /usr/local/bin/
WORKDIR /src
