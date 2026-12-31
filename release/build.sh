#!/bin/sh
# Builds what a person downloads: release/build.sh  ->  dist/mandalia-<version>/
# RELEASES_AT: where installed copies look for newer versions. Set it to nothing to switch that off.
# NOTES: what people read about this version; without it, release/notes.txt.
set -e
cd "$(dirname "$0")/.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=dist/mandalia-$v; rm -rf "$out"; mkdir -p "$out"
docker build -q -t mandalia-toolchain -f images/toolchain.Dockerfile images >/dev/null
# No build record for the two step images, as in check: with it they get a new id on each build, and the
# crates that check downloaded for step-rust would be downloaded again.
BUILDX_NO_DEFAULT_ATTESTATIONS=1 docker build -q -t "mandalia/step:$v" -f images/step/Dockerfile . >/dev/null
# For work on mandalia itself, on this computer only. It is not part of the release.
BUILDX_NO_DEFAULT_ATTESTATIONS=1 docker build -q -t "mandalia/step-rust:$v" --build-arg "STEP=mandalia/step:$v" -f images/step-rust.Dockerfile . >/dev/null
# For products that ask for "rust-ml", on this computer only too. It is several gigabytes from outside, and
# a release does not wait for it: without it those products say that their tools are not here.
docker build -q -t "mandalia/step-rust-ml:$v" --build-arg "RUST=mandalia/step-rust:$v" -f images/step-rust-ml.Dockerfile images >/dev/null ||
  echo "WARNING: mandalia/step-rust-ml:$v was not built. Products with \"tools\": \"rust-ml\" will not start." >&2
docker build -q -t "mandalia/engine:$v" -f images/engine.Dockerfile . >/dev/null
db=postgres:18.7-trixie
releases=${RELEASES_AT-https://github.com/$(cat release/repository)/releases/latest/download/}
case $releases in ''|*/) ;; *) releases=$releases/ ;; esac
docker save "mandalia/engine:$v" | gzip -1 > "$out/engine.tar.gz" &
docker save "mandalia/step:$v" | gzip -1 > "$out/step.tar.gz" &
docker save "$db" | gzip -1 > "$out/db.tar.gz" &
wait
cp -r install/. "$out/"; cp -r plugin "$out/"
h() { sha256sum "$out/$1" | cut -d' ' -f1; }
gb=$(du -cb "$out"/*.tar.gz | tail -1 | awk '{printf "%.1f", $1/1e9}')
# One key to a line, which the installers rely on.
V="$v" GB="$gb" RELEASES="$releases" DB="$db" NOTES="${NOTES-$(cat release/notes.txt)}" KEY="$(cat crates/engine/release-key.pub)" \
ENGINE_SUM="$(h engine.tar.gz)" STEP_SUM="$(h step.tar.gz)" DB_SUM="$(h db.tar.gz)" COMPOSE_SUM="$(h compose.yaml)" \
node -e '
const e = process.env;
console.log(JSON.stringify({
  version: e.V, gigabytes: Number(e.GB), releases: e.RELEASES, notes: e.NOTES.trim(), key: e.KEY.trim(),
  engine: "mandalia/engine:" + e.V, step: "mandalia/step:" + e.V, db: e.DB,
  engine_sha256: e.ENGINE_SUM, step_sha256: e.STEP_SUM, db_sha256: e.DB_SUM, compose_sha256: e.COMPOSE_SUM,
}, null, 2));
' > "$out/release.json"
ls -la "$out"
