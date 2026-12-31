FROM mandalia-toolchain AS rust
COPY Cargo.toml Cargo.lock clippy.toml ./
COPY crates crates
COPY roles roles
# Petal's colors are part of the program.
COPY vendor vendor
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked -p app && cp target/release/mandalia /mandalia

FROM node:26.15.1-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web .
# The shared library lies beside web/, which the pages import it from.
COPY vendor /vendor
RUN npm run build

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
