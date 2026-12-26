#!/bin/sh
# Makes a finished release public on GitHub: release/publish.sh [dist/mandalia-<version>]
# You run it yourself, signed in with GitHub's program (gh auth login). It only adds a release with
# the finished files. It never sends code or branches, and never changes who can see the repository.
set -e
here=$(cd "$(dirname "$0")" && pwd)
stop() { echo "$1" >&2; exit 1; }
v=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../Cargo.toml" | head -1)
out=${1:-$here/../dist/mandalia-$v}
[ -f "$out/release.json" ] || stop "There is no release in $out. Build one first: sh release/update.sh"
v=$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' "$out/release.json")
repo=$(node "$here/sign.mjs" check "$out")
command -v gh >/dev/null 2>&1 || stop "GitHub's program gh is missing. Install it from https://cli.github.com, then run: gh auth login"
gh auth status >/dev/null 2>&1 || stop "You are not signed in to GitHub. Run: gh auth login"
seen=$(gh repo view "$repo" --json visibility --jq .visibility) || stop "GitHub does not show you the repository $repo."
[ "$seen" = PUBLIC ] || stop "The repository $repo is not public, so nobody could download from it. Nothing was uploaded."
node "$here/sign.mjs" sign "$out"
node "$here/sign.mjs" verify "$out"

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
tar -czf "$tmp/plugin.tar.gz" -C "$out" plugin
set -- "$tmp/plugin.tar.gz"
for f in "$out"/*; do [ ! -f "$f" ] || set -- "$@" "$f"; done

echo "Version $v becomes public at https://github.com/$repo/releases. Anyone can download these files:"
for f in "$@"; do printf '  %-20s %s bytes\n' "$(basename "$f")" "$(wc -c < "$f" | tr -d ' ')"; done
echo "GitHub marks it with the tag v$v on the code that is already in the repository. No code is sent."
echo "What people read about it:"
node -e 'console.log(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).notes)' "$out/release.json" | sed 's/^/  /'
printf 'Make this public? (y/n) '; read -r answer || answer=
case $answer in [yY]*) ;; *) echo "Nothing was uploaded."; exit 0 ;; esac
node -e 'process.stdout.write(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).notes)' "$out/release.json" > "$tmp/notes"
gh release create "v$v" --repo "$repo" --latest --title "mandalia $v" --notes-file "$tmp/notes" "$@"
echo "Version $v is out."
