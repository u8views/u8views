# Deploy

The binary is built on the laptop and copied to the server: no git and no image registry there. `just --list` describes every recipe;
the ones below are for the owner only.

## An update

Run in a **separate terminal window**, so the key never lands in the system ssh-agent (here it is valid for one hour):

```sh
eval "$(ssh-agent -s)"
ssh-add -t 3600 <private key of the server>
export U8VIEWS_SSH_KEY=<the same path>
export U8VIEWS_NEW_HOST=<ip>        # until the DNS points at the server; without it the recipes go to u8views.com
just ship                           # builds from a commit, copies the result to the server
just ship-restart                   # database backup, migrations, the new binary, health check
```

A staging server is the same with `export U8VIEWS_TARGET=staging`: `ship` then puts `Caddyfile.staging` there (its host, `noindex`). `ship`
compares the target with `SITE_HOST` of the server's `.env` before it copies anything and refuses when they do not match; it also refuses a
directory that it did not make.

## A fresh server

Before the first `ship`:

```sh
just ansible::bootstrap             # creates the deploy user, closes root SSH
just ansible::provision-check       # what would change, without changing anything
just ansible::provision
```

After the first `ship` and before `ship-restart`, on the server (`just ssh`):

```sh
just generate-production-environment-file   # staging: U8VIEWS_SITE_HOST=staging.u8views.com in front
just env-init-prod                          # then fill in .env by hand, see below
```

| Variable in `.env` | Without it |
|---|---|
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` | the service does not start |
| `ADMIN_GITHUB_IDS` (numeric ids) | `/admin` is closed to everyone |
| `GITHUB_API_TOKEN` (no scopes) | 60 README checks an hour instead of 5000 |

The callback URL of the GitHub OAuth app is `https://<host>/oauth/callback/github`; each server has its own app.

## Backup and restore

`just ship-restart` makes a dump before the migrations: `backup-latest.sql` and a dated copy in `/var/www/u8views`. To go back to it, on the
server:

```sh
just db-restore backup-latest.sql --skip-production-warning
just restart-all
```

The service is stopped meanwhile. A file that is cut off is refused, and after an error the old data is still there. The dump has no
grants, so it also restores on a new server and on a laptop; `db-restore` grants them again.
