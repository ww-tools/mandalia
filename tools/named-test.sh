#!/bin/sh
# Passes when a test with this name exists and passes: a Rust test, a unit test of the pages, or a browser test.
name=$1
[ -n "$name" ] || exit 1
export TS_RS_EXPORT_DIR="$PWD/web/src/api/types"
# A sentence may be a database test: its words, joined with _.
words=$(printf %s "$name" | tr 'A-Z' 'a-z' | tr -cs 'a-z0-9' '_' | sed 's/^_//; s/_$//')
if grep -rhB3 "fn $words()" crates/store/tests/database.rs crates/engine/src crates/app/src | grep -q '#\[ignore'; then exec sh tools/database-tests.sh --sealed "$words"; fi
# Or any other Rust test, by the same words.
if grep -rq "fn $words()" crates; then name=$words; fi
case $name in
*[!A-Za-z0-9_:]*) ;;
*) if out=$(cargo test -q -- "$name" 2>&1); then echo "$out" | grep -Eq '[1-9][0-9]* passed' && exit 0; else echo "$out"; exit 1; fi ;;
esac
cd web || exit 1
safe=$(printf %s "$name" | sed 's/[][(){}.*+?^$|\\]/\\&/g')
npx vitest run --reporter=json --outputFile=/tmp/named.json -t "$safe" >/tmp/named.txt 2>&1 && grep -Eq '"numPassedTests":[1-9]' /tmp/named.json && exit 0
npx playwright test -g "$safe" && exit 0
echo "No test named \"$name\" exists and passes."; tail -c 2000 /tmp/named.txt; exit 1
