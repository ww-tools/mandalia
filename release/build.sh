#!/bin/sh
# Builds what a person downloads: release/build.sh  ->  dist/mandalia-<version>/
set -e
cd "$(dirname "$0")/.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=dist/mandalia-$v; rm -rf "$out"; mkdir -p "$out"
docker build -q -t mandalia-toolchain -f images/toolchain.Dockerfile images >/dev/null
docker build -q -t "mandalia/step:$v" -f images/step/Dockerfile . >/dev/null
# For work on mandalia itself, on this computer only. It is not part of the release.
docker build -q -t "mandalia/step-rust:$v" --build-arg "STEP=mandalia/step:$v" -f images/step-rust.Dockerfile . >/dev/null
docker build -q -t "mandalia/engine:$v" -f images/engine.Dockerfile . >/dev/null
db=postgres:18.7-trixie
docker save "mandalia/engine:$v" | gzip -1 > "$out/engine.tar.gz" &
docker save "mandalia/step:$v" | gzip -1 > "$out/step.tar.gz" &
docker save "$db" | gzip -1 > "$out/db.tar.gz" &
wait
cp -r install/. "$out/"; cp -r plugin "$out/"
h() { sha256sum "$out/$1" | cut -d' ' -f1; }
gb=$(du -cb "$out"/*.tar.gz | tail -1 | awk '{printf "%.1f", $1/1e9}')
cat > "$out/release.json" <<EOF
{
  "version": "$v",
  "gigabytes": $gb,
  "engine": "mandalia/engine:$v",
  "step": "mandalia/step:$v",
  "db": "$db",
  "engine_sha256": "$(h engine.tar.gz)",
  "step_sha256": "$(h step.tar.gz)",
  "db_sha256": "$(h db.tar.gz)"
}
EOF
ls -la "$out"
