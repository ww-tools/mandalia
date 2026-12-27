#!/bin/sh
# Installs, repairs or updates mandalia on a Mac. Safe to run again at any time: sh install.sh
set -eu
name=${NAME:-mandalia} port=${PORT:-7700} products=${PRODUCTS:-$HOME/mandalia} yes=${YES:-}
here=$(cd "$(dirname "$0")" && pwd) root="$HOME/.$name"
record="$root/installed.txt" envfile="$root/.env"
stop() { printf '\n%s\n' "$1" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }
# Each change is written down before it is made, so that removing mandalia can take it back.
note() { grep -qxF "$1" "$record" 2>/dev/null || echo "$1" >> "$record"; }
field() { sed -n "s/^ *\"$1\": *\"\{0,1\}\([^\",]*\).*/\1/p" "$here/release.json" | head -1; }
sum() { if has shasum; then shasum -a 256 "$1"; else sha256sum "$1"; fi | cut -d' ' -f1; }

# ---- Look first, change nothing ----
echo "mandalia $(field version)"
free=$(df -Pk "$HOME" | awk 'NR==2 {print int($4/1048576)}')
[ "$free" -ge 15 ] || stop "mandalia needs 15 GB of free space. There is $free GB."
again=; [ ! -f "$envfile" ] || again=1
# What was chosen before stays as it is.
kept() { v=$(sed -n "s/^$1=//p" "$envfile" 2>/dev/null | head -1); echo "${v:-$2}"; }
port=$(kept PORT "$port") products=$(kept PRODUCTS "$products")
need_docker=; has docker || need_docker=1
need_git=; git --version >/dev/null 2>&1 || need_git=1
# The three large parts are downloaded when they do not lie beside this installer.
missing=
for part in engine step db; do [ -f "$here/$part.tar.gz" ] || missing=1; done
echo
echo "This will:"
if [ -n "$need_docker" ]; then
  echo "  - install Docker Desktop (free for personal use and small businesses). Your Mac asks for your password."
  echo "    Its terms: https://www.docker.com/legal/docker-subscription-service-agreement"
fi
[ -z "$need_git" ] || echo "  - install Apple's command line tools, for Git"
[ -z "$missing" ] || echo "  - download mandalia (about $(field gigabytes) GB)"
echo "  - load mandalia into Docker (about $(field gigabytes) GB)"
echo "  - keep your products in $products"
echo "  - add the command '$name', and mandalia to your Applications"
echo "It changes nothing else, and all of it can be removed again."
if [ -n "$yes" ]; then
  [ -z "$need_docker" ] || stop "Docker is not installed, and its terms need your own yes."
else
  printf 'Do you agree? (y/n) '; read -r answer
  case $answer in [yY]*) ;; *) echo "Nothing was changed."; exit 0 ;; esac
fi
mkdir -p "$root/bin"
note "folder $root"

# ---- What is missing ----
if [ -n "$need_docker" ]; then
  [ "$(uname)" = Darwin ] || stop "Install Docker first."
  arch=amd64; [ "$(uname -m)" != arm64 ] || arch=arm64
  dmg=$(mktemp -d)/Docker.dmg
  echo "Downloading Docker Desktop..."
  curl -fsSL -o "$dmg" "https://desktop.docker.com/mac/main/$arch/Docker.dmg"
  hdiutil attach -quiet -nobrowse "$dmg"
  if ! spctl --assess --type execute /Volumes/Docker/Docker.app || ! codesign -dv /Volumes/Docker/Docker.app 2>&1 | grep -q 'TeamIdentifier=9BNSXJN65R'; then
    hdiutil detach -quiet /Volumes/Docker
    stop "The Docker download is not signed by Docker, so it was not run."
  fi
  note "program Docker Desktop"
  sudo /Volumes/Docker/Docker.app/Contents/MacOS/install --accept-license --user="$(id -un)"
  hdiutil detach -quiet /Volumes/Docker
  PATH="$PATH:/usr/local/bin"
fi
if [ -n "$need_git" ]; then
  xcode-select --install || true
  stop "A window has opened to install Apple's tools. When that is finished, run this again."
fi
if ! docker version >/dev/null 2>&1; then
  echo "Starting Docker..."
  open -a Docker 2>/dev/null || true
  i=0
  until docker version >/dev/null 2>&1; do
    i=$((i + 1)); [ $i -lt 90 ] || stop "Docker did not start. Open Docker Desktop once, then run this again."
    sleep 2
  done
fi

# ---- mandalia itself ----
# Where this version's parts lie. "latest" would give an older download the parts of a newer version.
from=$(field releases)
case $from in */releases/latest/download/) from=${from%latest/download/}download/v$(field version)/ ;; esac
# A part gets its own name only when it is complete and right, so a later run can rely on it.
fetch() {
  file="$here/$1.tar.gz"
  echo "Downloading part $1..."
  if [ -z "$from" ] || ! curl -fL --progress-bar -o "$file.part" "$from$1.tar.gz"; then
    rm -f "$file.part"
    stop "$1.tar.gz could not be downloaded. Check the internet connection, then run this again."
  fi
  if [ "$(sum "$file.part")" != "$(field "$1_sha256")" ]; then
    rm -f "$file.part"
    stop "The download of $1.tar.gz is damaged and was removed. Check the internet connection, then run this again."
  fi
  mv "$file.part" "$file"
}
for part in engine step db; do
  [ -f "$here/$part.tar.gz" ] || fetch "$part"
  echo "Loading part $part..."
  [ "$(sum "$here/$part.tar.gz")" = "$(field "${part}_sha256")" ] || stop "The file $part.tar.gz is damaged. Get mandalia again."
  docker load -q -i "$here/$part.tar.gz" >/dev/null
done
password=$(kept DB_PASSWORD "$(od -An -tx1 -N24 /dev/urandom | tr -d ' \n')")
mkdir -p "$products"
# Where newer versions are looked for. A release that does not say keeps what was there.
releases=$(field releases)
[ -n "$releases" ] || releases=$(kept RELEASES "")
if [ -n "$again" ]; then
  echo "Saving a backup first..."
  docker exec "$name-engine" mandalia backup >/dev/null 2>&1 || echo "  mandalia is not running, so there is no new backup."
  cp "$envfile" "$envfile.before"
  rm -f "$root/compose.yaml.before"
  [ ! -f "$root/compose.yaml" ] || cp "$root/compose.yaml" "$root/compose.yaml.before"
fi
note "docker $name"
(umask 077; cat > "$envfile" <<EOF
NAME=$name
PORT=$port
PRODUCTS=$products
DB_PASSWORD=$password
ENGINE_IMAGE=$(field engine)
STEP_IMAGE=$(field step)
DB_IMAGE=$(field db)
RELEASES=$releases
EOF
)
cp "$here/compose.yaml" "$here/uninstall.sh" "$root/"
# Compose takes a variable of the shell before the one in .env, so it gets none of ours. WSL always sets NAME.
start() { (unset NAME PORT PRODUCTS DB_PASSWORD ENGINE_IMAGE STEP_IMAGE DB_IMAGE RELEASES MANDALIA_FOLDER; docker compose -f "$root/compose.yaml" --env-file "$envfile" up -d >/dev/null 2>&1) || true; }
answers() {
  i=0
  until docker exec "$name-engine" mandalia status >/dev/null 2>&1; do i=$((i + 1)); [ $i -lt 60 ] || return 1; sleep 1; done
}
echo "Starting mandalia..."
# An update has its networks already, and a new version that cannot run is put back below.
docker run --rm --label "mandalia.name=$name" -v /var/run/docker.sock:/var/run/docker.sock -e "MANDALIA_NAME=$name" "$(field engine)" networks || [ -n "$again" ] ||
  stop "mandalia did not start. The lines above say why."
start
if ! answers; then
  if [ -n "$again" ]; then
    echo "The new version did not start, so the one before is put back..."
    cp "$envfile.before" "$envfile"
    [ ! -f "$root/compose.yaml.before" ] || cp "$root/compose.yaml.before" "$root/compose.yaml"
    start
    if answers; then stop "mandalia runs again as it was before. Nothing was lost."; fi
  fi
  docker logs --tail 20 "$name-engine"
  stop "mandalia did not start. The lines above say why."
fi

# ---- The command, the application and the plugin ----
cat > "$root/bin/$name" <<EOF
#!/bin/sh
case "\${1:-}" in
  open)
    docker version >/dev/null 2>&1 || open -a Docker
    until link=\$(docker exec $name-engine mandalia open 2>/dev/null); do sleep 1; done
    if [ "\$(uname)" = Darwin ]; then open "\$link"; else echo "\$link"; fi ;;
  uninstall) exec sh "$root/uninstall.sh" ;;
  *) exec docker exec $name-engine mandalia "\$@" ;;
esac
EOF
chmod +x "$root/bin/$name"
line="export PATH=\"\$PATH:$root/bin\""
for rc in "$HOME/.zprofile" "$HOME/.bash_profile"; do
  [ -f "$rc" ] || [ "$rc" = "$HOME/.zprofile" ] || continue
  grep -qxF "$line" "$rc" 2>/dev/null || { note "line $rc"; echo "$line" >> "$rc"; }
done
if [ "$(uname)" = Darwin ]; then
  app="$HOME/Applications/$name.app"
  note "app $app"
  mkdir -p "$app/Contents/MacOS"
  printf '#!/bin/sh\nPATH="$PATH:/usr/local/bin:/opt/homebrew/bin" exec "%s" open\n' "$root/bin/$name" > "$app/Contents/MacOS/$name"
  chmod +x "$app/Contents/MacOS/$name"
  cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleIdentifier</key><string>local.$name</string>
</dict></plist>
EOF
fi
if has claude && [ "$name" = mandalia ]; then
  rm -rf "$root/plugin"; cp -r "$here/plugin" "$root/plugin"
  note "plugin mandalia"
  claude plugin marketplace add "$root/plugin" >/dev/null 2>&1 || true
  claude plugin install mandalia@mandalia >/dev/null 2>&1 || echo "The Claude Code plugin could not be added. Everything else works."
fi
echo
echo "mandalia is ready. Open it from your Applications, or type this in a new terminal: $name open"
[ -n "${NO_OPEN:-}" ] || "$root/bin/$name" open
