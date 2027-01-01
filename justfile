# u8views task runner. `just` lists the recipes in groups numbered in workflow order (environment -> services -> develop ->
# database -> server); each group says WHERE it runs:
#   local - ...          only on a laptop (ENVIRONMENT=development in the env file); guarded by require-local
#   local + server - ... both; on the server they act on production
#   server - ...         on the production server
#   local -> server      run on the laptop, act on the server over ssh
# Locally cargo runs inside the `app` container (docker compose exec), never on the host: dependencies run build scripts. The
# service is a binary started inside it. On the server nothing is built: the service is a container running the binary shipped from
# the laptop (`just ship`). `just --show <recipe>` prints one recipe. Claude Code may run only the recipes listed in .claude/settings.json.

mod ansible

set shell := ["bash", "-euo", "pipefail", "-c"]
set ignore-comments
set dotenv-load := false

export HOST_UID := `id -u`
export HOST_GID := `id -g`

# ─── Guards and settings ──────────────────────────────────

# The env file the stack reads (git-ignored): `.env`; U8VIEWS_ENV_FILE=env.example uses the reference values (CI, a check without .env)
env_file := env("U8VIEWS_ENV_FILE", ".env")

# Guard for local-only recipes: only when the env file says ENVIRONMENT=development. Fail-closed: a missing file, a missing variable
# or any other value (production, a typo) refuses.
[private]
require-local:
    #!/usr/bin/env bash
    env=$(grep -E '^ENVIRONMENT=' "{{env_file}}" 2>/dev/null | cut -d= -f2- | tr -d "\"'" || true)
    if [ "$env" != "development" ]; then
        echo "Local only: ENVIRONMENT=\"${env:-not set}\" in {{env_file}}, development is required." >&2
        exit 1
    fi

# Guard for recipes that can drop or overwrite data and are also meant for the server (db-restore): locally they run as is; anywhere
# else (production, a missing file, a typo: fail-closed) they refuse unless the call carries --skip-production-warning:
#   just db-restore <dump> --skip-production-warning
[private]
require-production-ack recipe flags:
    #!/usr/bin/env bash
    env=$(grep -E '^ENVIRONMENT=' "{{env_file}}" 2>/dev/null | cut -d= -f2- | tr -d "\"'" || true)
    [ "$env" = "development" ] && exit 0
    for flag in {{flags}}; do
        if [ "$flag" = "--skip-production-warning" ]; then
            echo "ENVIRONMENT=\"${env:-not set}\": {{recipe}} changes data on this server, confirmed by the flag." >&2
            exit 0
        fi
    done
    echo "{{recipe}} can delete or overwrite data, and ENVIRONMENT=\"${env:-not set}\" here is not development." >&2
    echo "  Run just db-backup first; if it really is needed here: just {{recipe}} ... --skip-production-warning" >&2
    exit 1

# Guard for demo data (db-seed): locally it runs as is; on a server only when SITE_HOST of the env file is a staging host (`staging.…`) AND
# the call carries --skip-production-warning. ENVIRONMENT is production on staging too, so the host is what tells the two apart:
# the real site never gets demo profiles, flag or not. Fail-closed: a missing file or variable refuses.
[private]
require-demo-data recipe flags:
    #!/usr/bin/env bash
    env=$(grep -E '^ENVIRONMENT=' "{{env_file}}" 2>/dev/null | cut -d= -f2- | tr -d "\"'" || true)
    [ "$env" = "development" ] && exit 0
    host=$(grep -E '^SITE_HOST=' "{{env_file}}" 2>/dev/null | cut -d= -f2- | tr -d "\"'" || true)
    case "$host" in
        staging.*) ;;
        *)
            echo "{{recipe}} puts demo profiles in the database: only locally or on staging (SITE_HOST=staging.…), here SITE_HOST=\"${host:-not set}\"." >&2
            exit 1
            ;;
    esac
    for flag in {{flags}}; do
        if [ "$flag" = "--skip-production-warning" ]; then
            echo "staging ($host): {{recipe}} replaces the demo profiles and octocat, confirmed by the flag." >&2
            exit 0
        fi
    done
    echo "{{recipe}} replaces the profile octocat and every demo-* profile on $host. Run just db-backup first, then: just {{recipe}} --skip-production-warning" >&2
    exit 1

# Guard for server-only recipes (ship-up and the others): only when the env file says ENVIRONMENT=production (fail-closed)
[private]
require-server:
    #!/usr/bin/env bash
    env=$(grep -E '^ENVIRONMENT=' "{{env_file}}" 2>/dev/null | cut -d= -f2- | tr -d "\"'" || true)
    if [ "$env" != "production" ]; then
        echo "Server only: ENVIRONMENT=\"${env:-not set}\" in {{env_file}}, production is required. From the laptop: just ship, then just ship-restart" >&2
        exit 1
    fi

# ENVIRONMENT must be development or production; a missing file or a typo refuses (fail-closed)
[private]
require-env:
    #!/usr/bin/env bash
    case "{{environment}}" in
        development|production) echo "ENVIRONMENT={{environment}}" ;;
        *)
            if [ ! -f "{{env_file}}" ]; then
                echo "There is no {{env_file}}. Locally: just env-init-dev; on the server: just env-init-prod." >&2
            else
                echo "ENVIRONMENT=\"{{environment}}\" in {{env_file}}: development or production is required." >&2
            fi
            exit 1
            ;;
    esac

# Long-running binaries that start / stop / restart manage. Production runs the same ones as compose services of the same names.
services := "mainserver"
core_services := "mainserver"

[private]
require-service name:
    @echo " {{services}} " | grep -q " {{name}} " || { echo "Unknown service \"{{name}}\"; known: {{services}}" >&2; exit 1; }

# Parallel rustc jobs for container builds: fewer jobs = less CPU load and heat. Override per call: CARGO_JOBS=4 just app-build
cargo_jobs := env("CARGO_JOBS", "4")

# Build profile for the per-binary recipes: debug locally (much faster to build), release everywhere else.
environment := `grep -E '^ENVIRONMENT=' "${U8VIEWS_ENV_FILE:-.env}" 2>/dev/null | cut -d= -f2- | tr -d "\"'" || true`
build_profile := if environment == "development" { "debug" } else { "release" }
release_flag := if environment == "development" { "" } else { "--release" }

# Compose files and profile follow ENVIRONMENT: development adds the override (local Caddyfile, postgres port) and the `app` build
# container (profile dev); anything else is production: the service from the shipped binaries (profile runtime).
compose := if environment == "development" {
    "docker compose -f docker-compose.yml -f docker-compose.development.override.yml --env-file " + env_file + " --profile dev"
} else {
    "docker compose -f docker-compose.yml" + (if path_exists(".shipped") == "true" { " -f docker-compose.shipped.yml" } else { "" }) + " --env-file " + env_file + " --profile runtime"
}

# cargo in the container, and the same with the credentials unset, so build scripts and proc-macros of dependencies do not find them in
# their environment: every cargo command runs with `scrub` (queries are checked against .sqlx, not a live database); only the tests, which
# need the database, run with `scrub_github`. The container itself still has the variables (the service runs in it): this is a guard
# against a careless dependency, not a sandbox. scripts/tests checks that no secret and no cargo command is forgotten.
app := compose + " exec -T app"
scrub_github := "env -u GITHUB_CLIENT_SECRET -u GITHUB_API_TOKEN"
scrub := scrub_github + " -u DATABASE_URL -u DATABASE_APP_URL -u POSTGRES_APP_PASSWORD"

# The server for the recipes run from the laptop. The host: U8VIEWS_NEW_HOST (the same variable the Ansible inventory reads), default u8views.com
server := env("U8VIEWS_SERVER", "deploy@" + env("U8VIEWS_NEW_HOST", "u8views.com"))
server_dir := "/var/www/u8views"
# psql for scripts and one-off statements against this environment's DB, inside the postgres container (it knows the credentials):
# -X never reads ~/.psqlrc, ON_ERROR_STOP stops at the first error
# The SQL goes in on stdin (`echo '…' | {{psql_script}}` or `< file`): the command ends with a closing quote, so a trailing `-c '…'` would
# reach `sh`, not psql, and psql would wait for input from the terminal.
psql_script := compose + " exec -T postgres sh -c 'exec psql -X -U \"$POSTGRES_USER\" -d \"$POSTGRES_DB\" -v ON_ERROR_STOP=1'"

[private]
default:
    @just --list --unsorted

# ─── 1 environment · local + server ──────────────────────
# ENVIRONMENT in the env file picks the compose files (see `compose`). First run: `just env-init-dev` locally, `just env-init-prod`
# on the server; then `just env-up`, `just restart-all`.

# [local] Copy env.example to the env file if there is none yet
[group('1 environment · local + server')]
env-init-dev:
    @if [ ! -f "{{env_file}}" ]; then cp env.example "{{env_file}}" && echo "{{env_file}} <- env.example"; else echo "{{env_file}} exists, not touching it"; fi

# Start the stack for the environment. Development: everything (the `app` build container, postgres, caddy). Production: postgres and
# caddy only; the service comes with `just restart-all` / `just ship-restart`, after the migrations
[group('1 environment · local + server')]
env-up: require-env
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p logs
    if [ "{{environment}}" = development ]; then
        {{compose}} up -d --build
    else
        {{compose}} up -d postgres caddy
    fi

# What is running: containers, the service (pid / container state), mainserver /healthz
[group('1 environment · local + server')]
status:
    #!/usr/bin/env bash
    {{compose}} ps --format 'table {{{{.Name}}\t{{{{.Status}}'
    echo
    for s in {{services}}; do
        if [ "{{environment}}" != development ]; then
            printf '%-12s %s\n' "$s" "$(docker inspect -f '{{{{.State.Status}}{{{{if .State.Health}} ({{{{.State.Health.Status}}){{{{end}}, restarts {{{{.RestartCount}}' "u8views_$s" 2>&1)"
            continue
        fi
        pid=$({{app}} pgrep -f "target/(debug|release)/$s( |$)" 2>/dev/null | tr -d '\r' | head -1 || true)
        if [ -n "$pid" ]; then
            printf '%-12s running, pid %s\n' "$s" "$pid"
        elif [ -s "logs/$s.log" ]; then
            # stopped: the last line of its log usually says why (just log <service>)
            printf '%-12s stopped: %s\n' "$s" "$(grep -v '^\s*$' "logs/$s.log" | tail -1 | cut -c1-90)"
        else
            printf '%-12s stopped\n' "$s"
        fi
    done
    echo
    # 127.0.0.1, not localhost: busybox wget tries ::1 first, mainserver listens on IPv4
    where={{ if environment == "development" { "app" } else { "mainserver" } }}
    if body=$({{compose}} exec -T "$where" wget -qO- "http://127.0.0.1:8080/healthz" 2>&1); then
        printf '%-10s ok %s\n' "/healthz" "$(echo "$body" | head -c 100)"
    else
        printf '%-10s FAIL %s\n' "/healthz" "$(echo "$body" | head -c 100)"
    fi

# Follow the logs of the whole stack
[group('1 environment · local + server')]
logs: require-env
    {{compose}} logs -f

# sh in the app container
[group('1 environment · local + server')]
shell: require-local
    {{compose}} exec app sh

# docker-compose.yml reads exactly the variables env.example lists (part of verify)
[group('1 environment · local + server')]
env-check:
    bash scripts/just/env-check.sh

# Stop the stack; volumes (the database) stay. To wipe the local database: just db-reset
[group('1 environment · local + server')]
env-down: require-env
    {{compose}} down

# ─── 2 services · local + server ─────────────────────────
# Locally: cargo binaries inside `app` (debug), output in logs/<service>.log. Production: a compose service running the shipped
# binary; Docker restarts it after a crash or a reboot and keeps its logs (rotated: x-logging in docker-compose.yml); nothing is
# built on the server. Services: mainserver.

# Build and restart the core services (mainserver): after env-up, a pull or a branch switch; production: recreate them from the deployed binaries
[group('2 services · local + server')]
restart-all:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "{{environment}}" = development ]; then
        just app-up
        {{app}} {{scrub}} cargo build -j {{cargo_jobs}} {{release_flag}} --locked $(for s in {{core_services}}; do printf -- '--bin %s ' "$s"; done)
        for s in {{core_services}}; do just stop "$s"; just start "$s"; done
    else
        {{compose}} up -d --no-deps --force-recreate {{core_services}}
    fi
    sleep 2
    just status

# Build, stop and start a service: just restart mainserver
[group('2 services · local + server')]
restart name: (require-service name) (bin-build name) (stop name) (start name)

# Start a service in the background (locally the output is appended to logs/<name>.log): just start mainserver
[group('2 services · local + server')]
start name: (require-service name)
    {{ if environment == "development" { compose + " exec -d app sh -c 'mkdir -p logs && exec /target/" + build_profile + "/" + name + " >> logs/" + name + ".log 2>&1'" } else { compose + " up -d --no-deps " + name } }}

# Stop a service: just stop mainserver
[group('2 services · local + server')]
stop name: (require-service name)
    {{ if environment == "development" { compose + " exec -T app pkill -f \"target/(debug|release)/" + name + "( |$)\" || echo \"" + name + " already stopped\"" } else { compose + " stop " + name } }}
    {{ if environment == "development" { compose + " exec -T app sh -c 'for i in $(seq 1 100); do pgrep -f \"target/(debug|release)/" + name + "( |\\$)\" >/dev/null || exit 0; sleep 0.1; done; echo \"" + name + " did not exit within 10 s\" >&2; exit 1'" } else { "true" } }}

# Stop every service
[group('2 services · local + server')]
stop-all:
    #!/usr/bin/env bash
    for s in {{services}}; do just stop "$s"; done

# Follow a service's log (locally logs/<name>.log, written by start; production: docker logs): just log mainserver; just log mainserver 500
[group('2 services · local + server')]
log name lines='100': (require-service name)
    {{ if environment == "development" { "tail -n " + lines + " -F logs/" + name + ".log" } else { compose + " logs -f --tail " + lines + " " + name } }}

# Build and run a binary in the foreground (development): just run; just run mainserver
[group('2 services · local + server')]
run name='mainserver' *args: (require-service name) require-local (bin-build name)
    {{compose}} exec app /target/{{build_profile}}/{{name}} {{args}}

# One binary: just bin-build mainserver (production: nothing to build, the shipped directory has the binaries)
[group('2 services · local + server')]
bin-build name:
    {{ if environment == "development" { "just app-up && " + app + " " + scrub + " cargo build -j " + cargo_jobs + " " + release_flag + " --locked --bin " + name } else { "true" } }}

# All binaries, release (--locked: fails instead of resolving other versions than Cargo.lock); local only
[group('2 services · local + server')]
app-build: require-local app-up
    {{app}} {{scrub}} cargo build -j {{cargo_jobs}} --release --locked

# ─── 3 develop · local ───────────────────────────────────
# The daily loop: fmt -> check / clippy / test while working -> verify before a commit.

# Brings up postgres and the app container; recreates the container when a single-file mount went stale (an editor replaced the file on
# the host, the container still sees the old inode). Every cargo recipe starts with this.
[private]
app-up: require-local
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p logs
    {{compose}} up -d --wait postgres app
    files="Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml deny.toml"
    host=$(cat $files | sha256sum)
    inside=$({{compose}} exec -T app sh -c "cat $files" | sha256sum)
    if [ "$host" != "$inside" ]; then
        echo "app: a mounted file changed on the host, recreating the container"
        {{compose}} up -d --wait --force-recreate --no-deps app
    fi

# Builds the development image (toolchain, cargo-deny, sqlx-cli). Needed once and after Dockerfile changes.
[group('3 develop · local')]
dev-build: require-local
    {{compose}} build app

# Format the code (rewrites files)
[group('3 develop · local')]
fmt: app-up
    {{app}} {{scrub}} cargo fmt

[group('3 develop · local')]
fmt-check: app-up
    {{app}} {{scrub}} cargo fmt --check

# cargo check in the container, queries checked against .sqlx
[group('3 develop · local')]
check: app-up
    {{app}} {{scrub}} cargo check -j {{cargo_jobs}} --all-targets

# -D warnings: the same gate as CI
[group('3 develop · local')]
clippy: app-up
    {{app}} {{scrub}} cargo clippy -j {{cargo_jobs}} --all-targets -- -D warnings

# cargo test with any arguments: just test; just test windows::; just test -- --nocapture. Needs the database (#[sqlx::test] creates a
# scratch database per test), so only the GitHub credentials are unset.
[group('3 develop · local')]
test *args: app-up
    {{app}} {{scrub_github}} cargo test -j {{cargo_jobs}} {{args}}

# Tests of the Claude Code hooks (.claude/hooks): plain Python, no dependencies, runs on the host.
[group('3 develop · local')]
hooks-test:
    python3 -B -I -m unittest discover -s .claude/hooks -p 'test_*.py'

# Applies /migrations to a scratch database and runs the SQL checks in scripts/sql-checks/ (right to be forgotten, the DML-only role)
[group('3 develop · local')]
migrations-check: require-local
    COMPOSE="{{compose}}" scripts/migrations-check.sh

# Refreshes the sqlx offline query cache (.sqlx/) against a scratch database with the migrations applied. Run after any change
# to the SQL of a query!/query_as! macro or to the migrations; commit the result.
[group('3 develop · local')]
sqlx-prepare: require-local app-up
    COMPOSE="{{compose}}" scripts/sqlx-prepare.sh prepare

# Fails when .sqlx/ is missing a query, keeps a stale one or differs from what the macros produce now (part of verify)
[group('3 develop · local')]
check-sqlx: require-local app-up
    COMPOSE="{{compose}}" scripts/sqlx-prepare.sh check

# Dependency audit: RustSec advisories, licenses, duplicates, sources (deny.toml)
[group('3 develop · local')]
deny: app-up
    {{app}} {{scrub}} cargo deny check

# Updates Cargo.lock inside the container (it only resolves versions, nothing is built): just update -p serde_json. Commit Cargo.lock.
[group('3 develop · local')]
update *args: app-up
    {{app}} {{scrub}} cargo update {{args}}

# Builds static/ from frontend/ (plain CSS and JS, file operations only; see frontend/README.md). Commit the result.
[group('3 develop · local')]
fe-sync:
    scripts/fe-sync.sh

# Fails when static/ is out of date with frontend/ (part of verify)
[group('3 develop · local')]
fe-check:
    scripts/fe-sync.sh check

# Screenshots of the public pages (light/dark x 375/768/1280) for visual comparison: needs `just run` and `just db-seed`
[group('3 develop · local')]
screenshots dir:
    scripts/screenshots.sh {{dir}}

# Tests of the scripts that guard a deploy and a restore (scripts/tests): plain Python, no dependencies, runs on the host.
[group('3 develop · local')]
scripts-test:
    python3 -B -I -m unittest discover -s scripts/tests -p 'test_*.py'

# Everything CI runs (.github/workflows/ci.yml): change both together
[group('3 develop · local')]
verify: env-check fmt-check clippy test check-sqlx deny hooks-test scripts-test migrations-check fe-check

# ─── 4 database · local + server ─────────────────────────
# The database runs in the `postgres` container of the compose stack; psql and dumps go through it (it knows the credentials).

# Start postgres and wait until it is healthy
[group('4 database · local + server')]
db-up:
    {{compose}} up -d --wait postgres

[group('4 database · local + server')]
db-down:
    {{compose}} down

# psql shell in the database of this environment
[group('4 database · local + server')]
db:
    {{compose}} exec postgres sh -c 'exec psql -U "$POSTGRES_USER" -d "$POSTGRES_DB"'

# One statement: just sql "SELECT COUNT(*) FROM profiles"
[group('4 database · local + server')]
sql query:
    {{compose}} exec -T postgres sh -c 'exec psql -X -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "$1"' sh "{{query}}"

# Which migrations are applied to this environment's DB
[group('4 database · local + server')]
migrate-status:
    {{ if environment == "development" { "just app-up && " + compose + " exec -T app sqlx migrate info --source migrations" } else { compose + " run --rm --no-deps migrate sqlx migrate info --source migrations" } }}

# Applies migrations/ with sqlx-cli as the owner of the schema. The application never migrates itself: it connects with a role that
# cannot change the schema. Forward only, an applied migration is never edited.
[group('4 database · local + server')]
migrate-up: db-up
    {{ if environment == "development" { "just app-up && " + compose + " exec -T app sqlx migrate run --source migrations" } else { compose + " run --rm --no-deps migrate" } }}
    {{ if environment == "development" { "true" } else { "just db-app-role" } }}

# Creates or refreshes the DML-only role u8views_app (scripts/db/app_role.sql) and grants it what the migrations created. Idempotent; a step
# of migrate-up on the server. Its password is POSTGRES_APP_PASSWORD of the env file (32+ characters), read inside the postgres container.
# Locally the application connects as the owner and this is not needed. Owner's recipe, not in the allow list.
[group('4 database · local + server')]
db-app-role: db-up
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "{{environment}}" = development ] && [ -z "$({{compose}} exec -T postgres sh -c 'printf %s "$POSTGRES_APP_PASSWORD"')" ]; then
        echo "development: the service connects as the owner (DATABASE_APP_URL is empty), no separate role needed"
        exit 0
    fi
    {{compose}} exec -T postgres sh -c '
        [ "${#POSTGRES_APP_PASSWORD}" -ge 32 ] || { echo "POSTGRES_APP_PASSWORD must be set and at least 32 characters long" >&2; exit 1; }
        exec psql -X -U "$POSTGRES_USER" -d "$POSTGRES_DB" -v ON_ERROR_STOP=1 -v app_role=u8views_app -v app_password="$POSTGRES_APP_PASSWORD" -f -
    ' < scripts/db/app_role.sql
    echo "role u8views_app: data manipulation only (scripts/db/app_role.sql)"

# A new empty migration: just migrate-create add_profile_note (the timestamp is the date of today in UTC, as sqlx makes it)
[group('4 database · local + server')]
migrate-create name: require-local app-up
    {{app}} sqlx migrate add --source migrations "{{name}}"

# A dump of the database: backup-latest.sql and a dated copy next to it, readable by the owner only (provider ids and usernames are personal data).
# The deploy runs it before the migrations: they are not rolled back, the way back is this dump.
[group('4 database · local + server')]
db-backup: db-up
    #!/usr/bin/env bash
    set -euo pipefail
    umask 077
    # no owner and no grants: the dump then restores on any server and on a laptop, where the role u8views_app may not exist
    # (just db-restore grants again); migrations-check.sh rehearses a restore with the same flags. A dump that failed does not
    # replace the last good one
    {{compose}} exec -T postgres sh -c 'exec pg_dump --no-owner --no-privileges -U "$POSTGRES_USER" -d "$POSTGRES_DB"' > backup-partial.sql
    scripts/db/restore.sh --check backup-partial.sql
    mv backup-partial.sql backup-latest.sql
    cp backup-latest.sql "backup-$(date +%Y-%m-%d_%H-%M-%S).sql"
    echo "backup-latest.sql: $(du -h backup-latest.sql | cut -f1)"

# Demo data for the pages and charts: the profile octocat and 1024 x 1024 demo-* profiles with a year of registrations, hourly views,
# referrals and README checks (scripts/db/dev-seed.sql; deletes and recreates only those; takes a minute or more). Run again to refresh the dates.
# Locally it runs as is; on a staging server (SITE_HOST=staging.…) it needs --skip-production-warning: just db-seed --skip-production-warning
[group('4 database · local + server')]
db-seed *flags: (require-demo-data "db-seed" flags) db-up
    {{psql_script}} < scripts/db/dev-seed.sql

# Destroys the local database volume and starts an empty one (then just migrate-up). Blocked for Claude Code.
[group('4 database · local + server')]
db-reset: require-local
    {{compose}} down -v
    {{compose}} up -d --wait postgres

# Replaces the data with a dump made by db-backup: an incomplete file is refused, and it is one transaction, so after an error the old
# data is still there (scripts/db/restore.sh). The services are stopped first and stay stopped: just restart-all after it. Locally it runs as is;
# on the server it needs --skip-production-warning. Blocked for Claude Code: just db-restore backup-latest.sql [--skip-production-warning]
[group('4 database · local + server')]
db-restore backup *flags: (require-production-ack "db-restore" flags) db-up
    #!/usr/bin/env bash
    set -euo pipefail
    scripts/db/restore.sh --check "{{backup}}"
    for s in {{core_services}}; do just stop "$s"; done
    scripts/db/restore.sh "{{backup}}" | {{psql_script}} > /dev/null
    # the grants went with the schema
    just db-app-role
    echo "restored from {{backup}}; the services are stopped: just restart-all"

# Empties the database without touching its volume: stops the core services (their connections would hold locks and DROP SCHEMA would
# wait for them forever), drops the public schema (all data and the migration log), then applies the migrations again (on a server that
# also recreates the grants of u8views_app). For a staging server before testing a PR on clean data. The services stay stopped: run
# just restart-all after it. Locally it runs as is; on a server it needs --skip-production-warning (run just db-backup first).
# Blocked for Claude Code: just db-wipe [--skip-production-warning]
[group('4 database · local + server')]
db-wipe *flags: (require-production-ack "db-wipe" flags) db-up
    #!/usr/bin/env bash
    set -euo pipefail
    for s in {{core_services}}; do just stop "$s"; done
    echo "SET lock_timeout = '15s'; DROP SCHEMA public CASCADE; CREATE SCHEMA public;" | {{psql_script}}
    just migrate-up
    echo "wiped and migrated; the services are stopped: just restart-all"

# ─── 8 server · from the laptop ──────────────────────────
# The server: U8VIEWS_SERVER (default deploy@u8views.com, see `server`). Provisioning: just ansible::...

# Login shell on the production server, in /var/www/u8views
[group('8 server · from the laptop')]
ssh:
    ssh -t {{server}} "cd {{server_dir}}; bash --login"

# Release-build the service in the app container and assemble dist/ship: the binary (musl, as the container runs it), sqlx, the
# migrations and the files the server's justfile needs. Production is built only from a committed tree.
[group('8 server · from the laptop')]
ship-build: require-local app-up
    #!/usr/bin/env bash
    set -euo pipefail
    # a change nobody saw in `git diff` (the build container can write src/ and migrations/) must not reach the server binary and migrations.
    # New files count too: migrations/ is copied as it is, so an uncommitted migration would run on the server
    if [ -n "$(git status --porcelain --untracked-files=all)" ] && [ "${U8VIEWS_SHIP_ALLOW_DIRTY:-}" != 1 ]; then
        echo "The tree has uncommitted changes: production is built only from a commit (commit first; on purpose: U8VIEWS_SHIP_ALLOW_DIRTY=1)" >&2
        git status --short --untracked-files=all >&2
        exit 1
    fi
    bins="mainserver"
    # like CI: queries are checked against the .sqlx cache, not against the local database (its schema may lag behind the migrations)
    {{compose}} exec -T -e SQLX_OFFLINE=true app {{scrub}} cargo build -j {{cargo_jobs}} --release --locked $(for b in $bins; do printf -- '--bin %s ' "$b"; done)
    stage=dist/ship
    rm -rf "$stage" && mkdir -p "$stage/bin" "$stage/scripts"
    {{compose}} exec -T app tar -C /target/release -cf - $bins | tar -xf - -C "$stage/bin"
    {{compose}} exec -T app cat /usr/local/cargo/bin/sqlx > "$stage/bin/sqlx"
    chmod 755 "$stage"/bin/*
    cp -r migrations "$stage/migrations"
    cp -r scripts/db scripts/just "$stage/scripts/"
    cp docker-compose.yml docker-compose.shipped.yml Caddyfile justfile ansible.just env.example "$stage/"
    # staging has its own Caddyfile (its host, noindex); the server reads it as `Caddyfile`
    target="${U8VIEWS_TARGET:-production}"
    case "$target" in
        production) ;;
        staging) cp Caddyfile.staging "$stage/Caddyfile" ;;
        *) echo "U8VIEWS_TARGET must be production or staging, not \"$target\"" >&2; exit 1 ;;
    esac
    rev=$(git rev-parse --short HEAD)$([ -n "$(git status --porcelain --untracked-files=all)" ] && echo "+uncommitted" || true)
    echo "$rev $(git rev-parse --abbrev-ref HEAD) built $(date -u +%Y-%m-%dT%H:%M:%SZ) target=$target" > "$stage/.shipped"
    chmod -R a+rX "$stage"
    echo "$stage ($(cat "$stage/.shipped")), $(du -sh "$stage" | cut -f1)"

# Build locally and copy the binary and the files to the server over Ansible (no git, no registry); nothing is restarted: fill .env there,
# then run just ship-restart. Before the DNS: U8VIEWS_NEW_HOST=<ip> just ship. Blocked for Claude Code.
[group('8 server · from the laptop')]
ship: ship-build
    just ansible::ship

# Restart the shipped stack on the server (just ship-up there): postgres and caddy, migrations, the service from the new binary, health
[group('8 server · from the laptop')]
ship-restart:
    ssh -t {{server}} "cd {{server_dir}} && just ship-up"

# ─── 9 server · production ───────────────────────────────
# Production runs the binary shipped from the laptop (`just ship`, then `just ship-restart`): no git, no registry image.

# Apply the Caddyfile to the running Caddy without dropping connections (reload through the admin API on a unix socket; the file is piped in,
# so a bind mount left on an old inode after a ship cannot serve a stale config). A Caddyfile that fails validation is not applied.
[group('9 server · production')]
[private]
caddy-reload:
    #!/usr/bin/env bash
    set -uo pipefail
    if ! {{compose}} exec -T caddy caddy validate --config /dev/stdin --adapter caddyfile < Caddyfile >/dev/null; then
        echo "The Caddyfile does not pass caddy validate: not applied, Caddy keeps the old config" >&2
        exit 1
    fi
    if {{compose}} exec -T caddy caddy reload --config /dev/stdin --adapter caddyfile --address unix//run/caddy-admin.sock < Caddyfile >/dev/null 2>&1; then
        echo "Caddy: config applied without dropping connections"
    else
        echo "reload failed (Caddy still runs without the admin socket): one restart of caddy; reload works after it" >&2
        {{compose}} restart caddy
    fi

# Server, after a ship (just ship): env-up -> caddy reload -> db-backup -> migrate-up -> recreate the service from ./bin -> health. Needs .env
[group('9 server · production')]
ship-up: require-server
    #!/usr/bin/env bash
    set -euo pipefail
    [ -f .shipped ] || { echo "There is no .shipped: this directory is not from just ship" >&2; exit 1; }
    echo "$(cat .shipped)"
    # the build must be for this server (production or staging)
    bash scripts/just/ship-target.sh . "$(sed 's/.*target=//' .shipped)"
    just env-up
    just caddy-reload
    # migrations are not rolled back: a copy of the database goes first (backup-latest.sql)
    just db-backup
    just migrate-up
    just restart-all
    for _ in $(seq 1 30); do
        if {{compose}} exec -T mainserver wget -qO /dev/null http://127.0.0.1:8080/healthz; then
            echo "restarted: $(cat .shipped)"
            exit 0
        fi
        sleep 2
    done
    echo "/healthz did not answer within 60 s: just log mainserver" >&2
    exit 1

# Server: upgrade Docker (docker-ce, containerd.io, the compose and buildx plugins) from Docker's apt repository now, e.g. after a runc /
# containerd advisory; unattended-upgrades does the same on its own schedule (provision.yml). Containers keep running (live-restore).
[group('9 server · production')]
docker-upgrade: require-server
    sudo apt-get update
    sudo apt-get install --only-upgrade -y docker-ce docker-ce-cli containerd.io docker-compose-plugin docker-buildx-plugin
    docker version --format 'Docker {{{{.Server.Version}}'
    just status

# Copy .production.env to .env if there is none yet (server first run); no .production.env: an error
[group('9 server · production')]
env-init-prod:
    #!/usr/bin/env bash
    if [ ! -f .production.env ]; then
        echo "There is no .production.env: first just generate-production-environment-file" >&2
        exit 1
    fi
    if [ -f .env ]; then echo ".env exists, not touching it"; else cp .production.env .env && echo ".env <- .production.env"; fi

# Writes .production.env (owner only, git-ignored) from env.example with generated secrets: ENVIRONMENT=production, a random password
# for the database owner and for the DML-only role, DATABASE_URL / DATABASE_APP_URL on them. Never overwrites a file: rename the old one first.
# Run it on the server (or locally, then copy the file over); never commit the result.
[group('9 server · production')]
generate-production-environment-file:
    #!/usr/bin/env bash
    set -euo pipefail
    [ ! -f .production.env ] || { echo ".production.env exists; rename it to build a new one" >&2; exit 1; }
    umask 077
    owner_password=$(openssl rand -hex 32)
    app_password=$(openssl rand -hex 32)
    cat > .production.env <<ENV
    ENVIRONMENT=production

    POSTGRES_USER=u8views
    POSTGRES_PASSWORD=$owner_password
    POSTGRES_DB=u8views

    # Owner of the schema: migrations, psql, db-* recipes
    DATABASE_URL=postgresql://u8views:$owner_password@postgres:5432/u8views?sslmode=disable

    # What the service connects with: the DML-only role (just db-app-role creates it)
    DATABASE_APP_URL=postgresql://u8views_app:$app_password@postgres:5432/u8views?sslmode=disable
    POSTGRES_APP_PASSWORD=$app_password

    # PostgreSQL memory: the defaults in docker-compose.yml are for the 1 GB VPS
    # POSTGRES_SHARED_BUFFERS=
    # POSTGRES_EFFECTIVE_CACHE_SIZE=
    # POSTGRES_WORK_MEM=

    # The public host (staging: staging.u8views.com)
    SITE_HOST=${U8VIEWS_SITE_HOST:-u8views.com}

    # GitHub OAuth application of this server (callback URL: https://<SITE_HOST>/oauth/callback/github). Fill in by hand, the
    # secret is 32+ characters: the service refuses to start without both
    GITHUB_CLIENT_ID=
    GITHUB_CLIENT_SECRET=

    # Who may open /admin: numeric GitHub account ids, comma-separated. Empty: nobody
    ADMIN_GITHUB_IDS=

    # A GitHub token WITHOUT any scope: 5000 README checks an hour instead of 60
    GITHUB_API_TOKEN=

    RUST_LOG=info
    ENV
    echo ".production.env: new secrets. Fill in by hand (here, or in .env after env-init-prod): GITHUB_CLIENT_ID, GITHUB_CLIENT_SECRET, ADMIN_GITHUB_IDS, GITHUB_API_TOKEN. Then just env-init-prod"
