//! Counting and reading profile views (docs/adr/0002-view-counters.md).
//!
//! `profile_view_counters` caches the rolling windows of `profile_hourly_views`. A view inside the cached hour only
//! increments (one statement); the first view of a new hour recomputes the windows with one `SUM` and moves `windows_hour`.

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::windows::{Windows, series_start, start_of_day};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewCounts {
    pub hour: i64,
    pub day: i64,
    pub week: i64,
    pub month: i64,
    pub total: i64,
}

/// One point of the hourly series (`stats.json`): Unix time of the hour and its views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TimeCount {
    pub time: i64,
    pub count: i64,
}

/// Counts one view at `now` of the profile `profile_id` and returns the counters including it. The caller resolves the identity
/// first (`profile::find_visible_id`) and fails on an unknown or hidden profile, so nothing below writes for a profile that is
/// not there. `None`: the profile has no counters row.
///
/// A view inside the cached hour (almost all of them) is one statement and one round trip: the counters row is updated
/// (the update locks it, so concurrent views of one profile queue up instead of losing an increment) and the hour's row is
/// upserted only if that update matched. The first view of a new hour takes the slow path (`record_new_hour`).
pub async fn record(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<Option<ViewCounts>, sqlx::Error> {
    let w = Windows::at(now);
    let cached_hour = sqlx::query_as!(
        ViewCounts,
        r#"
        WITH
            --
            bumped AS (
                --
                UPDATE profile_view_counters AS c
                SET total_views = c.total_views + 1,
                    hour_views  = c.hour_views + 1,
                    day_views   = c.day_views + 1,
                    week_views  = c.week_views + 1,
                    month_views = c.month_views + 1
                WHERE c.profile_id = $1
                  AND c.windows_hour = $2
                RETURNING c.profile_id, c.total_views, c.hour_views, c.day_views, c.week_views, c.month_views
                --
            ),
            hourly AS (
                --
                INSERT INTO profile_hourly_views AS phv (profile_id, hour, views)
                SELECT b.profile_id, $2, 1
                FROM bumped AS b
                ON CONFLICT (profile_id, hour) DO UPDATE
                    SET views = phv.views + 1
                --
            )
        SELECT b.total_views AS "total!",
               b.hour_views  AS "hour!",
               b.day_views   AS "day!",
               b.week_views  AS "week!",
               b.month_views AS "month!"
        FROM bumped AS b;
        "#,
        profile_id,
        w.hour,
    )
    .fetch_optional(pool)
    .await?;
    if cached_hour.is_some() {
        return Ok(cached_hour);
    }

    // nothing matched: the first view of a new hour (or no counters row)
    record_new_hour(pool, profile_id, &w).await
}

/// The first view of a new hour (or a lost race with it: then the result is the same). Several statements on purpose: the
/// windows are summed by a statement that starts after the counters row is locked, so it sees every hourly row that was
/// committed before. Inside one statement the sums would read the snapshot taken before the wait for the lock.
async fn record_new_hour(
    pool: &PgPool,
    profile_id: i64,
    w: &Windows,
) -> Result<Option<ViewCounts>, sqlx::Error> {
    let mut tx = pool.begin().await?;

    let counted = sqlx::query!(
        r#"
        WITH locked AS (
            SELECT c.profile_id AS profile_id
            FROM profile_view_counters AS c
            WHERE c.profile_id = $1
            FOR UPDATE
        )
        INSERT INTO profile_hourly_views (profile_id, hour, views)
        SELECT l.profile_id, $2::TIMESTAMPTZ, 1
        FROM locked AS l
        ON CONFLICT (profile_id, hour) DO UPDATE SET views = profile_hourly_views.views + 1
        "#,
        profile_id,
        w.hour,
    )
    .execute(&mut *tx)
    .await?;
    if counted.rows_affected() == 0 {
        return Ok(None);
    }

    // the hourly rows already hold the view being counted
    let counts = sqlx::query_as!(
        ViewCounts,
        r#"
        UPDATE profile_view_counters AS c
        SET total_views  = c.total_views + 1,
            windows_hour = $2,
            hour_views   = s.hour_views,
            day_views    = s.day_views,
            week_views   = s.week_views,
            month_views  = s.month_views
        FROM (
            SELECT COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $2), 0)::BIGINT AS hour_views,
                   COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $3), 0)::BIGINT AS day_views,
                   COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $4), 0)::BIGINT AS week_views,
                   COALESCE(SUM(h.views), 0)::BIGINT                             AS month_views
            FROM profile_hourly_views AS h
            WHERE h.profile_id = $1
              AND h.hour >= $5
        ) AS s
        WHERE c.profile_id = $1
        RETURNING c.total_views AS total, c.hour_views AS hour, c.day_views AS day, c.week_views AS week, c.month_views AS month
        "#,
        profile_id,
        w.hour,
        w.day_from,
        w.week_from,
        w.month_from,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(counts))
}

/// The counters as of `now`, without counting a view. Inside the cached hour this is one row read; after the hour changed
/// without a view the windows are summed on the fly (nothing is written; the home page history, `profile::recent_with_views`, and the profile page, `counts_warming_cache`, warm the cache).
/// `None`: the profile has no counters row.
///
/// One statement: the `LEFT JOIN LATERAL` sums the hourly rows only for a stale `windows_hour` (`c.windows_hour <> $2` inside
/// it is a one-time filter, so a fresh row never touches `profile_hourly_views`). The same expression is in
/// `profile::recent_with_views`: a query macro needs a literal, so it is repeated.
pub async fn counts(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<Option<ViewCounts>, sqlx::Error> {
    let w = Windows::at(now);
    sqlx::query_as!(
        ViewCounts,
        r#"
        SELECT c.total_views AS "total!",
               CASE WHEN c.windows_hour = $2 THEN c.hour_views  ELSE COALESCE(s.hour_views, 0)::BIGINT  END AS "hour!",
               CASE WHEN c.windows_hour = $2 THEN c.day_views   ELSE COALESCE(s.day_views, 0)::BIGINT   END AS "day!",
               CASE WHEN c.windows_hour = $2 THEN c.week_views  ELSE COALESCE(s.week_views, 0)::BIGINT  END AS "week!",
               CASE WHEN c.windows_hour = $2 THEN c.month_views ELSE COALESCE(s.month_views, 0)::BIGINT END AS "month!"
        FROM profile_view_counters AS c
            LEFT JOIN LATERAL (SELECT SUM(h.views) FILTER (WHERE h.hour >= $2) AS hour_views,
                                      SUM(h.views) FILTER (WHERE h.hour >= $3) AS day_views,
                                      SUM(h.views) FILTER (WHERE h.hour >= $4) AS week_views,
                                      SUM(h.views)                             AS month_views
                               FROM profile_hourly_views AS h
                               WHERE h.profile_id = c.profile_id
                                 AND h.hour >= $5
                                 AND c.windows_hour <> $2) AS s ON TRUE
        WHERE c.profile_id = $1
        "#,
        profile_id,
        w.hour,
        w.day_from,
        w.week_from,
        w.month_from,
    )
    .fetch_optional(pool)
    .await
}

/// The same numbers as `counts`, and the profile page warms the cache like the history of the home page does
/// (`profile::recent_with_views`): when `windows_hour` is older than the current hour, the windows are summed once and written
/// under the current hour, so the next views and reads of this profile take the fast path. Nothing is written for a fresh row.
///
/// One statement. `stale` locks the row (`FOR NO KEY UPDATE SKIP LOCKED`) and re-checks `windows_hour < $2` after the lock
/// (READ COMMITTED); every writer that changes the windows of the current hour sets `windows_hour` in the same transaction, so
/// a row that someone refreshed or recorded meanwhile drops out of `stale` and no concurrent view is lost. `SKIP LOCKED` never
/// waits: a page view does not queue behind the views of the badge; a skipped row, or one already ahead of `now`, is summed on
/// the fly as in `counts`. The same expression is in `profile::recent_with_views` (a query macro needs a literal, so it is repeated).
/// `None`: the profile has no counters row.
pub async fn counts_warming_cache(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<Option<ViewCounts>, sqlx::Error> {
    let w = Windows::at(now);
    sqlx::query_as!(
        ViewCounts,
        r#"
        WITH
            stale AS (
                SELECT c.profile_id AS profile_id
                FROM profile_view_counters AS c
                WHERE c.profile_id = $1
                  AND c.windows_hour < $2
                FOR NO KEY UPDATE SKIP LOCKED
            ),
            refreshed AS (
                UPDATE profile_view_counters AS c
                SET windows_hour = $2,
                    hour_views   = s.hour_views,
                    day_views    = s.day_views,
                    week_views   = s.week_views,
                    month_views  = s.month_views
                FROM stale AS st
                    INNER JOIN LATERAL (SELECT COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $2), 0)::BIGINT AS hour_views,
                                               COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $3), 0)::BIGINT AS day_views,
                                               COALESCE(SUM(h.views) FILTER (WHERE h.hour >= $4), 0)::BIGINT AS week_views,
                                               COALESCE(SUM(h.views), 0)::BIGINT                             AS month_views
                                        FROM profile_hourly_views AS h
                                        WHERE h.profile_id = st.profile_id
                                          AND h.hour >= $5) AS s ON TRUE
                WHERE c.profile_id = st.profile_id
                RETURNING c.profile_id AS profile_id, c.total_views AS total_views, c.hour_views AS hour_views,
                          c.day_views AS day_views, c.week_views AS week_views, c.month_views AS month_views
            )
        SELECT COALESCE(f.total_views, c.total_views) AS "total!",
               COALESCE(f.hour_views, CASE WHEN c.windows_hour = $2 THEN c.hour_views ELSE COALESCE(s.hour_views, 0)::BIGINT END)    AS "hour!",
               COALESCE(f.day_views, CASE WHEN c.windows_hour = $2 THEN c.day_views ELSE COALESCE(s.day_views, 0)::BIGINT END)      AS "day!",
               COALESCE(f.week_views, CASE WHEN c.windows_hour = $2 THEN c.week_views ELSE COALESCE(s.week_views, 0)::BIGINT END)   AS "week!",
               COALESCE(f.month_views, CASE WHEN c.windows_hour = $2 THEN c.month_views ELSE COALESCE(s.month_views, 0)::BIGINT END) AS "month!"
        FROM profile_view_counters AS c
            LEFT JOIN refreshed AS f ON f.profile_id = c.profile_id
            LEFT JOIN LATERAL (SELECT SUM(h.views) FILTER (WHERE h.hour >= $2) AS hour_views,
                                      SUM(h.views) FILTER (WHERE h.hour >= $3) AS day_views,
                                      SUM(h.views) FILTER (WHERE h.hour >= $4) AS week_views,
                                      SUM(h.views)                             AS month_views
                               FROM profile_hourly_views AS h
                               WHERE h.profile_id = c.profile_id
                                 AND h.hour >= $5
                                 AND c.windows_hour <> $2
                                 AND f.profile_id IS NULL) AS s ON TRUE
        WHERE c.profile_id = $1
        "#,
        profile_id,
        w.hour,
        w.day_from,
        w.week_from,
        w.month_from,
    )
    .fetch_optional(pool)
    .await
}

/// Only the total of views (no windows, no `SUM` over the hourly rows even when `windows_hour` is stale): for pages that only
/// ask whether the profile has any views. `None`: the profile has no counters row.
pub async fn total(pool: &PgPool, profile_id: i64) -> Result<Option<i64>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT c.total_views AS "total!"
        FROM profile_view_counters AS c
        WHERE c.profile_id = $1
        "#,
        profile_id,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| r.total))
}

/// Views per hour for the last calendar month up to the current hour, empty hours as 0 (`stats.json`).
pub async fn hourly_series(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<Vec<TimeCount>, sqlx::Error> {
    let to = Windows::at(now).hour;
    hours_between(pool, profile_id, series_start(to), to).await
}

/// The same series, but from the start of its first day: for a chart of days, where a first day cut at the current hour would
/// look like a day with few views.
pub async fn hourly_series_of_whole_days(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<Vec<TimeCount>, sqlx::Error> {
    let from = series_start(start_of_day(now));
    hours_between(pool, profile_id, from, Windows::at(now).hour).await
}

async fn hours_between(
    pool: &PgPool,
    profile_id: i64,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> Result<Vec<TimeCount>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT g.hour AS "hour!",
               COALESCE(h.views, 0)::BIGINT AS "views!"
        FROM GENERATE_SERIES($2::TIMESTAMPTZ, $3::TIMESTAMPTZ, '1 hour'::INTERVAL) AS g (hour)
            LEFT JOIN profile_hourly_views AS h
                      ON h.profile_id = $1 AND h.hour = g.hour
        ORDER BY g.hour
        "#,
        profile_id,
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| TimeCount {
            time: r.hour.unix_timestamp(),
            count: r.views,
        })
        .collect())
}
