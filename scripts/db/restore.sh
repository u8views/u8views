#!/bin/sh
# Prints the SQL that replaces the data of a database with a dump of `just db-backup`; `just db-restore` pipes it into psql.
#   restore.sh --check <dump>   only checks that the dump is complete
#   restore.sh <dump>           checks and prints
# A file that was cut off (a full disk, a broken copy) is refused before anything is dropped, and all of it is one transaction: after
# an error the old data is still there (psql runs with ON_ERROR_STOP and leaves without the COMMIT).
set -eu

check=FALSE
if [ "${1:-}" = "--check" ]; then
    check=TRUE
    shift
fi
dump="${1:?usage: restore.sh [--check] <dump>}"
[ -r "$dump" ] || { echo "No such dump: $dump" >&2; exit 1; }
tail -n 20 -- "$dump" | grep -q -- '^-- PostgreSQL database dump complete' || {
    echo "The dump is incomplete (no \"dump complete\" line at its end), nothing was changed: $dump" >&2
    exit 1
}
[ "$check" = FALSE ] || exit 0

echo "BEGIN;"
echo "SET LOCAL client_min_messages = warning;"
echo "SET LOCAL lock_timeout = '15s';"
echo "DROP SCHEMA public CASCADE;"
echo "CREATE SCHEMA public;"
cat -- "$dump"
echo "COMMIT;"
