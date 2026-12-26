#!/bin/sh
# Removes mandalia: everything it added, and nothing else. Your products folder always stays.
root=$(cd "$(dirname "$0")" && pwd)
record="$root/installed.txt"
[ -f "$record" ] && [ -f "$root/.env" ] || { echo "mandalia is not installed here."; exit 0; }
name=$(sed -n 's/^NAME=//p' "$root/.env")
echo "This removes mandalia, its tickets, and the data saved inside your products."
echo "Your products folder stays: $(sed -n 's/^PRODUCTS=//p' "$root/.env")"
ask() { [ -n "${YES:-}" ] && return 0; printf '%s (y/n) ' "$1"; read -r a; case $a in [yY]*) return 0 ;; *) echo "Nothing was removed."; exit 0 ;; esac; }
ask "Remove mandalia?"
file=$(docker exec "$name-engine" mandalia backup --json 2>/dev/null | sed -n 's/.*"file": "\([^"]*\)".*/\1/p')
if [ -n "$file" ]; then
  mkdir -p "$HOME/Documents"
  docker cp "$name-engine:/data/backups/$file" "$HOME/Documents/$file" >/dev/null 2>&1 && echo "A last backup is in your Documents folder: $file"
else
  ask "No last backup could be made. Remove mandalia all the same?"
fi
# Only what carries this installation's own label.
mine="label=mandalia.name=$name"
for id in $(docker ps -aq --filter "$mine"); do docker rm -f "$id" >/dev/null; done
for id in $(docker network ls -q --filter "$mine"); do docker network rm "$id" >/dev/null; done
for id in $(docker volume ls -q --filter "$mine"); do docker volume rm "$id" >/dev/null; done
# Claude Code, its sign-in and the package cache, by name.
for v in programs claude cache; do docker volume rm "$name-$v" >/dev/null 2>&1; done
while read -r kind what; do
  case $kind in
    plugin) claude plugin uninstall mandalia@mandalia >/dev/null 2>&1; claude plugin marketplace remove mandalia >/dev/null 2>&1 ;;
    line) grep -vF "$root/bin" "$what" > "$root/rest"; cat "$root/rest" > "$what" ;;
    app) rm -rf "$what" ;;
    program) echo "$what was installed for mandalia and is still there, in case you use it." ;;
  esac
done < "$record"
rm -rf "$root"
echo "mandalia is gone. Its Claude sign-in was deleted from this computer; to end it at Claude too, look under https://claude.ai/settings."
