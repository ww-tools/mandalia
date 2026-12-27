#!/bin/sh
# Puts what is on main onto this computer: every check with the whole-system tests, a release, the installer.
# Runs outside mandalia, because those tests start and stop Docker containers, which no ticket's work may do.
# release/update.sh [version [notes]]: without a version, the middle number goes up by one. A file of
# notes replaces release/notes.txt and is saved with the version.
set -e
cd "$(dirname "$0")/.."
[ -z "$(git status --porcelain)" ] || { echo "There are unsaved changes here."; exit 1; }
v=${1:-$(node release/version.mjs next)}
files="Cargo.toml Cargo.lock plugin/.claude-plugin/plugin.json release/notes.txt"
# Until the new version is committed, any way out puts these files back.
trap 'git checkout -q -- $files' EXIT
trap 'exit 1' HUP INT TERM
node release/version.mjs set "$v"
[ -z "$2" ] || cp "$2" release/notes.txt
sh check || { echo "The check failed. The version is as before."; exit 1; }
git commit -q -m "Version $v" -- $files
made=$(git rev-parse HEAD)
# The folder is clean now, so newer work may arrive in it at any moment. The release is built
# from a copy of exactly this commit, which is removed on every way out.
copy=$(mktemp -d)
trap 'rm -rf "$copy"' EXIT
git clone -q --no-checkout -c core.autocrlf=false . "$copy/source"
git -C "$copy/source" checkout -q --detach "$made"
sh "$copy/source/release/build.sh"
mkdir -p dist
rm -rf "dist/mandalia-$v"
cp -r "$copy/source/dist/mandalia-$v" dist/
echo "Ready. Now run: powershell -ExecutionPolicy Bypass -File dist/mandalia-$v/install.ps1 -Yes -NoOpen"
