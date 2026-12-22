#!/bin/sh
# Runs inside the build container. Formats, lints, tests, then builds the
# Windows programs and packs them into one file in dist/.
set -eu
cd /src
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -n "$VERSION" ] || { echo "no version found in Cargo.toml" >&2; exit 1; }
WIN=x86_64-pc-windows-gnu

case "${1:-all}" in
  check)
    cargo fmt --all
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy --workspace --all-targets --target $WIN -- -D warnings
    ;;
  test)
    cargo test --workspace
    ;;
  all)
    # A release is refused once a date in stack.toml has passed (ADR 0006 section 5).
    cargo run -q --offline -p xtask -- stack --release --today "${MANDALIA_TODAY:-$(date -u +%F)}"
    cargo fmt --all
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy --workspace --all-targets --target $WIN -- -D warnings
    cargo test --workspace
    cargo build --release --target $WIN -p cli -p shell
    # What the one file carries: the window, the command line, and the web
    # view loader the window needs beside it (Microsoft's, from the crate).
    PAYLOAD=/target/payload
    rm -rf "$PAYLOAD" && mkdir -p "$PAYLOAD"
    cp "/target/$WIN/release/mandalia.exe" "/target/$WIN/release/mandalia-app.exe" "$PAYLOAD/"
    LOADER=$(find "/target/$WIN/release/build" -path '*webview2-com-sys*' -path '*/x64/WebView2Loader.dll' | head -1)
    cp "$LOADER" "$PAYLOAD/"
    MANDALIA_PAYLOAD="$PAYLOAD" cargo build --release --target $WIN --manifest-path crates/onefile/Cargo.toml
    mkdir -p dist
    rm -f dist/*
    NAME="mandalia-$VERSION-windows-x86_64.exe"
    CLI="mandalia-cli-$VERSION-windows-x86_64.exe"
    cp "/target/$WIN/release/mandalia-onefile.exe" "dist/$NAME"
    # The command line by itself, for scripts and unattended setup.
    cp "$PAYLOAD/mandalia.exe" "dist/$CLI"
    (cd dist && sha256sum "$NAME" "$CLI" > SHA256SUMS)
    echo "--- DLLs each program needs. All must be part of Windows, except the loader the file carries ---"
    for f in "dist/$NAME" "$PAYLOAD/mandalia.exe" "$PAYLOAD/mandalia-app.exe"; do
      # Read first: in a pipe a program that could not be read would list no DLL at all.
      headers=$(x86_64-w64-mingw32-objdump -p "$f")
      dlls=$(printf '%s\n' "$headers" | sed -n 's/.*DLL Name: //p' | tr 'A-Z' 'a-z' | sort -u | tr '\n' ' ')
      [ -n "$dlls" ] || { echo "$f: no DLL found in it, so nothing was checked" >&2; exit 1; }
      echo "$(basename "$f"): $dlls"
    done
    ls -l dist
    ;;
esac
