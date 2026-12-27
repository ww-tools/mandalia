#!/bin/sh
# Starts a separate mandalia from the working copy, for tests: tests/up.sh NAME PORT [scripted]
# Without the last word it works with real Claude, through the person's own sign-in.
# Everything it makes is named NAME-*, so the person's own is never touched. tests/down.sh NAME removes it.
set -e
export MSYS_NO_PATHCONV=1
name=$1 port=$2 scripted=$3
[ "$name" != mandalia ] || { echo "not on the real one"; exit 1; }
root=$(cd "$(dirname "$0")/.." && (pwd -W 2>/dev/null || pwd))
l="--label mandalia.name=$name"
for v in pg data cache products; do docker volume create $l "$name-$v" >/dev/null; done
docker run --rm $l -v mandalia-build-target:/target:ro -v /var/run/docker.sock:/var/run/docker.sock -e MANDALIA_NAME="$name" \
  --entrypoint /target/debug/mandalia mandalia/engine-base networks core
docker rm -f "$name-engine" "$name-relay" >/dev/null 2>&1 || true
docker inspect "$name-db" >/dev/null 2>&1 || docker run -d --name "$name-db" $l --network "$name-core" -v "$name-pg:/var/lib/postgresql" -e POSTGRES_PASSWORD=test -e POSTGRES_DB=mandalia postgres:18.7-trixie >/dev/null
docker run -d --name "$name-relay" $l -v mandalia-build-target:/target:ro --entrypoint /target/debug/mandalia mandalia/engine-base relay >/dev/null
docker run -d --name "$name-engine" $l --network "$name-core" -p "127.0.0.1:$port:7700" \
  -v mandalia-build-target:/target:ro -v "$root/web/dist:/opt/mandalia/web:ro" -v "$root/template:/opt/mandalia/template:ro" \
  -v "$name-data:/data" -v "$name-products:/products" -v /var/run/docker.sock:/var/run/docker.sock \
  -e DATABASE_URL="postgres://postgres:test@$name-db/mandalia" -e MANDALIA_NAME="$name" -e MANDALIA_PORT="$port" \
  -e MANDALIA_SCRIPTED="${scripted:+1}" -e MANDALIA_CLAUDE_OF="${scripted:-mandalia}" \
  --entrypoint /target/debug/mandalia mandalia/engine-base serve >/dev/null
for i in $(seq 40); do docker exec "$name-engine" /target/debug/mandalia status >/dev/null 2>&1 && exit 0; sleep 0.5; done
docker logs "$name-engine" | tail -20; exit 1
