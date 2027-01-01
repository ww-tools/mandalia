FROM node:26.15.1-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web .
RUN npm run build

FROM mandalia-toolchain AS rust
# The crates are fetched before the code is copied, so that a change of the code does not download them again.
# cargo wants each package to have a source file: empty ones stand in.
COPY Cargo.toml Cargo.lock ./
COPY crates/app/Cargo.toml crates/app/
COPY crates/domain/Cargo.toml crates/domain/
COPY crates/engine/Cargo.toml crates/engine/
COPY crates/store/Cargo.toml crates/store/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    for c in crates/*; do mkdir $c/src && touch $c/src/lib.rs; done \
 && sh /usr/local/bin/fetch-crates.sh --locked && rm -rf crates
COPY clippy.toml ./
COPY crates crates
COPY roles roles
# Petal's colors and themes are part of the program: the two files of its package that are read.
COPY --from=web /web/node_modules/petal/tokens.css web/node_modules/petal/
COPY --from=web /web/node_modules/petal/ui/look.js web/node_modules/petal/ui/
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked -p app && cp target/release/mandalia /mandalia

FROM docker:29.10.2-cli AS docker

FROM postgres:18.7-trixie AS base
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=docker /usr/local/bin/docker /usr/local/bin/docker
# "docker compose", with which mandalia replaces itself by a newer version.
COPY --from=docker /usr/local/libexec/docker/cli-plugins/docker-compose /usr/local/libexec/docker/cli-plugins/docker-compose
# "docker build", with which the image of a product's tools is made; without this it is the old builder.
COPY --from=docker /usr/local/libexec/docker/cli-plugins/docker-buildx /usr/local/libexec/docker/cli-plugins/docker-buildx

FROM base
COPY --from=rust /mandalia /usr/local/bin/mandalia
COPY --from=web /web/dist /opt/mandalia/web
COPY template /opt/mandalia/template
ENTRYPOINT ["mandalia"]
CMD ["serve"]
