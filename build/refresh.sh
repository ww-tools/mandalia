#!/bin/sh
# The monthly refresh (ADR 0006 section 7). Needs a container engine and the network.
#   sh build/refresh.sh
#   sh build/refresh.sh program [VERSION]
# The second form is run by a person before a release. It changes nothing: it prints the
# publisher's current stable version, and for that version (or VERSION) the address, size
# and SHA-256 of each copy the provider file needs. The program itself is not downloaded.
# The signature of the list of checksums (manifest.json.sig) is not checked here: check it
# against the publisher's key before you copy a value.
# What the first form does:
#   1. cargo update inside the toolchain image: Cargo.lock moves, but only inside the
#      lines in Cargo.toml (which are the lines in stack.toml).
#   2. npm: every package is pinned exactly, so nothing moves by itself; it lists the
#      newer versions that exist, for a person to decide.
#   3. for each image in stack.toml, asks the registry which digest its tag points at now
#      and says if it is not the digest we hold. It changes nothing.
# It never edits stack.toml, Cargo.toml, package.json or a Dockerfile (when Cargo.lock moves, the
# old one is kept as Cargo.lock.before-refresh). It ends by telling
# you to run the full check.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export MSYS_NO_PATHCONV=1
SRC=$(cd "$ROOT" && (pwd -W 2>/dev/null || pwd))
NODE=$(sed -n 's/^IMAGE=\([^ ]*\).*/\1/p' "$ROOT/build/web.sh")
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
# DOCKER can be set to another program, so the script can be tried against a stand-in.
DOCKER=${DOCKER:-docker}

if [ "${1:-}" = program ]; then
  "$DOCKER" run --rm --network bridge "$NODE" node -e '
    const base = "https://downloads.claude.ai/claude-code-releases";
    const get = async (url, how) => {
      const got = await fetch(url, { method: how || "GET", redirect: "error" });
      if (!got.ok) throw new Error(url + ": HTTP " + got.status);
      return got;
    };
    (async () => {
      const stable = (await (await get(base + "/stable")).text()).trim();
      console.log("stable version now: " + stable);
      const version = process.argv[1] || stable;
      if (!/^[0-9]+\.[0-9]+\.[0-9]+$/.test(version)) throw new Error("not a version: " + version);
      const list = await (await get(base + "/" + version + "/manifest.json")).json();
      for (const id of ["linux-x64", "linux-arm64"]) {
        const url = base + "/" + version + "/" + id + "/claude";
        const row = list.platforms[id] || {};
        const size = row.size || (await get(url, "HEAD")).headers.get("content-length");
        if (!/^[0-9a-f]{64}$/.test(row.checksum) || !(size > 0)) throw new Error("no size or checksum for " + id);
        console.log("\n[[program.platform]]\nid = \"" + id + "\"\nurl = \"" + url + "\"\nsize = " + size + "\nsha256 = \"" + row.checksum + "\"");
      }
    })().catch((e) => { console.error(e.message); process.exit(1); });
  ' -- "${2:-}"
  echo
  echo "Nothing was changed. Put the rows into crates/providers/data/claude-code.toml, with the version and today's date."
  exit 0
fi

"$DOCKER" build -q -t mandalia-toolchain "$SRC/build" >/dev/null

echo "== Rust packages: cargo update, inside the lines of the table"
cp "$ROOT/Cargo.lock" "$TMP/Cargo.lock.before"
if "$DOCKER" run --rm --network bridge -v "$SRC:/src" -v mandalia-build-target:/target \
  -v mandalia-build-cargo:/usr/local/cargo/registry -w /src mandalia-toolchain \
  cargo update > "$TMP/update.out" 2>&1; then
  grep -E '^ +(Updating|Adding|Removing|Downgrading|Locking|Unchanged)' "$TMP/update.out" || true
else
  # A failed update must not read as "nothing moved".
  cat "$TMP/update.out"
  echo "cargo update FAILED: Cargo.lock was not refreshed." >&2
  FAILED=1
fi
versions() { awk '/^name = /{n=$3} /^version = /{print n, $3}' "$1" | tr -d '"' | sort; }
versions "$TMP/Cargo.lock.before" > "$TMP/a"
versions "$ROOT/Cargo.lock" > "$TMP/b"
if [ "$FAILED" -ne 0 ]; then echo "Cargo.lock: unchanged (the update failed)"
elif diff "$TMP/a" "$TMP/b" > "$TMP/d"; then echo "Cargo.lock: nothing moved"; else
  echo "Cargo.lock moved:"; grep '^[<>]' "$TMP/d" | sed 's/^< /  was  /; s/^> /  now  /'
  # There is no version control to go back to, so the old file is kept beside it.
  cp "$TMP/Cargo.lock.before" "$ROOT/Cargo.lock.before-refresh"
  echo "  (the old file is kept as Cargo.lock.before-refresh; copy it back over Cargo.lock to undo, then delete it)"
fi

echo "== Interface packages: newer versions that exist (nothing is changed)"
"$DOCKER" run --rm --network bridge -e CI=1 -e TZ=UTC \
  -v "$SRC/web:/src/web" -v mandalia-web-node-modules:/src/web/node_modules -v mandalia-web-npm-cache:/root/.npm \
  -w /src/web "$NODE" sh -c 'npm outdated --long >/tmp/outdated 2>&1; code=$?; cat /tmp/outdated; grep -q npm.error /tmp/outdated && exit 2; [ $code -le 1 ]' > "$TMP/outdated" 2>&1 || { echo "npm outdated FAILED: newer versions were not listed." >&2; FAILED=1; }
sed 's/^/  /' "$TMP/outdated"
echo "  (a newer version is taken by editing the exact line in web/package.json and stack.toml, then 'sh build/web.sh lock')"

echo "== Images: is the digest we hold still what the tag points at?"
# Through a file: in a pipe an unreadable stack.toml would read as no image to look at, and
# the loop could not set FAILED.
grep '^line = ".*@sha' "$ROOT/stack.toml" > "$TMP/pinned" \
  || { echo "no pinned image could be read from stack.toml" >&2; FAILED=1; }
sed 's/^line = "\(.*\)"$/\1/' "$TMP/pinned" > "$TMP/refs"
while read -r ref; do
  tag=${ref%@*}; held=${ref#*@}
  now=$("$DOCKER" buildx imagetools inspect "$tag" 2>/dev/null | sed -n 's/^Digest: *//p' | head -1 || true)
  if [ -z "$now" ]; then echo "  $tag: could not be looked up"; FAILED=1
  elif [ "$now" = "$held" ]; then echo "  $tag: unchanged"
  else echo "  $tag: NEWER digest $now (we hold $held); edit stack.toml and the Dockerfile or script to take it"; fi
done < "$TMP/refs"

echo
if [ "$FAILED" -ne 0 ]; then
  echo "The refresh did not finish: see the errors above. Nothing else was changed." >&2
  exit 1
fi
echo "Nothing in stack.toml, a manifest or a Dockerfile was changed by this script."
echo "Next: run the full check:  sh ./check"
