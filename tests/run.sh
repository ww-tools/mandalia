#!/bin/sh
# Runs scenarios on a running test instance: tests/run.sh NAME PORT [words from the titles...]
name=$1 port=$2; shift 2
token=$(MSYS_NO_PATHCONV=1 docker exec "$name-engine" cat /data/secrets/cli)
NAME=$name exec node "$(dirname "$0")/scenarios.mjs" "$port" "$token" "$@"
