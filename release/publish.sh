#!/bin/sh
# Makes a finished release public on GitHub: release/publish.sh [dist/mandalia-<version>]
# You run it yourself, signed in with GitHub's program (gh auth login). It only adds a release with
# the finished files. It never sends code or branches (release/github.mjs does that), and never changes
# who can see the repository.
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
node "$here/setup.mjs" "$out" "$tmp/mandalia-setup.zip"
# The last six are what installed copies update from, so they keep these names.
set -- "$tmp/mandalia-setup.zip"
for f in release.json release.json.sig compose.yaml engine.tar.gz step.tar.gz db.tar.gz; do set -- "$@" "$out/$f"; done
# The page says more than the notes: how to install is for the page only, not for inside mandalia.
node -e '
const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
process.stdout.write(`${r.notes}

## Installing for the first time

1. Download \`mandalia-setup.zip\` below and unpack it. Open the folder \`mandalia-${r.version}\` that comes out.
2. On Windows: double-click \`install.cmd\`.
3. On a Mac: open Terminal, type \`cd \` with a space after it, drag the folder into the window and press Enter. Then run \`sh install.sh\`.

The installer downloads the rest, about ${r.gigabytes} GB.

If you have mandalia already, do not download this: use the button in Settings.
`);
' "$out/release.json" > "$tmp/page"

echo "Version $v becomes public at https://github.com/$repo/releases. Anyone can download these files:"
for f in "$@"; do printf '  %-20s %s bytes\n' "$(basename "$f")" "$(wc -c < "$f" | tr -d ' ')"; done
echo "GitHub marks it with the tag v$v on the code that is already in the repository. This script sends no code; release/github.mjs does."
echo "What people read about it:"
sed 's/^/  /' "$tmp/page"
printf 'Make this public? (y/n) '; read -r answer || answer=
case $answer in [yY]*) ;; *) echo "Nothing was uploaded."; exit 0 ;; esac
gh release create "v$v" --repo "$repo" --latest --title "mandalia $v" --notes-file "$tmp/page" "$@"
echo "Version $v is out."
