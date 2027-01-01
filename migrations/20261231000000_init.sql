-- Every table with data of a profile references `profiles` with ON DELETE CASCADE: one DELETE of the profile row erases everything.
-- The application passes the time, there is no NOW() here.

-- Each value is one service with its own OAuth2 application, not software that anyone can host: 'codeberg' is a Forgejo and
-- 'gitea_com' a Gitea, and a user ID is unique only inside one instance. Only 'github' is implemented.
CREATE TYPE GIT_PROVIDER AS ENUM (
    'github',
    'gitlab',
    'codeberg',
    'gitea_com',
    'bitbucket',
    'sourcehut',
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
    -- the profile is hidden at once and erased after the grace period
    deletion_requested_at TIMESTAMPTZ  NULL,
    UNIQUE (provider, provider_user_id),
    CONSTRAINT profiles_provider_user_id_length CHECK (LENGTH(provider_user_id) BETWEEN 1 AND 64),
    CONSTRAINT profiles_username_length CHECK (LENGTH(username) BETWEEN 1 AND 255)
);

-- Not unique: a username can be released by one person and taken by another
CREATE INDEX idx_profiles_provider_username_lower ON profiles (provider, username_lower);
CREATE INDEX idx_profiles_deletion_requested_at ON profiles (deletion_requested_at) WHERE deletion_requested_at IS NOT NULL;

-- The total and a cache of the sliding windows, which were computed for the hour `windows_hour`.
-- fillfactor: room in the pages for HOT updates, every view is one.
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
    -- no INCLUDE (views): with it no update of the current hour is a HOT one, and the throughput is half as much
    PRIMARY KEY (profile_id, hour),
    CONSTRAINT profile_hourly_views_whole_hour CHECK (hour = DATE_TRUNC('hour', hour)),
    CONSTRAINT profile_hourly_views_positive CHECK (views > 0)
) WITH (fillfactor = 80);

-- Every username a profile has had, the current one too: an old address leads to the current one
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

CREATE TABLE sessions
(
    id          BIGSERIAL   NOT NULL PRIMARY KEY,
    -- SHA-256 of the id in the cookie: a leaked table cannot be used to sign in
    sid_hash    BYTEA       NOT NULL UNIQUE,
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    -- the last confirmation with GitHub: deleting a profile needs a fresh one
    reauthed_at TIMESTAMPTZ NULL,
    CONSTRAINT sessions_sid_hash_length CHECK (LENGTH(sid_hash) = 32)
);

CREATE INDEX idx_sessions_profile_id ON sessions (profile_id);
CREATE INDEX idx_sessions_expires_at ON sessions (expires_at);

CREATE TYPE PROFILE_REPO_STATE AS ENUM ('unknown', 'missing', 'exists');
-- 'absent': never seen in the README; 'removed': it was there and is gone
CREATE TYPE README_COUNTER_STATE AS ENUM ('unknown', 'absent', 'present', 'removed');

-- What the public repository `username/username` and its README say
CREATE TABLE profile_readme_checks
(
    profile_id    BIGINT               NOT NULL PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    repo_state    PROFILE_REPO_STATE   NOT NULL,
    -- the default branch; NULL: not known
    readme_branch TEXT                 NULL,
    -- the file: README.md, readme.md, .github/README.md; NULL with a known branch: there is no README
    readme_path   TEXT                 NULL,
    counter_state README_COUNTER_STATE NOT NULL,
    first_seen_at TIMESTAMPTZ          NULL,
    last_seen_at  TIMESTAMPTZ          NULL,
    -- the last answer of GitHub
    checked_at    TIMESTAMPTZ          NULL,
    -- the last look while a person was waiting, answered or not: the next page does not ask GitHub again at once
    attempted_at  TIMESTAMPTZ          NULL,
    next_check_at TIMESTAMPTZ          NOT NULL
);

CREATE INDEX idx_profile_readme_checks_next_check_at ON profile_readme_checks (next_check_at);

-- The journal of the admin: the application can only insert
CREATE TABLE admin_actions
(
    id                     BIGSERIAL   NOT NULL PRIMARY KEY,
    admin_provider_user_id TEXT        NOT NULL,
    action                 TEXT        NOT NULL,
    profile_id             BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at             TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_admin_actions_profile_id ON admin_actions (profile_id);
