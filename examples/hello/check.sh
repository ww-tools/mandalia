#!/bin/sh
# The check of this sample. It fails when the greeting is broken or a note is empty.
set -eu
said=$(sh greeting.sh friend)
[ "$said" = "hello, friend" ] || { echo "the greeting is wrong: $said"; exit 1; }
for note in work/*.txt; do
    [ -e "$note" ] || continue
    [ -s "$note" ] || { echo "empty note: $note"; exit 1; }
done
echo "the checks passed"
