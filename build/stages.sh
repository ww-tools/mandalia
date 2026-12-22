#!/bin/sh
# sh build/stages.sh fast|full: the stages of ./check and check.ps1, after the toolchain image.
# Stages of one `side` line run beside each other; each one's output is printed whole when it
# ends. After a line with a failure nothing more is started, and the last line names both.
set -eu
MODE=${1:?fast or full}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export MSYS_NO_PATHCONV=1
SRC=$(cd "$ROOT" && (pwd -W 2>/dev/null || pwd))
# Every container carries this label (build/web.sh adds it too), so that Ctrl-C finds them.
export MANDALIA_CHECK_RUN="check-$(date +%s)-$$"
LABEL="mandalia.check=$MANDALIA_CHECK_RUN"
OUT=$(mktemp -d)
RUNNING="" STARTED="" BAD=""

toolchain() {
  net=$1; shift
  docker run --rm --network "$net" --label "$LABEL" -e MANDALIA_RELEASE -e MANDALIA_TODAY -e MANDALIA_ADVISORY_MAX_AGE \
    -v "$SRC:/src" -v mandalia-build-target:/target -v mandalia-build-cargo:/usr/local/cargo/registry \
    -v mandalia-advisory-db:/advisory-db "$@"
}

stage() {
  case $1 in
    rust-fetch)      toolchain bridge mandalia-toolchain sh /src/build/check.sh fetch ;;
    # The interface's packages, which a fresh clone does not have yet.
    interface-fetch) sh "$ROOT/build/web.sh" fetch ;;
    browser-image)
      image=$(sed -n 's/^PLAYWRIGHT=//p' "$ROOT/build/web.sh")
      docker image inspect "$image" >/dev/null 2>&1 || sh "$ROOT/build/web.sh" pull-browsers || {
        echo "The pinned browser image is not here and could not be pulled: connect to the network, then run 'sh build/web.sh pull-browsers'."
        return 1
      } ;;
    rust)            toolchain none mandalia-toolchain sh /src/build/check.sh "$MODE" ;;
    interface-check) sh "$ROOT/build/web.sh" check ;;
    # Known vulnerabilities in the interface's packages (ADR 0006 section 6); needs the network.
    audit)           sh "$ROOT/build/web.sh" audit ;;
    end-to-end)      toolchain bridge --ulimit core=1 -v /var/run/docker.sock:/var/run/docker.sock mandalia-toolchain sh /src/build/check.sh e2e ;;
    browser)         sh "$ROOT/build/web.sh" browser ;;
  esac
}

# The names that were never started.
not_run() {
  for name in $PLAN; do
    case " $STARTED " in *" $name "*) ;; *) printf ' %s' "$name" ;; esac
  done
}

side() {
  [ -z "$BAD" ] || return 0
  for name; do
    echo "== $name: started"
    (
      from=$(date +%s); rc=0
      stage "$name" > "$OUT/$name" 2>&1 || rc=$?
      echo "$rc $(($(date +%s) - from))" > "$OUT/$name.tmp"
      mv "$OUT/$name.tmp" "$OUT/$name.end"
    ) &
    RUNNING="$RUNNING $name:$!" STARTED="$STARTED $name"
  done
  while [ -n "$RUNNING" ]; do
    sleep 0.2
    left=""
    for job in $RUNNING; do
      name=${job%:*}
      if [ ! -f "$OUT/$name.end" ] && kill -0 "${job#*:}" 2>/dev/null; then left="$left $job"; continue; fi
      rc=1 seconds="?"
      [ ! -f "$OUT/$name.end" ] || read -r rc seconds < "$OUT/$name.end"
      result=passed
      [ "$rc" = 0 ] || { result=FAILED; BAD="$BAD $name"; }
      echo "== $name: $result after $seconds s, its output:"
      cat "$OUT/$name"
      echo "== $name: end"
    done
    RUNNING=$left
  done
}

# Ctrl-C: the containers are stopped until every stage has ended; a stage that will not end is killed.
stop() {
  trap '' INT TERM
  echo "check: stopping what was started" >&2
  tries=0 names=""
  for job in $RUNNING; do names="$names ${job%:*}"; done
  while :; do
    ids=$(docker ps -q --filter "label=$LABEL") || ids=""
    # shellcheck disable=SC2086
    [ -z "$ids" ] || docker stop $ids >/dev/null 2>&1 || true
    alive=""
    for job in $RUNNING; do
      if kill -0 "${job#*:}" 2>/dev/null; then
        alive=yes
        [ "$tries" -lt 30 ] || kill -9 "${job#*:}" 2>/dev/null || true
      fi
    done
    [ -n "$alive" ] || break
    tries=$((tries + 1))
    sleep 1
  done
  for name in $names; do
    echo "== $name: stopped, its output so far:"
    cat "$OUT/$name" || true
    echo "== $name: end"
  done
  skipped=$(not_run)
  echo "check STOPPED.${BAD:+ FAILED:$BAD.} Stopped:$names.${skipped:+ Not run:$skipped.}"
  exit 130
}
trap 'rm -rf "$OUT"' EXIT
trap stop INT TERM

# Why the lines are cut this way: interface-check and browser both build into web/dist, and so
# does the end-to-end stage, which also empties it and, like browser, writes web/browser/results.
# So those three never run beside each other. The end-to-end stage moreover builds the kernel on
# every processor and runs eight tests with containers of their own; browser tests have time
# limits, which such a load would break now and then.
case $MODE in
  fast)
    PLAN="rust-fetch interface-fetch rust interface-check"
    side rust-fetch interface-fetch
    side rust interface-check ;;
  full)
    PLAN="rust-fetch interface-fetch browser-image rust interface-check audit end-to-end browser"
    side rust-fetch interface-fetch browser-image
    side rust interface-check
    side audit
    side end-to-end
    side browser ;;
  *) echo "usage: sh build/stages.sh fast|full" >&2; exit 2 ;;
esac

if [ -n "$BAD" ]; then
  skipped=$(not_run)
  echo "check FAILED:$BAD.${skipped:+ Not run:$skipped.}"
  exit 1
fi
if [ "$MODE" = fast ]; then
  echo "check passed (fast):$STARTED. Not run with --fast: slow suites, lint for Windows, advisories, audit, end-to-end, browser."
else
  echo "check passed (full):$STARTED."
fi
