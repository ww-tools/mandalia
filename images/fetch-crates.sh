#!/bin/sh
# Downloads the crates of Cargo.lock in the current folder: sh fetch-crates.sh [--locked]
# A download can stall behind Docker's network, and cargo's own retries go on for many minutes. So each try has a
# time limit, far above what a healthy download of all crates takes, and the next one keeps what has arrived.
n=0
until timeout -k 10 180 cargo fetch "$@" --target "$(rustc --print host-tuple)"; do
  n=$((n+1))
  [ $n -lt 5 ] || { echo "The crates could not be downloaded in $n tries." >&2; exit 1; }
  echo "Try $n to download the crates failed or took too long. Trying again." >&2
  sleep 10
done
