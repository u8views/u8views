-- Initial schema. Rules: types in upper case, every column says NULL or NOT NULL, no NOW() / CURRENT_TIMESTAMP here:
-- the application passes the time (testable, one clock per request). Naming: plural snake_case tables; `*_at` are TIMESTAMPTZ; every table that holds profile data
-- references `profiles` with ON DELETE CASCADE, so the right to be forgotten is a single DELETE of the profile row
-- (scripts/sql-checks/ keeps this true).

-- Git hosting services. Each value is one concrete service with its own OAuth2 application (a fixed list, no arbitrary
-- instances).
-- Forgejo and Gitea are software that anyone can host, not services: a user ID exists only inside one instance, so
-- (provider, provider_user_id) stays unique only because a value names exactly one instance. 'codeberg' is the Forgejo
-- instance Codeberg, 'gitea_com' is the Gitea instance gitea.com. There is deliberately no generic 'forgejo' or 'gitea':
-- supporting any instance would need an instance host column, dynamic OAuth2 client registration and SSRF protection.
-- Another Forgejo / Gitea instance gets its own value (named after its domain) when it is added; ALTER TYPE ... ADD VALUE.
-- Both have the same OAuth2 and the same profile README (the repository <username>/.profile), so one implementation serves them.
-- Status: 'github' is implemented; [planned] comes next, [reserved] is a popular service kept for later.
-- "profile README" is what the badge is embedded into; a service without one cannot be supported the same way.
CREATE TYPE GIT_PROVIDER AS ENUM (
    -- OAuth2: yes (OAuth App). Profile README: yes, README.md of the public repository <username>/<username>.
    'github',
    -- [planned] OAuth2: yes. Profile README: yes, README.md of the public project named like the namespace (<username>/<username>).
    -- (docs: user profile, "Add details to your profile with a README"; re-check when implementing)
    'gitlab',
    -- [planned] Forgejo instance (codeberg.org). OAuth2: yes. Profile README: yes, README.md of the public repository <username>/.profile (Forgejo 7+).
    'codeberg',
    -- [planned] Gitea instance (gitea.com). OAuth2: yes. Profile README: yes, README.md of the public repository <username>/.profile (Gitea 1.20+).
    'gitea_com',
    -- [reserved] OAuth2: yes. Profile README: none known, to be checked.
    'bitbucket',
    -- [reserved] OAuth2: yes (meta.sr.ht). Profile README: none known, to be checked.
    'sourcehut',
    -- [reserved] OAuth2: yes. Profile README: none known, to be checked.
    'gitee'
);

CREATE TABLE profiles
(
    id                    BIGSERIAL    NOT NULL PRIMARY KEY,
    provider              GIT_PROVIDER NOT NULL,
    provider_user_id      TEXT         NOT NULL,
    username              TEXT         NOT NULL,
    username_lower        TEXT         NOT NULL GENERATED ALWAYS AS (LOWER(username)) STORED,
    created_at            TIMESTAMPTZ  NOT NULL,
    last_login_at         TIMESTAMPTZ  NOT NULL,
    -- set by "forget me"; the profile is hidden at once and erased after the grace period
    deletion_requested_at TIMESTAMPTZ  NULL,
    UNIQUE (provider, provider_user_id),
    CONSTRAINT profiles_provider_user_id_length CHECK (LENGTH(provider_user_id) BETWEEN 1 AND 64),
    CONSTRAINT profiles_username_length CHECK (LENGTH(username) BETWEEN 1 AND 255)
);

-- Not unique: a username can be released by one person and taken by another
CREATE INDEX idx_profiles_provider_username_lower ON profiles (provider, username_lower);
CREATE INDEX idx_profiles_deletion_requested_at ON profiles (deletion_requested_at) WHERE deletion_requested_at IS NOT NULL;

-- One row per profile: the total and a cache of the rolling windows of the hourly table. The badge needs hour / day / week /
-- month / total on every view; summing the hourly rows each time is the expensive part (docs/adr/0002-view-counters.md).
-- windows_hour is the hour for which hour_views .. month_views were computed. A view in that same hour only increments
-- the counters; the first view of a new hour recomputes them with one SUM over profile_hourly_views and sets windows_hour.
-- The windows slide and all of them start at the beginning of windows_hour (UTC): hour_views = this hour, day_views = 24 hours,
-- week_views = 7 days, month_views = one calendar month (src/windows.rs).
-- windows_hour is NOT NULL and has no default: the application sets it when it creates the row (with the profile). fillfactor 70 leaves room in the pages so the per-view UPDATE is a HOT update
-- (no indexed column changes).
CREATE TABLE profile_view_counters
(
    profile_id   BIGINT      NOT NULL PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    total_views  BIGINT      NOT NULL DEFAULT 0,
    windows_hour TIMESTAMPTZ NOT NULL,
    hour_views   BIGINT      NOT NULL DEFAULT 0,
    day_views    BIGINT      NOT NULL DEFAULT 0,
    week_views   BIGINT      NOT NULL DEFAULT 0,
    month_views  BIGINT      NOT NULL DEFAULT 0,
    CONSTRAINT profile_view_counters_not_negative CHECK (total_views >= 0 AND hour_views >= 0 AND day_views >= 0 AND week_views >= 0 AND month_views >= 0),
    CONSTRAINT profile_view_counters_whole_hour CHECK (windows_hour = DATE_TRUNC('hour', windows_hour))
) WITH (fillfactor = 70);

CREATE TABLE profile_hourly_views
(
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    hour       TIMESTAMPTZ NOT NULL,
    views      BIGINT      NOT NULL,
    -- Plain primary key on purpose: `views` is not in the index (no INCLUDE), so the per-view UPDATE of the current hour's row
    -- can be a HOT update. With INCLUDE (views) every update was a non-HOT one: the table and the visibility map degraded
    -- and the throughput was half as much (docs/adr/0002-view-counters.md). fillfactor 80 keeps room for the HOT updates.
    PRIMARY KEY (profile_id, hour),
    CONSTRAINT profile_hourly_views_whole_hour CHECK (hour = DATE_TRUNC('hour', hour)),
    CONSTRAINT profile_hourly_views_positive CHECK (views > 0)
) WITH (fillfactor = 80);

-- Old usernames of a profile, to redirect /{provider}/{old-username} to the current one
CREATE TABLE profile_username_history
(
    id             BIGSERIAL    NOT NULL PRIMARY KEY,
    profile_id     BIGINT       NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    provider       GIT_PROVIDER NOT NULL,
    username_lower TEXT         NOT NULL,
    first_seen_at  TIMESTAMPTZ  NOT NULL,
    last_seen_at   TIMESTAMPTZ  NOT NULL,
    UNIQUE (provider, username_lower, profile_id)
);

CREATE INDEX idx_profile_username_history_profile_id ON profile_username_history (profile_id);

CREATE TABLE profile_referrals
(
    referred_profile_id BIGINT NOT NULL PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    referrer_profile_id BIGINT NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    CONSTRAINT profile_referrals_not_self CHECK (referred_profile_id <> referrer_profile_id)
);

CREATE INDEX idx_profile_referrals_referrer_profile_id ON profile_referrals (referrer_profile_id);

-- Server-side browser sessions (docs/decisions.md, "Security"). The cookie holds a random id; only its SHA-256 is stored, so a leaked
-- table cannot be used to sign in. One profile per session.
--
-- reauthed_at: when the owner of the session last proved at GitHub that they are who the session says (the sign-in flow was run
-- again for that same account). Deleting a profile needs a fresh one (minutes, not days) (docs/decisions.md, "Deleting a profile").
CREATE TABLE sessions
(
    id          BIGSERIAL   NOT NULL PRIMARY KEY,
    sid_hash    BYTEA       NOT NULL UNIQUE,
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    reauthed_at TIMESTAMPTZ NULL,
    CONSTRAINT sessions_sid_hash_length CHECK (LENGTH(sid_hash) = 32)
);

CREATE INDEX idx_sessions_profile_id ON sessions (profile_id);
CREATE INDEX idx_sessions_expires_at ON sessions (expires_at);

-- What we know about the profile repository (`username/username`) of every profile: does it exist, and does its README carry
-- our counter (docs/decisions.md, "README checks and the guide"). Filled by a worker that reads the public README; the guide on
-- the profile page uses it.
--
-- repo_state:    unknown (not checked yet) | missing (no `username/username` repository) | exists
-- counter_state: unknown | absent (a README without our URL, or no repository) | present | removed (the URL was there once and
--                is gone now: first_seen_at is not NULL)
-- first_seen_at / last_seen_at: when a check found the counter in the README (NULL: never found)
-- checked_at: the last check that got an answer from GitHub (NULL: never); next_check_at: when the worker looks again. Both
-- are set by the application (no clock in SQL); a failed attempt only moves next_check_at.
-- attempted_at: the last attempt to read the README on behalf of a person who is waiting (sign-in, the page of a user who still
-- has to act), also when GitHub gave no answer (limit, timeout, network). `checked_at` moves only on an answer; without this
-- column a failed attempt would be repeated by every page load. NULL: never attempted live.
CREATE TYPE PROFILE_REPO_STATE AS ENUM ('unknown', 'missing', 'exists');
CREATE TYPE README_COUNTER_STATE AS ENUM ('unknown', 'absent', 'present', 'removed');

CREATE TABLE profile_readme_checks
(
    profile_id    BIGINT               NOT NULL PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    repo_state    PROFILE_REPO_STATE   NOT NULL,
    counter_state README_COUNTER_STATE NOT NULL,
    first_seen_at TIMESTAMPTZ          NULL,
    last_seen_at  TIMESTAMPTZ          NULL,
    checked_at    TIMESTAMPTZ          NULL,
    attempted_at  TIMESTAMPTZ          NULL,
    next_check_at TIMESTAMPTZ          NOT NULL
);

CREATE INDEX idx_profile_readme_checks_next_check_at ON profile_readme_checks (next_check_at);

-- What the admin did, newest last (profile_id is NULL for actions that are not about one profile). Rows
-- are only ever inserted by the application (nothing updates or deletes them); they go
-- away with the profile they are about (right to be forgotten). admin_provider_user_id is the GitHub id of the admin.
CREATE TABLE admin_actions
(
    id                     BIGSERIAL   NOT NULL PRIMARY KEY,
    admin_provider_user_id TEXT        NOT NULL,
    action                 TEXT        NOT NULL,
    profile_id             BIGINT      NULL REFERENCES profiles (id) ON DELETE CASCADE,
    detail                 TEXT        NULL,
    created_at             TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_admin_actions_profile_id ON admin_actions (profile_id);
