#!/bin/sh
# Fills node_modules from package-lock.json when the list changed or the last filling did not finish.
# Run in web/. The copy of the list lies inside the packages folder, so removing that removes it too.
set -e
kept=node_modules/.filled-from.json
cmp -s package-lock.json "$kept" && exit 0
rm -f "$kept"
npm ci --no-audit --no-fund
mkdir -p node_modules
cp package-lock.json "$kept"
