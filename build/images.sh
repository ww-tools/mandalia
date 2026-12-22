#!/bin/sh
# Builds the two images of a release from the program in the source tree. Runs inside the
# build container, with the engine socket, the source at /src and a warm /target:
#   sh build/images.sh OUTPUT-FOLDER
# OUTPUT-FOLDER gets kernel.id and step.id, the ids of the images. The program is built
# offline and the Dockerfiles only copy. The base is pinned by digest; an engine that does not
# have it yet downloads it, which is the one thing that is fetched here.
set -eu
out=${1:?the folder the image ids are written to}
cd "$(dirname "$0")/.."
mkdir -p "$out"
target=x86_64-unknown-linux-musl
cargo build --release --locked --offline --target "$target" -p cli

context=$(mktemp -d)
trap 'rm -rf "$context" "$context.meta"' EXIT
cp "${CARGO_TARGET_DIR:-target}/$target/release/mandalia" "$context/mandalia"
chmod 755 "$context/mandalia"
mkdir "$context/web"
if [ -d web/dist ]; then
    cp -r web/dist/. "$context/web/"
else
    echo "web/dist is not built: the kernel image holds no interface"
fi
chmod -R a+rX "$context/web"

# The id the engine knows an image by: the manifest's digest where the engine keeps images by
# content (containerd), the settings' digest elsewhere.
id_of() {
    for key in containerimage.digest containerimage.config.digest; do
        id=$(sed -n "s/.*\"$key\": *\"\(sha256:[0-9a-f]*\)\".*/\1/p" "$1")
        if [ -n "$id" ] && docker image inspect "$id" >/dev/null 2>&1; then
            echo "$id"
            return
        fi
    done
    echo "the engine does not know the image it has just built" >&2
    return 1
}

for name in kernel step; do
    docker build -q --network none --provenance=false --metadata-file "$context.meta" \
        -f "build/Dockerfile.$name" "$context" >/dev/null
    id=$(id_of "$context.meta")
    printf '%s\n' "$id" >"$out/$name.id"
    echo "$name image $id"
done
