#!/usr/bin/env bash
# The sqlx offline query cache (.sqlx/): applies the migrations to a scratch database, then builds the crate in the app container
# against it. `prepare` makes every query!/query_as! macro write its checked metadata into .sqlx/ (old entries are removed first, so the
# cache never keeps queries that no longer exist; commit the result); `check` fails when .sqlx/ differs from what the macros produce now.
# `just sqlx-prepare` / `just check-sqlx` set COMPOSE; the credentials stay inside the containers.
set -euo pipefail
cd "$(dirname "$0")/.."

mode="${1:-prepare}"
compose="${COMPOSE:-docker compose}"
db=sqlx_prepare
psql_admin() { $compose exec -T postgres sh -c 'exec psql -q -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" "$@"' sh "$@"; }

psql_admin -d postgres -c "DROP DATABASE IF EXISTS $db" -c "CREATE DATABASE $db"
trap 'psql_admin -d postgres -c "DROP DATABASE IF EXISTS $db" >/dev/null' EXIT
for file in migrations/*.sql; do
    psql_admin -d "$db" < "$file"
done

# DATABASE_URL of the container points at the real database; the same URL with the scratch database name. Cargo runs build scripts of
# dependencies: the GitHub credentials are not for them (`scrub_github` in the justfile)
scratch='export DATABASE_URL="${DATABASE_URL%/*}/'$db'"; export SQLX_OFFLINE=false; unset GITHUB_CLIENT_SECRET GITHUB_API_TOKEN'
case "$mode" in
    prepare)
        $compose exec -T app sh -c "$scratch; rm -f .sqlx/query-*.json && touch src/lib.rs && SQLX_OFFLINE_DIR=/workspace/.sqlx cargo check --all-targets"
        echo "sqlx prepare: $(ls .sqlx | wc -l) queries in .sqlx/"
        ;;
    check)
        $compose exec -T app sh -c "$scratch; cargo sqlx prepare --check -- --all-targets"
        ;;
    *) echo "usage: sqlx-prepare.sh [prepare|check]" >&2; exit 1 ;;
esac
