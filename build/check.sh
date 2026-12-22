#!/bin/sh
# Runs inside the toolchain container. Stages:
#   fetch  dependencies and the advisory database, with network
#   fast   format, lint, structure, unit and simulation tests (network off)
#   full   fast, plus the slow suites, the cross-compiled Windows lint and the advisory check
#   e2e    real containers through the engine socket
set -eu
cd /src
WIN=x86_64-pc-windows-gnu
X="cargo run -q --offline -p xtask --"
stage() { echo "== $1"; }
# The day, for the stack table's dates; the Rust code reads no clock. MANDALIA_RELEASE=1
# makes a passed date, or an advisory database that could not be read, a failure.
TODAY=${MANDALIA_TODAY:-$(date -u +%F)}
REL=""
[ "${MANDALIA_RELEASE:-}" = 1 ] && REL="--release"
ADVISORY_URL=https://github.com/RustSec/advisory-db.git
ADVISORY_ROOT=${MANDALIA_ADVISORY_ROOT:-/advisory-db}
ADVISORY_DIR=$ADVISORY_ROOT/repo
# A database older than this many seconds is warned about; a release refuses it.
ADVISORY_MAX_AGE=${MANDALIA_ADVISORY_MAX_AGE:-259200}

# Known vulnerabilities (ADR 0006 section 6). The database is a public git repository
# cloned into the named volume mandalia-advisory-db in the fetch stage (network on); the
# audit itself runs with the network off. When a fetch fails the old copy is kept, so the
# day of the last good fetch is written down and the audit says how old the copy is.
advisories_fetch() {
  stage "advisory database"
  rm -rf "$ADVISORY_ROOT/repo.new"
  if git clone -q --depth 1 "$ADVISORY_URL" "$ADVISORY_ROOT/repo.new"; then
    rm -rf "$ADVISORY_DIR"
    mv "$ADVISORY_ROOT/repo.new" "$ADVISORY_DIR"
    date -u +%s > "$ADVISORY_ROOT/fetched-at"
  else
    rm -rf "$ADVISORY_ROOT/repo.new"
    echo "warning: the advisory database could not be fetched; the last copy is kept if there is one" >&2
  fi
}

advisories_check() {
  stage advisories
  if [ ! -d "$ADVISORY_DIR/crates" ]; then
    echo "warning: advisories: not checked (no database)"
    [ -n "$REL" ] && { echo "a release needs the advisory check" >&2; return 1; }
    return 0
  fi
  FETCHED=$(cat "$ADVISORY_ROOT/fetched-at" 2>/dev/null || echo 0)
  case "$FETCHED" in *[!0-9]*|"") FETCHED=0 ;; esac
  AGE=$(( $(date -u +%s) - FETCHED ))
  if [ "$FETCHED" -eq 0 ] || [ "$AGE" -gt "$ADVISORY_MAX_AGE" ]; then
    echo "warning: advisories: the database copy is old or its age is unknown (last good fetch: ${FETCHED}); the list of known problems may be out of date"
    [ -n "$REL" ] && { echo "a release needs a fresh advisory database" >&2; return 1; }
  fi
  # Only ids of the form the audit tool expects reach its command line (the Rust side checks
  # the form when it reads stack.toml; this is the second lock on the door).
  IGNORE=""
  # Asked for on its own line: inside the `for` its failure would be lost.
  ACCEPTED=$($X stack --accepted --today "$TODAY")
  for id in $ACCEPTED; do
    case "$id" in
      RUSTSEC-[0-9][0-9][0-9][0-9]-[0-9][0-9][0-9][0-9]*) IGNORE="$IGNORE --ignore $id" ;;
    esac
  done
  # shellcheck disable=SC2086
  cargo audit --no-fetch --db "$ADVISORY_DIR" $IGNORE
}

fast() {
  START=$(date +%s)
  stage format;     cargo fmt --all -- --check
  stage structure;  $X all --today "$TODAY" $REL
  stage lint;       cargo clippy --offline --workspace --all-targets -- -D warnings
  stage tests;      cargo test --offline --workspace -q
  END=$(date +%s)
  echo $((END - START)) >> /target/check-fast-seconds
  $X timing /target/check-fast-seconds
}

case "${1:-full}" in
  fetch) cargo fetch --locked; advisories_fetch ;;
  fast)  fast ;;
  audit) advisories_check ;;
  full)
    fast
    # Three checks that do not depend on each other run side by side; each keeps its own
    # output, printed whole when all are done, and any failure fails the check.
    OUT=$(mktemp -d)
    { stage "lint for Windows"; cargo clippy --offline --workspace --all-targets --target $WIN -- -D warnings; } > "$OUT/1" 2>&1 & P1=$!
    { stage "slow suites"; MANDALIA_SLOW=1 cargo test --offline --workspace -q -- --ignored; } > "$OUT/2" 2>&1 & P2=$!
    { advisories_check; } > "$OUT/3" 2>&1 & P3=$!
    BAD=""
    wait $P1 || BAD="$BAD lint-for-Windows"
    wait $P2 || BAD="$BAD slow-suites"
    wait $P3 || BAD="$BAD advisories"
    cat "$OUT/1" "$OUT/2" "$OUT/3"
    rm -rf "$OUT"
    [ -z "$BAD" ] || { echo "failed:$BAD" >&2; exit 1; }
    ;;
  e2e)
    stage "container end-to-end"
    # In place of this shell: a signal to the container then reaches the stage, which cleans up.
    exec sh build/e2e.sh
    ;;
  *) echo "unknown stage $1" >&2; exit 2 ;;
esac
