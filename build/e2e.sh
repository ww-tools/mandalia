#!/bin/sh
# The container end-to-end stage: builds the program and both images, then runs the tests of
# tests/e2e against containers of its own, and removes everything it made.
#   sh build/e2e.sh                 the scenarios
#   sh build/e2e.sh chaos MINUTES   random kills for that long, then everything must finish
# Runs in the build container with the engine socket; started elsewhere it puts itself there.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
toolchain=mandalia-toolchain

if [ ! -d /usr/local/cargo ]; then
    export MSYS_NO_PATHCONV=1
    source_dir=$here
    if command -v cygpath >/dev/null 2>&1; then
        source_dir=$(cygpath -m "$here")
    fi
    exec docker run --rm --network bridge \
        -v "$source_dir:/src" \
        -v mandalia-build-target:/target \
        -v mandalia-build-cargo:/usr/local/cargo/registry \
        -v /var/run/docker.sock:/var/run/docker.sock \
        "$toolchain" sh /src/build/e2e.sh "$@"
fi

chaos=""
case "${1:-}" in
    "") ;;
    chaos)
        chaos=${2:?how many minutes}
        case $chaos in
            *[!0-9]* | 0*) echo "the minutes are a whole number above zero" >&2 && exit 2 ;;
        esac
        ;;
    *) echo "usage: sh build/e2e.sh [chaos MINUTES]" >&2 && exit 2 ;;
esac

cd "$here"
started=$(date +%s)
run="e2e-$started-$$"
out=$(mktemp -d)
network="$run-net"
# This container joins the tests' own network to reach the kernels by their names.
self=$(hostname)
job=""

# A step of the stage in a process group of its own, waited for: a signal then ends it and
# runs the cleanup at once, not after it has finished, by which time a stopped container has
# been killed and everything is left behind.
in_group() {
    setsid "$@" &
    job=$!
    wait "$job"
    job=""
}

cleanup() {
    status=$?
    set +e
    trap - EXIT
    trap '' INT TERM
    # Nothing may make more while this removes.
    [ -n "$job" ] && kill -9 "-$job" 2>/dev/null
    # What the tests did not remove themselves, for instance because they were stopped. All at
    # once: a container being stopped has only a few seconds.
    left=$(docker ps -aq --filter "name=$run")
    [ -n "$left" ] && docker rm -f -v $left >/dev/null
    left=""
    for id in $(docker ps -aq --filter "label=mandalia.instance"); do
        case $(docker inspect --format '{{index .Config.Labels "mandalia.instance"}}' "$id") in
            "$run"*) left="$left $id" ;;
        esac
    done
    [ -n "$left" ] && docker rm -f -v $left >/dev/null
    for volume in $(docker volume ls -q --filter "name=$run"); do
        docker volume rm -f "$volume" >/dev/null
    done
    docker network disconnect -f "$network" "$self" >/dev/null 2>&1
    docker network rm "$network" >/dev/null 2>&1
    for name in kernel step; do
        [ -f "$out/$name.id" ] && docker image rm "$(cat "$out/$name.id")" >/dev/null 2>&1
    done
    rm -rf "$out"
    echo "end-to-end stage: $(($(date +%s) - started)) seconds, exit $status"
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

in_group sh build/images.sh "$out"
# Internal: nothing in these containers can reach past this computer, so nothing the tests
# show was fetched while they ran.
docker network create --internal "$network" >/dev/null
docker network connect "$network" "$self"

# Read first and exported after, so that a missing file ends the stage.
MANDALIA_E2E_KERNEL_IMAGE=$(cat "$out/kernel.id")
MANDALIA_E2E_STEP_IMAGE=$(cat "$out/step.id")
export MANDALIA_E2E_KERNEL_IMAGE MANDALIA_E2E_STEP_IMAGE
export MANDALIA_E2E_NETWORK="$network"
export MANDALIA_E2E_RUN="$run"
export MANDALIA_E2E_SAMPLE="$here/examples/hello"
export MANDALIA_E2E_CHAOS_MINUTES="$chaos"
in_group cargo test --offline --locked -p e2e --test scenarios -- --nocapture --test-threads=8
