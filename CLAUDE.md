# Language

- Talk to the owner in Ukrainian by default (explanations, summaries, questions, status). If the last message is in another language, answer in that language.
- Code, identifiers, code comments, commit messages, PR descriptions, file contents and commands are in English unless the owner asks otherwise.
- The docs are in English. `README.uk.md` is the Ukrainian translation of `README.md`: change both together.

# Project

**This repository is public:** everything committed here can be read by anyone. No names, numbers or notes about real users.

u8views is a profile views counter: a user signs in with a Git hosting OAuth (public data only: provider user ID and username),
gets an SVG badge to embed in the profile README, and every view of the image is counted. The decisions: `docs/decisions.md`; read it before
starting any work and update it when a decision changes. The code cites its section names: when one is renamed, change the references too.

Stack: Rust 2024, axum, tokio, sqlx (PostgreSQL 18), askama.

# Git

- **Never** run `git commit`, `push`, `reset`, `clean`, `rebase`, `checkout`, `stash` or anything else that changes history or branches.
  The owner commits. Prepare changes in the working tree and say they are ready to be committed.
- Read-only git (`status`, `diff`, `log`, `show`, `blame`) is fine. The `guard-bash.py` hook enforces this.

# Commands

- Build, test and check **only through `just`** (`just verify` before declaring work done, `just test`, `just check`, `just fmt`), not bare `cargo`.
  Cargo, cargo-deny and sqlx-cli run inside the `app` container (`Dockerfile`, stage `development`; `just dev-build` once, `just env-up` or any cargo recipe starts it), never on the host: dependencies run build scripts.
  The container mounts only an allowlist of paths (see `docker-compose.yml`, service `app`): when cargo needs a new path (`templates/`, `.sqlx/`, `tests/`, `benches/`), add it there on purpose. Never mount `.`, `.git`, `.claude`, `justfile`, `scripts/` or the env files.
- Compose = `docker-compose.yml` + `docker-compose.development.override.yml` (dev) or `docker-compose.shipped.yml` (production, binaries built on the laptop and copied by `just ship`); recipes are grouped by where they run (`just --list`).
- Migrations are never run by the application: `just migrate-up` (sqlx-cli, owner of the schema); the service connects with the DML-only role (`DATABASE_APP_URL`, `just db-app-role`).
- Recipes that destroy data or touch servers (`db-reset`, `deploy`, ...) are the owner's: do not run them, ask the owner (`! just ...`).
- The allow/deny lists live in `.claude/settings.json`; the hooks in `.claude/hooks/` (tested by `just hooks-test`).
  Changing either is a security-relevant change: explain it to the owner first.

# Migrations and SQL

- `migrations/*.sql` is the single source of truth for the schema. When code and schema disagree, the schema wins.
- Migrations only go forward: never edit an applied migration, add a new one (`ALTER`, new table, new index).
- `just migrations-check` applies the migrations to a scratch database and runs `scripts/sql-checks/*.sql`; every foreign key to `profiles` must be `ON DELETE CASCADE` (right to be forgotten).
- After any SQL query change run `just sqlx-prepare` so `.sqlx/` stays current.
- SQL style: type names and keywords in upper case (`GIT_PROVIDER`, `TIMESTAMPTZ`), every column says `NULL` or `NOT NULL` explicitly, surrogate keys are `BIGSERIAL NOT NULL PRIMARY KEY` (not `GENERATED ... AS IDENTITY`),
  no `NOW()` / `CURRENT_TIMESTAMP` in migrations (no `DEFAULT NOW()`) or in application queries: the application passes the time as a parameter.
  Scripts (`scripts/`) are exempt. Other rules: keywords in upper case, explicit aliases, `INNER JOIN` spelled out, `INT` rather than `INTEGER`, `x = TRUE` rather than bare booleans.
- Data removal must stay possible: every table that holds user data needs a delete path (see "Deleting a profile" in `docs/decisions.md`).

# Secrets

- Never read, print or write the local env file, `secrets/`, private keys or GitHub App keys. Variable names live in `env.example`.
  The `guard-secrets.py` hook and the deny list enforce this; do not look for ways around them.
- Outside `ENVIRONMENT=development` the service must refuse placeholder or short (< 32 chars) secrets (`src/env.rs`).
- Do not put the owner's personal data (email, name) into requests to external services.

# Code conventions

- `cargo clippy -D warnings` must pass; no `unwrap()` outside tests (`unwrap_used` warns).
- All user-visible text goes through `src/text.rs`, no text hard-coded in handlers.
- No inline styles or scripts in HTML (CSP will block them).
- Front end: new UI uses only the design system (`docs/design-system.md`): `--color-*` roles and tokens, `c-*` components shown on `/styleguide`; no hex colors, `!important`, or one-off styles. A new component goes into `frontend/css/components/`, the catalog and the doc in the same change.
- Add a test with every behavior change; hooks and guards have tests too.
