#!/bin/sh
# Puts what is on main onto this computer: every check with the whole-system tests, a release, the installer.
# Runs outside mandalia, because those tests start and stop Docker containers, which no ticket's work may do.
# release/update.sh [version]: without one, the middle number goes up by one.
set -e
cd "$(dirname "$0")/.."
[ -z "$(git status --porcelain)" ] || { echo "There are unsaved changes here."; exit 1; }
v=${1:-$(node release/version.mjs next)}
files="Cargo.toml Cargo.lock plugin/.claude-plugin/plugin.json"
# Until the new version is committed, any way out puts the three files back.
trap 'git checkout -q -- $files' EXIT
trap 'exit 1' HUP INT TERM
node release/version.mjs set "$v"
sh check || { echo "The check failed. The version is as before."; exit 1; }
git commit -q -m "Version $v" -- $files
trap - EXIT HUP INT TERM
release/build.sh
echo "Ready. Now run: powershell -ExecutionPolicy Bypass -File dist/mandalia-$v/install.ps1 -Yes -NoOpen"
