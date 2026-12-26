#!/bin/sh
# Removes a test mandalia and everything it made.
name=$1
[ -n "$name" ] && [ "$name" != mandalia ] || exit 1
docker ps -aq --filter "label=mandalia.name=$name" | xargs -r docker rm -f >/dev/null
docker network ls -q --filter "label=mandalia.name=$name" | xargs -r docker network rm >/dev/null
docker volume ls -q --filter "label=mandalia.name=$name" | xargs -r docker volume rm >/dev/null
