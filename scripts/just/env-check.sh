#!/usr/bin/env bash
# docker-compose.yml reads exactly the variables env.example lists: a variable the compose files read but env.example does not name
# (or the other way round) fails. A commented `# NAME=` line in env.example counts as named (optional variables).
set -euo pipefail
cd "$(dirname "$0")/../.."

# ${NAME}, ${NAME:-default} and the like in the compose files; HOST_UID / HOST_GID come from the justfile, not from the env file
used=$(cat docker-compose.yml docker-compose.development.override.yml docker-compose.shipped.yml \
    | grep -v '^\s*#' | grep -oE '\$\{[A-Z][A-Z0-9_]*' | tr -d '${' | grep -vE '^(HOST_UID|HOST_GID)$' | sort -u)
listed=$(grep -oE '^#? ?[A-Z][A-Z0-9_]*=' env.example | tr -d '# =' | sort -u)

missing=$(comm -23 <(echo "$used") <(echo "$listed") || true)
extra=$(comm -13 <(echo "$used") <(echo "$listed") || true)
# read by the binaries directly, not through compose
extra=$(echo "$extra" | grep -vE '^(DATABASE_APP_URL)$' || true)
status=0
if [ -n "$missing" ]; then echo "read by the compose files, missing in env.example: $(echo $missing)" >&2; status=1; fi
if [ -n "$extra" ]; then echo "listed in env.example, not read by the compose files: $(echo $extra)" >&2; status=1; fi
# the env file generated for a server names every variable of env.example, but the development-only one: a forgotten variable is only a
# warning in the log of the service there (/admin closed to everyone)
generated=$(sed -n '/cat > \.production\.env <<ENV/,/^ *ENV$/p' justfile | grep -oE '^ *#? ?[A-Z][A-Z0-9_]*=' | tr -d '# =' | sort -u)
absent=$(comm -23 <(echo "$listed" | grep -vx 'DEV_GITHUB_USER') <(echo "$generated") || true)
if [ -n "$absent" ]; then echo "in env.example, missing in generate-production-environment-file (justfile): $(echo $absent)" >&2; status=1; fi
[ "$status" -eq 0 ] && echo "env-check: ok"
exit "$status"
