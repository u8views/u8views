use sqlx::PgPool;
use time::OffsetDateTime;

use crate::db::views::ViewCounts;
use crate::provider::GitProvider;
use crate::windows::{Windows, truncate_to_hour};

/// PostgreSQL text cannot hold a NUL character: a query with one fails. An address with `%00` names nobody, so the lookups
/// by a part of the address answer "not found" without asking the database.
pub(crate) fn storable(text: &str) -> bool {
    !text.contains('\0')
}

/// The profile of a provider identity, unless it is hidden by "forget me" (`deletion_requested_at`): a hidden profile
/// neither shows nor counts views.
pub async fn find_visible_id(
    pool: &PgPool,
    provider: GitProvider,
    provider_user_id: &str,
) -> Result<Option<i64>, sqlx::Error> {
    if !storable(provider_user_id) {
        return Ok(None);
    }
    let row = sqlx::query!(
        r#"
        SELECT p.id AS id
        FROM profiles AS p
        WHERE p.provider = $1
          AND p.provider_user_id = $2
          AND p.deletion_requested_at IS NULL
        "#,
        provider as GitProvider,
        provider_user_id,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| r.id))
}

/// How many profiles a sitemap lists: every visible one that has been viewed (a profile hidden by "forget me" is not published; one nobody
/// has viewed is `noindex`, see the profile page).
pub async fn count_visible(pool: &PgPool, provider: GitProvider) -> Result<i64, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT COUNT(*) AS "count!"
        FROM profiles AS p
        INNER JOIN profile_view_counters AS c ON c.profile_id = p.id
        WHERE p.provider = $1
          AND p.deletion_requested_at IS NULL
          AND c.total_views > 0
        "#,
        provider as GitProvider,
    )
    .fetch_one(pool)
    .await?;
    Ok(row.count)
}

/// One page of the usernames of the visible profiles, oldest first (stable while new profiles are appended).
pub async fn usernames(
    pool: &PgPool,
    provider: GitProvider,
    offset: i64,
    limit: i64,
) -> Result<Vec<String>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT p.username AS username
        FROM profiles AS p
        INNER JOIN profile_view_counters AS c ON c.profile_id = p.id
        WHERE p.provider = $1
          AND p.deletion_requested_at IS NULL
          AND c.total_views > 0
        ORDER BY p.id ASC
        OFFSET $2
        LIMIT $3
        "#,
        provider as GitProvider,
        offset,
        limit,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| r.username).collect())
}

/// What the profile page needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummary {
    pub id: i64,
    /// The user ID at the Git provider (the GitHub user ID): the part of the badge URLs and of the avatar URLs.
    pub provider_user_id: String,
    pub username: String,
    /// The CSRF token of the session this profile was read for (`web::auth::current_profile` fills it); empty for a profile that
    /// was read any other way.
    pub csrf: String,
}

/// A profile of the registration history on the main page, with its counters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryProfile {
    pub profile: ProfileSummary,
    pub created_at: OffsetDateTime,
    pub counts: ViewCounts,
}

/// The newest visible profiles that have at least one view (the badge is on a profile and works), newest first, with their
/// counters as of `now`: one statement for the whole list, and it also warms the cache of `profile_view_counters`.
///
/// A row whose `windows_hour` is older than the current hour is refreshed in the same statement (`refreshed`: the windows are
/// summed once and written with `windows_hour`), so the next reader of the list, and the next view of that profile, find fresh
/// windows. This is safe without losing a concurrent view: `stale` locks the rows and re-checks `windows_hour < $3` after the
/// lock (READ COMMITTED), and every writer that changes the windows of the current hour sets `windows_hour` in the same
/// transaction, so a row that someone refreshed or recorded meanwhile drops out of `stale`. `SKIP LOCKED` never waits (no deadlock
/// between two lists, no queue behind a view); a skipped row, or one already ahead of `now`, is summed on the fly as in
/// `views::counts` and `views::counts_warming_cache` (the same rule, repeated here because a query macro needs a literal).
///
/// The counters are read once, with the profiles (`recent`), and locked row by row through a `LATERAL` primary-key lookup: written
/// as a join, the planner scanned the whole counters table three times (cost grows with the number of profiles; in the benchmark
/// 5x the CPU of the plain read when nothing was stale, and a third less throughput next to concurrent views).
pub async fn recent_with_views(
    pool: &PgPool,
    provider: GitProvider,
    limit: i64,
    now: OffsetDateTime,
) -> Result<Vec<HistoryProfile>, sqlx::Error> {
    let w = Windows::at(now);
    let rows = sqlx::query!(
        r#"
        WITH
            recent AS (
                SELECT p.id AS id, p.provider_user_id AS provider_user_id, p.username AS username, p.created_at AS created_at,
                       c.total_views AS total_views, c.windows_hour AS windows_hour, c.hour_views AS hour_views,
                       c.day_views AS day_views, c.week_views AS week_views, c.month_views AS month_views
                FROM profiles AS p
                    INNER JOIN profile_view_counters AS c ON c.profile_id = p.id
                WHERE p.provider = $1
                  AND p.deletion_requested_at IS NULL
                  AND c.total_views > 0
                ORDER BY p.id DESC
                LIMIT $2
            ),
            stale AS (
                SELECT l.profile_id AS profile_id
                FROM recent AS r
                    INNER JOIN LATERAL (SELECT c.profile_id AS profile_id
                                        FROM profile_view_counters AS c
                                        WHERE c.profile_id = r.id
                                          AND c.windows_hour < $3
                                        FOR NO KEY UPDATE SKIP LOCKED) AS l ON TRUE
            ),
            refreshed AS (
                UPDATE profile_view_counters AS c
                SET windows_hour = $3,
                    hour_views   = s.hour_views,
                    day_views    = s.day_views,
                    week_views   = s.week_views,
                    month_views  = s.month_views
                FROM stale AS st
                    INNER JOIN LATERAL (SELECT COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $3), 0)::BIGINT AS hour_views,
                                               COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $4), 0)::BIGINT AS day_views,
                                               COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $5), 0)::BIGINT AS week_views,
                                               COALESCE(SUM(h.views), 0)::BIGINT                             AS month_views
                                        FROM profile_hourly_views AS h
                                        WHERE h.profile_id = st.profile_id
                                          AND h.hour >= $6) AS s ON TRUE
                WHERE c.profile_id = st.profile_id
                RETURNING c.profile_id AS profile_id, c.hour_views AS hour_views, c.day_views AS day_views,
                          c.week_views AS week_views, c.month_views AS month_views
            )
        SELECT r.id AS id, r.provider_user_id AS provider_user_id, r.username AS username, r.created_at AS created_at,
               r.total_views AS "total!",
               COALESCE(f.hour_views, CASE WHEN r.windows_hour = $3 THEN r.hour_views ELSE COALESCE(s.hour_views, 0)::BIGINT END)    AS "hour!",
               COALESCE(f.day_views, CASE WHEN r.windows_hour = $3 THEN r.day_views ELSE COALESCE(s.day_views, 0)::BIGINT END)      AS "day!",
               COALESCE(f.week_views, CASE WHEN r.windows_hour = $3 THEN r.week_views ELSE COALESCE(s.week_views, 0)::BIGINT END)   AS "week!",
               COALESCE(f.month_views, CASE WHEN r.windows_hour = $3 THEN r.month_views ELSE COALESCE(s.month_views, 0)::BIGINT END) AS "month!"
        FROM recent AS r
            LEFT JOIN refreshed AS f ON f.profile_id = r.id
            LEFT JOIN LATERAL (SELECT SUM(h.views) FILTER (WHERE h.hour >= $3) AS hour_views,
                                      SUM(h.views) FILTER (WHERE h.hour >= $4) AS day_views,
                                      SUM(h.views) FILTER (WHERE h.hour >= $5) AS week_views,
                                      SUM(h.views)                             AS month_views
                               FROM profile_hourly_views AS h
                               WHERE h.profile_id = r.id
                                 AND h.hour >= $6
                                 AND r.windows_hour <> $3
                                 AND f.profile_id IS NULL) AS s ON TRUE
        ORDER BY r.id DESC
        "#,
        provider as GitProvider,
        limit,
        w.hour,
        w.day_from,
        w.week_from,
        w.month_from,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| HistoryProfile {
            profile: ProfileSummary {
                id: r.id,
                provider_user_id: r.provider_user_id,
                username: r.username,
                csrf: String::new(),
            },
            created_at: r.created_at,
            counts: ViewCounts {
                hour: r.hour,
                day: r.day,
                week: r.week,
                month: r.month,
                total: r.total,
            },
        })
        .collect())
}

/// Signs a provider identity in: creates the profile on the first login, otherwise refreshes the username and the login time.
/// A profile hidden by "forget me" is restored by signing in again within the grace period. Returns the profile id.
///
/// `referrer` (the profile whose page the visitor came from) is recorded only for a brand-new profile and only when that
/// profile exists; a profile never refers itself.
pub async fn upsert_login(
    pool: &PgPool,
    provider: GitProvider,
    provider_user_id: &str,
    username: &str,
    referrer: Option<i64>,
    now: OffsetDateTime,
) -> Result<i64, sqlx::Error> {
    // One statement, so atomic without a transaction. The CTEs after `profile` only read its row (they see the new row
    // through `RETURNING`, the foreign keys are checked at the end of the statement); a data-modifying CTE runs even when
    // nothing selects from it.
    let row = sqlx::query!(
        r#"
        WITH profile AS (
            INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at)
            VALUES ($1, $2, $3, $4, $4)
            ON CONFLICT (provider, provider_user_id) DO UPDATE
                SET username = EXCLUDED.username,
                    last_login_at = EXCLUDED.last_login_at,
                    deletion_requested_at = NULL
            RETURNING id, (xmax = 0) AS inserted
        ), history AS (
            INSERT INTO profile_username_history (profile_id, provider, username_lower, first_seen_at, last_seen_at)
            SELECT p.id, $1, LOWER($3), $4, $4
            FROM profile AS p
            ON CONFLICT (provider, username_lower, profile_id) DO UPDATE
                SET last_seen_at = EXCLUDED.last_seen_at
        ), counters AS (
            INSERT INTO profile_view_counters (profile_id, windows_hour)
            SELECT p.id, $5::TIMESTAMPTZ
            FROM profile AS p
            ON CONFLICT (profile_id) DO NOTHING
        ), readme_check AS (
            INSERT INTO profile_readme_checks (profile_id, repo_state, counter_state, next_check_at)
            SELECT p.id, 'unknown', 'unknown', $4::TIMESTAMPTZ
            FROM profile AS p
            ON CONFLICT (profile_id) DO NOTHING
        ), referral AS (
            INSERT INTO profile_referrals (referred_profile_id, referrer_profile_id)
            SELECT p.id, r.id
            FROM profile AS p
                INNER JOIN profiles AS r ON r.id = $6::BIGINT
            WHERE p.inserted = TRUE
              AND r.id <> p.id
            ON CONFLICT (referred_profile_id) DO NOTHING
        )
        SELECT p.id AS "id!"
        FROM profile AS p
        "#,
        provider as GitProvider,
        provider_user_id,
        username,
        now,
        truncate_to_hour(now),
        referrer,
    )
    .fetch_one(pool)
    .await?;
    Ok(row.id)
}

/// The visible profile that has `username` now (case-insensitive); when several people held the name over time, the one
/// who signed in last.
pub async fn find_by_username(
    pool: &PgPool,
    provider: GitProvider,
    username: &str,
) -> Result<Option<ProfileSummary>, sqlx::Error> {
    if !storable(username) {
        return Ok(None);
    }
    let row = sqlx::query!(
        r#"
        SELECT p.id AS id, p.provider_user_id AS provider_user_id, p.username AS username
        FROM profiles AS p
        WHERE p.provider = $1
          AND p.username_lower = LOWER($2)
          AND p.deletion_requested_at IS NULL
        ORDER BY p.last_login_at DESC
        LIMIT 1
        "#,
        provider as GitProvider,
        username,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| ProfileSummary {
        id: r.id,
        provider_user_id: r.provider_user_id,
        username: r.username,
        csrf: String::new(),
    }))
}

/// The current profile of someone who used `username` before: the page of a renamed account redirects to the new name.
pub async fn find_by_former_username(
    pool: &PgPool,
    provider: GitProvider,
    username: &str,
) -> Result<Option<ProfileSummary>, sqlx::Error> {
    if !storable(username) {
        return Ok(None);
    }
    let row = sqlx::query!(
        r#"
        SELECT p.id AS id, p.provider_user_id AS provider_user_id, p.username AS username
        FROM profile_username_history AS h
        INNER JOIN profiles AS p ON p.id = h.profile_id
        WHERE h.provider = $1
          AND h.username_lower = LOWER($2)
          AND p.deletion_requested_at IS NULL
        ORDER BY h.last_seen_at DESC
        LIMIT 1
        "#,
        provider as GitProvider,
        username,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| ProfileSummary {
        id: r.id,
        provider_user_id: r.provider_user_id,
        username: r.username,
        csrf: String::new(),
    }))
}

/// "Delete profile": hides the profile at once (it neither shows nor counts views) and ends all its sessions. The data itself is
/// erased after the grace period (`erasure::erase_due`); signing in again before that restores the profile. Returns `false` when
/// the profile was already hidden. One transaction: either all of it happens or none.
pub async fn request_deletion(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let hidden = hide(&mut tx, profile_id, now).await?;
    tx.commit().await?;
    Ok(hidden)
}

/// The steps of `request_deletion`, for a transaction of the caller (the admin's deletion adds a line to the journal).
pub(crate) async fn hide(
    tx: &mut sqlx::PgConnection,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<bool, sqlx::Error> {
    let hidden = sqlx::query!(
        r#"
        UPDATE profiles
        SET deletion_requested_at = $2
        WHERE id = $1
          AND deletion_requested_at IS NULL
        "#,
        profile_id,
        now,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        r#"
        DELETE FROM sessions AS s
        WHERE s.profile_id = $1
        "#,
        profile_id,
    )
    .execute(&mut *tx)
    .await?;
    Ok(hidden.rows_affected() == 1)
}
