#!/bin/sh
# The interface's build, in a container. Node never runs on the host.
#   sh build/web.sh lock             write package-lock.json from package.json (network)
#   sh build/web.sh fetch            install exactly what the lock file says (network)
#   sh build/web.sh audit            npm audit (network on); fails on moderate or higher unless accepted in stack.toml
#   sh build/web.sh check            type check, lint, string lints, tests, production build (network off)
#   sh build/web.sh run -- <cmd...>  any command, network off (e.g. run -- npm run test)
#   sh build/web.sh browser [args]  build, then WebKit and Chromium tests of the built bundle in the pinned Playwright image (network off)
#   sh build/web.sh serve [port]     the mock kernel and the built bundle on http://localhost:<port> (default 5180)
# Dependencies live in the named volume mandalia-web-node-modules, mounted at /src/web/node_modules.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export MSYS_NO_PATHCONV=1
SRC=$(cd "$ROOT" && (pwd -W 2>/dev/null || pwd))
# node:26-trixie-slim (Node 26 LTS on Debian 13), v26.15.1 when pinned
IMAGE=node@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e
# Playwright 1.66.1 and its browsers: the official image of the same version, pinned by digest (docker pull is the only way it arrives).
PLAYWRIGHT=mcr.microsoft.com/playwright@sha256:6e51ecafc37cbc4a35e851b5610767561f89e7f0de7d2e91032b74a24f854199
NM=mandalia-web-node-modules
CACHE=mandalia-web-npm-cache
# Set by build/stages.sh, so that it can stop what it started.
LABEL=${MANDALIA_CHECK_RUN:+--label=mandalia.check=$MANDALIA_CHECK_RUN}

run() {
  net=$1; shift
  docker run --rm $LABEL --network "$net" -e CI=1 -e TZ=UTC \
    -v "$SRC/web:/src/web" -v "$NM:/src/web/node_modules" -v "$CACHE:/root/.npm" \
    -v "$SRC/crates/api/golden:/src/crates/api/golden:ro" \
    -w /src/web "$IMAGE" "$@"
}

case "${1:-check}" in
  lock)  run bridge npm install --package-lock-only --ignore-scripts --no-audit --no-fund ;;
  fetch) run bridge npm ci --ignore-scripts --no-audit --no-fund ;;
  check) run none npm run check ;;
  audit)
    # Accepted advisory ids still in date, from stack.toml, via the toolchain image.
    TODAY=${MANDALIA_TODAY:-$(date -u +%F)}
    ACCEPTED=$(docker run --rm $LABEL --network none -v "$SRC:/src" -v mandalia-build-target:/target \
      -v mandalia-build-cargo:/usr/local/cargo/registry mandalia-toolchain \
      cargo run -q --offline -p xtask -- stack --accepted --today "$TODAY") \
      || { echo "audit: the accepted advisories could not be read from stack.toml" >&2; exit 1; }
    # Only ids of the form the audit tools expect are passed on (second lock on the door).
    ACCEPTED=$(printf '%s\n' "$ACCEPTED" | grep -E '^(RUSTSEC-[0-9]{4}-[0-9]{4,}|GHSA-[0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4}|[0-9]+)$' || [ $? -eq 1 ])
    # npm audit exits non-zero when it finds something; audit.mjs decides, and fails on an
    # answer that is missing or incomplete, so the lost status of the left side passes nothing.
    run bridge sh -c 'npm audit --package-lock-only --json > /tmp/audit.json || true; cat /tmp/audit.json' \
      | docker run --rm $LABEL -i --network none -v "$SRC/build:/src/build" -w /src/build "$IMAGE" node audit.mjs $ACCEPTED ;;
  run)   shift; [ "${1:-}" = "--" ] && shift; run none "$@" ;;
  serve)
    PORT=${2:-5180}
    docker run --rm --network bridge -e CI=1 -e TZ=UTC -e PORT="$PORT" -p "$PORT:$PORT" \
      -v "$SRC/web:/src/web" -v "$NM:/src/web/node_modules" -w /src/web "$IMAGE" node scripts/serve-mock.mjs ;;
  pull-browsers) docker pull "$PLAYWRIGHT" ;;
  browser)
    shift
    run none npm run build
    # A browser that crashes would dump gigabytes onto the disk; a limit of 1 stops the dump.
    docker run --rm $LABEL --network none --ipc=host --ulimit core=1 -e CI=1 -e TZ=UTC -e MANDALIA_BROWSER_WORKERS \
      -v "$SRC/web:/src/web" -v "$NM:/src/web/node_modules" -w /src/web "$PLAYWRIGHT" \
      npx playwright test -c browser/playwright.config.ts "$@" ;;
  *) echo "usage: build/web.sh lock | fetch | check | audit | run -- <cmd> | browser [args] | pull-browsers | serve [port]" >&2; exit 2 ;;
esac
