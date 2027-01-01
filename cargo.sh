#!/bin/sh
# Runs cargo in the toolchain container: ./cargo.sh test -p domain
export MSYS_NO_PATHCONV=1
root=$(cd "$(dirname "$0")" && (pwd -W 2>/dev/null || pwd))
exec docker run --rm -v "$root:/src" -v mandalia-build-target:/target -v mandalia-web-modules:/src/web/node_modules:ro -v mandalia-build-cargo:/usr/local/cargo/registry \
  -e CARGO_TARGET_DIR=/target -e TS_RS_EXPORT_DIR=/src/web/src/api/types ${CARGO_DOCKER_ARGS:-} mandalia-toolchain cargo "$@"
