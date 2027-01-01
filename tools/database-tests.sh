#!/bin/sh
# The database tests of the store and the engine, against a PostgreSQL of their own that is gone afterwards.
#   sh tools/database-tests.sh            in a container beside cargo's; without Docker, as --sealed
#   sh tools/database-tests.sh --sealed   with the programs of the npm packages @embedded-postgres/<processor>
# A word after that runs only the tests whose names hold it.
# A second word runs only the tests whose names hold it.
cd "$(dirname "$0")/.." || exit 1
export MSYS_NO_PATHCONV=1
# Never the database of a real mandalia.
unset DATABASE_URL TEST_DATABASE_URL TEST_OLD_MIGRATIONS
tmp= bin= name=
cleanup() {
  [ -z "$name" ] || docker rm -f -v "$name" >/dev/null 2>&1
  [ -z "$bin" ] || [ ! -f "$tmp/data/postmaster.pid" ] || "$bin/pg_ctl" -D "$tmp/data" -m immediate -w stop >/dev/null 2>&1
  [ -z "$tmp" ] || rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
fail() { echo "$*"; exit 1; }
# A step keeps only the end of what a check prints, and the names of many failed tests fill that.
# So what tells a fault in a test from one of PostgreSQL comes after them, and is short.
why() {
  echo "The first failures:"; grep -m 3 -A 2 ' panicked at ' "$tmp/out" | cut -c 1-300
  [ -z "$name" ] || docker logs "$name" > "$tmp/log" 2>&1
  echo "From PostgreSQL's log:"; grep -E 'FATAL|PANIC|terminated|shutdown|could not (fork|write|extend|resize)' "$tmp/log" | tail -n 5 | cut -c 1-300
}

sealed=; if [ "$1" = --sealed ]; then sealed=1; shift; else command -v docker >/dev/null || sealed=1; fi
# What cargo's container reads has to lie in this folder.
if [ -n "$sealed" ]; then tmp=$(mktemp -d); else tmp=$(mktemp -d .database-tests.XXXXXX); fi
[ -n "$tmp" ] || fail "No temporary folder could be made."

# The migrations as the last release had them, to start from what people have now.
for at in main origin/main HEAD; do git rev-parse -q --verify "$at^{commit}" >/dev/null 2>&1 && break; done
release=$(git log "$at" --format='%H %s' 2>/dev/null | grep -E '^[0-9a-f]+ Version [0-9]+\.[0-9]+\.[0-9]+$' | head -n 1 | cut -d' ' -f1)
old=
if [ -n "$release" ]; then
  old=$tmp/old; mkdir "$old"
  files=$(git ls-tree --name-only "$release" crates/store/migrations/) && [ -n "$files" ] || fail "The migrations of the last release could not be listed."
  for f in $files; do git show "$release:$f" > "$old/${f##*/}" || fail "$f of the last release could not be read."; done
else
  echo 'Left out: updating the database of the last release, for the history has no commit named "Version x.y.z".'
fi

if [ -n "$sealed" ]; then
  for d in web/node_modules/@embedded-postgres/*/native/bin; do [ -x "$d/initdb" ] && bin=$PWD/$d; done
  [ -n "$bin" ] || fail "PostgreSQL cannot start: it is not installed. Run: (cd web && npm ci)"
  # The package's library names are links that its install script makes, and npm may skip that.
  mkdir "$tmp/lib"
  node -e 'const fs=require("fs"),path=require("path"),[pkg,to]=process.argv.slice(1),list=path.join(pkg,"native/pg-symlinks.json")
    if(fs.existsSync(list))for(const l of require(list))if(path.dirname(l.target)==="native/lib")fs.symlinkSync(path.join(pkg,l.source),path.join(to,path.basename(l.target)))' "${bin%/native/bin}" "$tmp/lib" ||
    fail "PostgreSQL cannot start: its libraries could not be linked."
  export LD_LIBRARY_PATH="$tmp/lib:${bin%/bin}/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  password=$$$(date +%s)
  echo "$password" > "$tmp/password"
  "$bin/initdb" -D "$tmp/data" -U postgres --pwfile="$tmp/password" --auth=scram-sha-256 --encoding=UTF8 --locale=C --no-sync > "$tmp/log" 2>&1 ||
    { cat "$tmp/log"; fail "PostgreSQL cannot start: its database folder could not be made."; }
  port=$(node -e 'const s=require("net").createServer().listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})')
  "$bin/pg_ctl" -D "$tmp/data" -l "$tmp/log" -w -o "-c listen_addresses=127.0.0.1 -p $port -k '' -c fsync=off" start >/dev/null 2>&1 ||
    { cat "$tmp/log"; fail "PostgreSQL cannot start."; }
  export TEST_DATABASE_URL="postgres://postgres:$password@127.0.0.1:$port/postgres"
  [ -z "$old" ] || export TEST_OLD_MIGRATIONS="$old"
  # The whole workspace, as the check's rust stage builds it: for two crates alone cargo chooses other
  # features and compiles some 35 crates a second time. Every crate but domain has such tests.
  cargo test --workspace -- --ignored "$@" > "$tmp/out" 2>&1
else
  docker build -q -t mandalia-toolchain -f images/toolchain.Dockerfile images >/dev/null || fail "The image that runs cargo could not be built."
  # PostgreSQL refuses to run as root, as cargo does, so it has a container of its own. Cargo's
  # joins that one's network, where the server listens on 127.0.0.1 and nothing is published.
  name=mandalia-database-tests-${tmp##*.}
  docker run -d --name "$name" --label "mandalia.name=$name" -e POSTGRES_HOST_AUTH_METHOD=trust postgres:18.7-trixie -c listen_addresses=127.0.0.1 -c fsync=off >/dev/null ||
    fail "PostgreSQL cannot start: its container could not be made."
  waited=0
  until docker exec "$name" pg_isready -q -h 127.0.0.1 -U postgres >/dev/null 2>&1; do
    waited=$((waited + 1))
    [ "$waited" -lt 60 ] && [ -n "$(docker ps -q -f "name=$name")" ] || { docker logs "$name" 2>&1; fail "PostgreSQL cannot start in its container."; }
    sleep 1
  done
  CARGO_DOCKER_ARGS="${CARGO_DOCKER_ARGS:-} --network container:$name -e TEST_DATABASE_URL=postgres://postgres@127.0.0.1:5432/postgres${old:+ -e TEST_OLD_MIGRATIONS=/src/$old}" \
    sh cargo.sh test --workspace -- --ignored "$@" > "$tmp/out" 2>&1
fi
status=$?
cat "$tmp/out"
if [ "$status" != 0 ]; then
  why
  # A server that is gone fails every test after it, which says nothing about them: once more, with a new one.
  if [ -n "$sealed" ] && ! kill -0 "$(head -n 1 "$tmp/data/postmaster.pid" 2>/dev/null)" 2>/dev/null; then
    echo "PostgreSQL went away during the database tests."
    if [ -z "$DATABASE_TESTS_AGAIN" ]; then
      echo "They run once more, with a new one."
      cleanup
      DATABASE_TESTS_AGAIN=1 exec sh tools/database-tests.sh --sealed "$@"
    fi
  fi
  fail "The database tests failed."
fi
grep -Eq 'test result: ok\. [1-9][0-9]* passed' "$tmp/out" || fail "No database test ran."
