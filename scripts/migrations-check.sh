#!/usr/bin/env bash
# Applies the migrations to a scratch database of the local PostgreSQL container and runs the SQL checks in scripts/sql-checks/
# (each is a DO block that fails with ASSERT), after creating the DML-only role of the service in it, and checks in another one that a
# backup can be restored. `just migrations-check` and CI set COMPOSE (the compose command of the environment).
set -euo pipefail
cd "$(dirname "$0")/.."

compose="${COMPOSE:-docker compose}"
db=migrations_check
app_role=u8views_app_check
# the credentials stay inside the container: the user comes from its environment
psql_admin() { $compose exec -T postgres sh -c 'exec psql -q -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" "$@"' sh "$@"; }

psql_admin -d postgres -c "DROP DATABASE IF EXISTS $db" -c "CREATE DATABASE $db"
cleanup() {
    psql_admin -d postgres -c "DROP DATABASE IF EXISTS $db" -c "DROP DATABASE IF EXISTS restore_check" -c "DROP ROLE IF EXISTS $app_role" >/dev/null
}
dump=$(mktemp)
trap 'rm -f "$dump" "$dump".*; cleanup' EXIT

for file in migrations/*.sql; do
    psql_admin -d "$db" < "$file"
done
# the DML-only role of the services (checked by sql-checks/app_role_privileges.sql); a throwaway password, role and database
psql_admin -d "$db" -v "app_role=$app_role" -v app_password=throwaway-check-password-0123456789 < scripts/db/app_role.sql
for file in scripts/sql-checks/*.sql; do
    echo "sql check: $file"
    psql_admin -d "$db" < "$file"
done

# a backup comes back (scripts/db/restore.sh, the flags of `just db-backup`): over old data, with no trace of the role that had the
# grants; a dump that fails in the middle leaves the old data alone (one that is cut off: scripts/tests)
echo "restore check: scripts/db/restore.sh"
restore_db=restore_check
psql_admin -d postgres -c "DROP DATABASE IF EXISTS $restore_db" -c "CREATE DATABASE $restore_db"
psql_admin -d "$restore_db" -c "CREATE TABLE old_data (id INT NOT NULL)"
$compose exec -T postgres sh -c 'exec pg_dump --no-owner --no-privileges -U "$POSTGRES_USER" -d "$1"' sh "$db" > "$dump"
if grep -q "$app_role" "$dump"; then echo "restore check: the dump names the application role" >&2; exit 1; fi
if sed 's/^CREATE TABLE public.sessions /CREATE BROKEN /' "$dump" > "$dump.broken" && scripts/db/restore.sh "$dump.broken" | psql_admin -d "$restore_db" >/dev/null 2>&1; then
    rm -f "$dump.broken"
    echo "restore check: a broken dump must fail" >&2
    exit 1
fi
rm -f "$dump.broken"
psql_admin -d "$restore_db" -c "DO \$\$ BEGIN ASSERT TO_REGCLASS('public.old_data') IS NOT NULL, 'a failed restore must leave the old data'; END \$\$"
scripts/db/restore.sh "$dump" | psql_admin -d "$restore_db" >/dev/null
content() {
    psql_admin -d "$1" -At -c "SELECT (SELECT COUNT(*) FROM profiles), (SELECT SUM(views) FROM profile_hourly_views), (SELECT COUNT(*) FROM pg_constraint WHERE connamespace = 'public'::REGNAMESPACE), (SELECT COUNT(*) FROM pg_indexes WHERE schemaname = 'public'), TO_REGCLASS('public.old_data') IS NULL"
}
[ "$(content "$db")" = "$(content "$restore_db")" ] || { echo "restore check: the restored database differs: $(content "$db") / $(content "$restore_db")" >&2; exit 1; }

echo "migrations check: ok"
