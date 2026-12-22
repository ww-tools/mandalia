#!/bin/sh
# The container end-to-end stage: builds the program and both images, then runs the tests of
# tests/e2e against containers of its own, and removes everything it made.
#   sh build/e2e.sh                 the scenarios
#   sh build/e2e.sh chaos MINUTES   random kills for that long, then everything must finish
#   sh build/e2e.sh only NAME       the scenarios whose name holds NAME
# Runs in the build container with the engine socket; started elsewhere it puts itself there.
# It downloads nothing: `sh build/web.sh fetch` and `sh build/web.sh pull-browsers` come first.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
toolchain=mandalia-toolchain

if [ ! -d /usr/local/cargo ]; then
    export MSYS_NO_PATHCONV=1
    source_dir=$here
    if command -v cygpath >/dev/null 2>&1; then
        source_dir=$(cygpath -m "$here")
    fi
    # No core dumps from a crashed test: they are gigabytes on the person's disk.
    exec docker run --rm --network bridge --ulimit core=1 \
        -v "$source_dir:/src" \
        -v mandalia-build-target:/target \
        -v mandalia-build-cargo:/usr/local/cargo/registry \
        -v /var/run/docker.sock:/var/run/docker.sock \
        "$toolchain" sh /src/build/e2e.sh "$@"
fi

chaos=""
only=""
case "${1:-}" in
    "") ;;
    chaos)
        chaos=${2:?how many minutes}
        case $chaos in
            *[!0-9]* | 0*) echo "the minutes are a whole number above zero" >&2 && exit 2 ;;
        esac
        ;;
    only) only=${2:?which scenarios} ;;
    *) echo "usage: sh build/e2e.sh [chaos MINUTES | only NAME]" >&2 && exit 2 ;;
esac

cd "$here"
started=$(date +%s)
run="e2e-$started-$$"
out=$(mktemp -d)
# The same place each time, so that what was compiled there before is used again.
source_copy=/tmp/e2e-source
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
    ended=0
    wait "$job" || ended=$?
    job=""
    return "$ended"
}

# What the tests did not remove themselves, for instance because they were stopped. All at
# once: a container being stopped has only a few seconds.
remove_left() {
    left=$(docker ps -aq --filter "name=$run")
    [ -n "$left" ] && docker rm -f -v $left >/dev/null
    left=""
    for id in $(docker ps -aq --filter "label=mandalia.instance"); do
        case $(docker inspect --format '{{index .Config.Labels "mandalia.instance"}}' "$id") in
            "$run"*) left="$left $id" ;;
        esac
    done
    [ -n "$left" ] && docker rm -f -v $left >/dev/null
    for id in $(docker network ls -q --filter "label=mandalia.instance"); do
        case $(docker network inspect --format '{{index .Labels "mandalia.instance"}}' "$id") in
            "$run"*) docker network rm "$id" >/dev/null ;;
        esac
    done
    for volume in $(docker volume ls -q --filter "name=$run"); do
        docker volume rm -f "$volume" >/dev/null
    done
}

cleanup() {
    status=$?
    set +e
    trap - EXIT
    trap '' INT TERM
    # Nothing may make more while this removes.
    [ -n "$job" ] && kill -9 "-$job" 2>/dev/null
    remove_left
    # What was asked of the engine just before the stop may arrive only now: look again.
    for _ in 1 2 3; do
        sleep 1
        [ -z "$(docker ps -aq --filter "name=$run")$(docker volume ls -q --filter "name=$run")" ] && break
        remove_left
    done
    docker network disconnect -f "$network" "$self" >/dev/null 2>&1
    docker network rm "$network" >/dev/null 2>&1
    for name in kernel step; do
        [ -f "$out/$name.id" ] && docker image rm "$(cat "$out/$name.id")" >/dev/null 2>&1
    done
    rm -rf "$out" "$source_copy" /target/e2e-stand-in
    echo "end-to-end stage: $(($(date +%s) - started)) seconds, exit $status"
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# The interface, built afresh so that the kernel's image holds it. The images of Node and of
# the browsers are the ones build/web.sh pins; its volume holds what `web.sh fetch` installed.
web_image=$(sed -n 's/^IMAGE=//p' build/web.sh)
page_image=$(sed -n 's/^PLAYWRIGHT=//p' build/web.sh)
# Looked for first: the engine would otherwise download a missing image, or make an empty volume.
docker image inspect "$web_image" "$page_image" >/dev/null 2>&1 &&
    docker volume inspect mandalia-web-node-modules >/dev/null 2>&1 || {
    echo "the interface's tools are not here: run 'sh build/web.sh fetch' and 'sh build/web.sh pull-browsers' first" >&2
    exit 1
}
rm -rf web/dist
docker create --pull never --name "$run-web" --network none -e CI=1 -v mandalia-web-node-modules:/src/web/node_modules \
    -w /src/web "$web_image" npm run build >/dev/null
tar -C web --exclude=./node_modules --exclude=./browser/results -cf - . | docker cp - "$run-web:/src/web"
in_group docker start -a "$run-web"
docker cp "$run-web:/src/web/dist" web/dist
docker rm -f -v "$run-web" >/dev/null

# The file that stands where the agent program would: its text, then the fixtures it plays.
stand_in="$out/claude"
{
    cat tests/e2e/stand-in/claude.sh
    for name in success max_turns usage_limit credential; do
        printf 'fixture_%s() {\ncat <<"FIXTURE"\n' "$name"
        cat "crates/adapters/fixtures/claude/$name.jsonl"
        printf 'FIXTURE\n}\n'
    done
    echo 'main "$@"'
} >"$stand_in"
sha=$(sha256sum "$stand_in" | cut -d' ' -f1)
size=$(wc -c <"$stand_in")

# The images are built from a copy of the source that differs in one place: the declared copy
# of the agent program is the stand-in. The shipped row names no checksum, so no program can
# be installed by a released build; with this one the kernel takes the stand-in and no other.
rm -rf "$source_copy"
mkdir -p "$source_copy"
tar -cf - --exclude=./target --exclude=./.git --exclude=node_modules . | tar -xpf - -C "$source_copy"
rows=crates/providers/data/claude-code.toml
sed -i "/^url = .*\/claude\"\r\{0,1\}$/a size = $size\nsha256 = \"$sha\"" "$source_copy/$rows"
[ "$(grep -c "^sha256 = \"$sha\"" "$source_copy/$rows")" = 2 ] ||
    { echo "the stand-in could not be declared" >&2 && exit 1; }
# Dated as the newest of what it was made from, so that it is compiled again only after a change.
touch -r "$(ls -t "$rows" tests/e2e/stand-in/claude.sh crates/adapters/fixtures/claude/*.jsonl | head -1)" \
    "$source_copy/$rows"

in_group sh "$source_copy/build/images.sh" "$out"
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
export MANDALIA_E2E_WEB="$here/web"
export MANDALIA_E2E_PAGE_IMAGE="$page_image"
export MANDALIA_E2E_CHAOS_MINUTES="$chaos"
export MANDALIA_E2E_STAND_IN="$stand_in"
export MANDALIA_E2E_STAND_IN_SHA256="$sha"
in_group cargo test --offline --locked -p e2e --no-run

# The role suite runs beside the scenarios, in a container of its own: its data folder has to
# be a volume the engine knows, to hand folders of it to steps.
roles=""
if [ -z "$chaos$only" ]; then
    volume="$run-roles-data"
    docker volume create "$volume" >/dev/null
    cp "$stand_in" /target/e2e-stand-in
    docker run --rm --name "$run-roles" --network none --ulimit core=1 --volumes-from "$self" \
        -v "$volume:/data" -w "$here" \
        -e MANDALIA_E2E_RUN -e MANDALIA_E2E_STEP_IMAGE -e MANDALIA_E2E_NETWORK \
        -e MANDALIA_E2E_STAND_IN=/target/e2e-stand-in -e MANDALIA_E2E_STAND_IN_SHA256 \
        -e MANDALIA_E2E_ROLES_VOLUME="$volume" \
        "$toolchain" cargo test --offline --locked -p e2e --test roles -- --nocapture \
        >"$out/roles.log" 2>&1 &
    roles=$!
fi
scenarios=0
in_group cargo test --offline --locked -p e2e --test scenarios -- --nocapture --test-threads=8 $only ||
    scenarios=$?
if [ -n "$roles" ]; then
    other=0
    wait "$roles" || other=$?
    echo "--- the role suite ---"
    cat "$out/roles.log"
    [ "$other" = 0 ] || exit "$other"
fi
exit "$scenarios"
