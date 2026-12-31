#!/usr/bin/env bash
# Refuses to deploy a build to the wrong server: the target of the build (`U8VIEWS_TARGET`: production or staging) and the address
# (`U8VIEWS_NEW_HOST`) are two variables of the laptop, and forgetting one of them would put the staging Caddyfile on the real site
# or the files over somebody else's. The server knows what it is: SITE_HOST in its env file.
#   ship-target.sh <application directory> <production|staging>
# Runs on the server: before anything is copied (scripts/ansible/ship.yml) and before anything is restarted (`just ship-up`).
# Of the env file it reads only SITE_HOST.
set -euo pipefail

dir="${1:?usage: ship-target.sh <directory> <production|staging>}"
target="${2:?usage: ship-target.sh <directory> <production|staging>}"
refuse() { echo "Not deployed: $1" >&2; exit 1; }

case "$target" in
    production | staging) ;;
    *) refuse "the target is \"$target\", production or staging is expected" ;;
esac
# provision.yml makes the directory: without it this is not a server prepared for this project
[ -d "$dir" ] || refuse "there is no $dir on this server: just ansible::provision first, or the address is wrong (U8VIEWS_NEW_HOST)"
if [ ! -e "$dir/.shipped" ]; then
    others=$(ls -A "$dir" | grep -vxE '\.env|\.production\.env' || true)
    [ -z "$others" ] || refuse "$dir has files that just ship did not put there: is the address right (U8VIEWS_NEW_HOST)?"
fi
if [ ! -f "$dir/.env" ]; then
    echo "target=$target (the server has no env file yet, nothing to compare with)"
    exit 0
fi

# as compose reads it: the last one wins, quotes and a comment after the value are dropped, empty means the default
host=$(sed -n 's/^SITE_HOST=//p' "$dir/.env" | tail -n 1 | sed -E 's/[[:space:]]+#.*$//' | tr -d "\"'[:space:]")
host="${host:-u8views.com}"
case "$host" in
    staging.*) server=staging ;;
    *) server=production ;;
esac
[ "$server" = "$target" ] || refuse "this is the $server server (SITE_HOST=$host), the build is for $target (U8VIEWS_TARGET)"
echo "target=$target, SITE_HOST=$host"
