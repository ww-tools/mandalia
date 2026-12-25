#!/bin/sh
# Rebuilds the program and restarts a test instance with it, keeping its data.
cd "$(dirname "$0")/.." && ./cargo.sh build -q -p app && MSYS_NO_PATHCONV=1 docker restart -t 2 "$1-engine" "$1-relay" >/dev/null
