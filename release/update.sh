#!/bin/sh
# Puts what is on main onto this computer: every check with the whole-system tests, a release, the installer.
# Runs outside mandalia, because those tests start and stop Docker containers, which no ticket's work may do.
set -e
cd "$(dirname "$0")/.."
[ -z "$(git status --porcelain)" ] || { echo "There are unsaved changes here."; exit 1; }
sh check
release/build.sh
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
echo "Ready. Now run: powershell -ExecutionPolicy Bypass -File dist/mandalia-$v/install.ps1 -Yes -NoOpen"
