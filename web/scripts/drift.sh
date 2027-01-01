#!/bin/sh
# The finder of each library among the packages, over mandalia's own parts. Run in web/, where node_modules is:
# on the computer in a sealed step, in a container with the volume of packages otherwise (`check`).
# It ends with 1 when it found no finder or a folder is missing: a look at nothing is not a pass.
bad=0; found=0
for f in node_modules/*/design/drift.mjs; do
  [ -e "$f" ] || continue
  found=1; finder=$(pwd)/$f
  for d in ../web ../template ../crates ../images; do
    # Started inside each: the finder lists everything below where it starts.
    if [ -d "$d" ]; then (cd "$d" && node "$finder") || { echo "in $d, by $f"; bad=1; }; else echo "$d is missing"; bad=1; fi
  done
done
[ $found = 1 ] || { echo "no finder in $(pwd)/node_modules: are the packages there?"; bad=1; }
exit $bad
