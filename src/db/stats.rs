//! Daily registration series: all profiles (`/api/v1/users/stats.json`) and the profiles one profile referred
//! (`/api/v1/github/profiles/{id}/referrals/stats.json`). The shape is public API: one point per UTC day for the last
//! calendar month up to today, empty days as 0, `time` = Unix time of the start of the day.

use std::sync::Arc;

use sqlx::{PgConnection, PgPool};
use time::{Date, Duration, OffsetDateTime, Time};
use tokio::sync::Mutex;

use crate::db::views::TimeCount;
use crate::windows::{Windows, series_start, start_of_day};

fn range(now: OffsetDateTime) -> (OffsetDateTime, OffsetDateTime) {
    let to = start_of_day(now);
    (series_start(to), to)
}

/// The numbers of the statistics page: the profiles, the views counted for all of them, the profiles that joined in the last
/// 7 days, how they found the service and how many of them have the badge in their README.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub profiles: i64,
    pub views: i64,
    pub new_this_week: i64,
    /// profiles that signed up through the page of another profile
    pub joined_through_a_friend: i64,
    /// profiles whose page brought at least one friend
    pub referrers: i64,
    /// profiles whose README carried the badge at the last check
    pub with_counter_in_readme: i64,
}

/// A profile hidden by "forget me" is still counted, with its views, until it is erased (after the grace period): it can come
/// back, and the numbers are totals that name nobody.
async fn totals(conn: &mut PgConnection, now: OffsetDateTime) -> Result<Totals, sqlx::Error> {
    let week_ago = now - time::Duration::days(7);
    let row = sqlx::query!(
        r#"
        SELECT COUNT(*) AS "profiles!",
               COALESCE(SUM(c.total_views), 0)::BIGINT AS "views!",
               COUNT(*) FILTER (WHERE p.created_at >= $1) AS "new_this_week!"
        FROM profiles AS p
            LEFT JOIN profile_view_counters AS c ON c.profile_id = p.id
        "#,
        week_ago,
    )
    .fetch_one(&mut *conn)
    .await?;
    let referrals = sqlx::query!(
        r#"
        SELECT COUNT(*) AS "joined!",
               COUNT(DISTINCT r.referrer_profile_id) AS "referrers!"
        FROM profile_referrals AS r
        "#,
    )
    .fetch_one(&mut *conn)
    .await?;
    let with_counter = sqlx::query_scalar!(
        r#"
        SELECT COUNT(*) AS "count!"
        FROM profile_readme_checks AS c
        WHERE c.counter_state = 'present'
        "#,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(Totals {
        profiles: row.profiles,
        views: row.views,
        new_this_week: row.new_this_week,
        joined_through_a_friend: referrals.joined,
        referrers: referrals.referrers,
        with_counter_in_readme: with_counter,
    })
}

/// New profiles per day (hidden profiles included, as in `totals`).
async fn registrations_per_day(
    conn: &mut PgConnection,
    now: OffsetDateTime,
) -> Result<Vec<TimeCount>, sqlx::Error> {
    let (from, to) = range(now);
    let rows = sqlx::query!(
        r#"
        SELECT g.day AS "day!",
               COALESCE(c.registrations, 0)::BIGINT AS "registrations!"
        FROM GENERATE_SERIES($1::TIMESTAMPTZ, $2::TIMESTAMPTZ, '1 day'::INTERVAL) AS g (day)
            LEFT JOIN (SELECT DATE_TRUNC('day', p.created_at AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AS day,
                              COUNT(*) AS registrations
                       FROM profiles AS p
                       WHERE p.created_at >= $1
                       GROUP BY 1) AS c ON c.day = g.day
        ORDER BY g.day
        "#,
        from,
        to,
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| TimeCount {
            time: r.day.unix_timestamp(),
            count: r.registrations,
        })
        .collect())
}

/// Profiles that registered through the page of `referrer_id`, per day.
pub async fn referrals_per_day(
    pool: &PgPool,
    referrer_id: i64,
    now: OffsetDateTime,
) -> Result<Vec<TimeCount>, sqlx::Error> {
    let (from, to) = range(now);
    let rows = sqlx::query!(
        r#"
        SELECT g.day AS "day!",
               COALESCE(c.referrals, 0)::BIGINT AS "referrals!"
        FROM GENERATE_SERIES($2::TIMESTAMPTZ, $3::TIMESTAMPTZ, '1 day'::INTERVAL) AS g (day)
            LEFT JOIN (SELECT DATE_TRUNC('day', p.created_at AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AS day,
                              COUNT(*) AS referrals
                       FROM profile_referrals AS r
                       INNER JOIN profiles AS p ON p.id = r.referred_profile_id
                       WHERE r.referrer_profile_id = $1
                         AND p.created_at >= $2
                       GROUP BY 1) AS c ON c.day = g.day
        ORDER BY g.day
        "#,
        referrer_id,
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| TimeCount {
            time: r.day.unix_timestamp(),
            count: r.referrals,
        })
        .collect())
}

/// One calendar month of the views: what the badges counted and how many profiles were seen at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthViews {
    /// Unix time of the first day of the month, UTC
    pub month: i64,
    pub views: i64,
    /// the same with every profile counted up to `CHART_VIEWS_PER_PROFILE`: for the chart and the average per profile
    pub chart_views: i64,
    pub active_profiles: i64,
}

/// What one profile adds at most to a month of the chart and to its average. A script can request one badge millions of times,
/// and both would show that badge instead of the service. Hardly any profile has more in a month (docs/decisions.md, "Counting views").
pub const CHART_VIEWS_PER_PROFILE: i64 = 10_000;

impl MonthViews {
    /// Views per active profile, rounded; 0 for a month without views. From the limited views, like the chart: one flooded
    /// badge says nothing about the others.
    pub fn per_profile(&self) -> i64 {
        match self.active_profiles {
            0 => 0,
            profiles => (self.chart_views + profiles / 2) / profiles,
        }
    }
}

/// How the views are spread over the profiles: the number of profiles above each round figure and the median of those that
/// have any view at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Distribution {
    pub with_views: i64,
    pub over_100: i64,
    pub over_1000: i64,
    pub over_10000: i64,
    pub median: i64,
}

/// Sizes of the database in bytes, for the "under the hood" block.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DatabaseHealth {
    /// the hourly views table with its indexes
    pub views_table_total: i64,
    /// the table itself, without indexes
    pub views_table_data: i64,
    /// rows of the hourly table, as the planner estimates them (exact counting would scan the table)
    pub views_table_rows: i64,
    pub database: i64,
}

impl DatabaseHealth {
    pub fn views_table_indexes(&self) -> i64 {
        (self.views_table_total - self.views_table_data).max(0)
    }
}

/// The part of the statistics page that is expensive to compute (it reads the whole hourly table and counts every profile), so it is kept for a few
/// minutes: see `InsightsCache`. Profiles hidden by "forget me" are counted until they are erased, as in `totals`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Insights {
    /// the counts at the top of the page
    pub totals: Totals,
    /// new profiles per day for the last month (the chart at the top)
    pub registrations: Vec<TimeCount>,
    /// every month from the first one with data up to the current one, empty months as 0
    pub months: Vec<MonthViews>,
    /// profiles that joined per month, the same months
    pub signups_per_month: Vec<TimeCount>,
    /// the same signups added up: how many profiles there were at the end of each month
    pub profiles_per_month: Vec<TimeCount>,
    /// views by weekday (Monday first) and hour of the day (UTC) over the last 90 days
    pub heatmap: [[i64; 24]; 7],
    pub active_day: i64,
    pub active_week: i64,
    pub distribution: Distribution,
    pub database: DatabaseHealth,
    /// when the first profile joined
    pub since: Option<i64>,
}

/// Days of the heatmap.
const HEATMAP_DAYS: i64 = 90;

fn month_start(date: OffsetDateTime) -> Date {
    date.to_offset(time::UtcOffset::UTC)
        .date()
        .replace_day(1)
        .unwrap_or(date.date())
}

fn next_month(date: Date) -> Date {
    let (year, month) = match date.month() {
        time::Month::December => (date.year() + 1, time::Month::January),
        month => (date.year(), month.next()),
    };
    Date::from_calendar_date(year, month, 1).unwrap_or(date)
}

fn unix(date: Date) -> i64 {
    date.with_time(Time::MIDNIGHT).assume_utc().unix_timestamp()
}

/// The first day of every month from the month of `first` to the month of `last`, as Unix times.
pub fn months_between(first: OffsetDateTime, last: OffsetDateTime) -> Vec<i64> {
    let end = month_start(last);
    let mut month = month_start(first);
    let mut months = Vec::new();
    while month <= end {
        months.push(unix(month));
        let next = next_month(month);
        if next <= month {
            break;
        }
        month = next;
    }
    months
}

/// Running total of a series.
pub fn cumulative(points: &[TimeCount]) -> Vec<TimeCount> {
    let mut total = 0;
    points
        .iter()
        .map(|p| {
            total += p.count;
            TimeCount {
                time: p.time,
                count: total,
            }
        })
        .collect()
}

/// The longest the numbers of the statistics page may take (the connection's own limit is for the badge queries).
const INSIGHTS_STATEMENT_TIMEOUT: Duration = Duration::seconds(60);

pub async fn insights(pool: &PgPool, now: OffsetDateTime) -> Result<Insights, sqlx::Error> {
    let w = Windows::at(now);

    // these queries read the whole hourly table: the web pool's 5 s ceiling is for badges, so this transaction has its own
    let mut tx = pool.begin().await?;
    // safe: the only value in it is a constant number (SET takes no parameters)
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SET LOCAL statement_timeout = {}",
        INSIGHTS_STATEMENT_TIMEOUT.whole_milliseconds()
    )))
    .execute(&mut *tx)
    .await?;

    let totals = totals(&mut tx, now).await?;
    let registrations = registrations_per_day(&mut tx, now).await?;

    // the views per month: the whole history of the hourly table
    let monthly = sqlx::query!(
        r#"
        SELECT m.month AS "month!",
               SUM(m.views)::BIGINT AS "views!",
               SUM(LEAST(m.views, $1))::BIGINT AS "chart_views!",
               COUNT(*) AS "active_profiles!"
        FROM (SELECT DATE_TRUNC('month', h.hour AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AS month,
                     SUM(h.views)::BIGINT AS views
              FROM profile_hourly_views AS h
              GROUP BY 1, h.profile_id) AS m
        GROUP BY m.month
        ORDER BY m.month
        "#,
        CHART_VIEWS_PER_PROFILE,
    )
    .fetch_all(&mut *tx)
    .await?;

    let signups = sqlx::query!(
        r#"
        SELECT DATE_TRUNC('month', p.created_at AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AS "month!",
               COUNT(*) AS "signups!"
        FROM profiles AS p
        GROUP BY 1
        ORDER BY 1
        "#,
    )
    .fetch_all(&mut *tx)
    .await?;

    let heat = sqlx::query!(
        r#"
        SELECT EXTRACT(ISODOW FROM h.hour AT TIME ZONE 'UTC')::INT AS "weekday!",
               EXTRACT(HOUR FROM h.hour AT TIME ZONE 'UTC')::INT AS "hour_of_day!",
               SUM(h.views)::BIGINT AS "views!"
        FROM profile_hourly_views AS h
        WHERE h.hour >= $1
        GROUP BY 1, 2
        "#,
        start_of_day(now) - Duration::days(HEATMAP_DAYS),
    )
    .fetch_all(&mut *tx)
    .await?;

    let active = sqlx::query!(
        r#"
        SELECT COUNT(DISTINCT h.profile_id) FILTER (WHERE h.hour >= $1) AS "day!",
               COUNT(DISTINCT h.profile_id) AS "week!"
        FROM profile_hourly_views AS h
        WHERE h.hour >= $2
        "#,
        w.day_from,
        w.week_from,
    )
    .fetch_one(&mut *tx)
    .await?;

    let spread = sqlx::query!(
        r#"
        SELECT COUNT(*) FILTER (WHERE c.total_views > 0) AS "with_views!",
               COUNT(*) FILTER (WHERE c.total_views >= 100) AS "over_100!",
               COUNT(*) FILTER (WHERE c.total_views >= 1000) AS "over_1000!",
               COUNT(*) FILTER (WHERE c.total_views >= 10000) AS "over_10000!",
               COALESCE(PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY c.total_views) FILTER (WHERE c.total_views > 0), 0)::BIGINT AS "median!"
        FROM profile_view_counters AS c
        "#,
    )
    .fetch_one(&mut *tx)
    .await?;

    let database = sqlx::query!(
        r#"
        SELECT PG_TOTAL_RELATION_SIZE('profile_hourly_views'::REGCLASS) AS "total!",
               PG_RELATION_SIZE('profile_hourly_views'::REGCLASS) AS "data!",
               (SELECT GREATEST(c.reltuples, 0) FROM pg_class AS c WHERE c.oid = 'profile_hourly_views'::REGCLASS)::BIGINT AS "rows!",
               PG_DATABASE_SIZE(CURRENT_DATABASE()) AS "database!"
        "#,
    )
    .fetch_one(&mut *tx)
    .await?;

    let since = sqlx::query_scalar!(
        r#"
        SELECT MIN(p.created_at) AS "since"
        FROM profiles AS p
        "#,
    )
    .fetch_one(&mut *tx)
    .await?;

    // the months run without gaps from the first one with data to this one
    let first = monthly
        .first()
        .map(|r| r.month)
        .into_iter()
        .chain(signups.first().map(|r| r.month))
        .min();
    let calendar = first
        .map(|first| months_between(first, now))
        .unwrap_or_default();
    let months: Vec<MonthViews> = calendar
        .iter()
        .map(|&month| {
            let row = monthly.iter().find(|r| r.month.unix_timestamp() == month);
            MonthViews {
                month,
                views: row.map_or(0, |r| r.views),
                chart_views: row.map_or(0, |r| r.chart_views),
                active_profiles: row.map_or(0, |r| r.active_profiles),
            }
        })
        .collect();
    let signups_per_month: Vec<TimeCount> = calendar
        .iter()
        .map(|&month| TimeCount {
            time: month,
            count: signups
                .iter()
                .find(|r| r.month.unix_timestamp() == month)
                .map_or(0, |r| r.signups),
        })
        .collect();

    let mut grid = [[0_i64; 24]; 7];
    for cell in heat {
        let (day, hour) = (cell.weekday - 1, cell.hour_of_day);
        if let (Ok(day), Ok(hour)) = (usize::try_from(day), usize::try_from(hour))
            && let Some(slot) = grid.get_mut(day).and_then(|row| row.get_mut(hour))
        {
            *slot = cell.views;
        }
    }

    tx.commit().await?;

    Ok(Insights {
        totals,
        registrations,
        profiles_per_month: cumulative(&signups_per_month),
        signups_per_month,
        months,
        heatmap: grid,
        active_day: active.day,
        active_week: active.week,
        distribution: Distribution {
            with_views: spread.with_views,
            over_100: spread.over_100,
            over_1000: spread.over_1000,
            over_10000: spread.over_10000,
            median: spread.median,
        },
        database: DatabaseHealth {
            views_table_total: database.total,
            views_table_data: database.data,
            views_table_rows: database.rows,
            database: database.database,
        },
        since: since.map(|since| since.unix_timestamp()),
    })
}

/// How long the expensive numbers of the statistics page are kept.
const INSIGHTS_TTL: Duration = Duration::minutes(10);

/// `insights`, computed at most once per `INSIGHTS_TTL`: the page is public, and every number in it reads the whole hourly
/// table. Once there are numbers, a visitor never waits for them: an old set is served while one background task makes the new
/// one, and a failed refresh keeps the old set (it is tried again by the next visitor). Only the very first visit computes
/// inline, and a crowd of such visitors waits for one computation instead of starting one each.
#[derive(Clone, Default)]
pub struct InsightsCache {
    kept: Arc<std::sync::Mutex<State>>,
    first: Arc<Mutex<()>>,
}

#[derive(Default)]
struct State {
    numbers: Option<Kept>,
    /// a background refresh is running
    refreshing: bool,
}

/// When the numbers were computed, and the numbers.
type Kept = (OffsetDateTime, Arc<Insights>);

impl InsightsCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // nothing here can panic while holding the lock; a poisoned one still holds consistent data
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns when no background refresh is running (tests wait for the refresh a stale answer started).
    pub async fn wait_idle(&self) {
        while self.lock().refreshing {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// Computes the numbers now, so the first visitor does not wait for them (the server calls it once at start). A failure is
    /// only logged: the first visit computes them then.
    pub async fn warm(&self, pool: &PgPool, now: OffsetDateTime) {
        if let Err(error) = self.get(pool, now).await {
            tracing::warn!(%error, "cannot warm up the statistics");
        }
    }

    pub async fn get(
        &self,
        pool: &PgPool,
        now: OffsetDateTime,
    ) -> Result<Arc<Insights>, sqlx::Error> {
        {
            let mut state = self.lock();
            if let Some((at, numbers)) = state.numbers.clone() {
                if now >= at && now - at < INSIGHTS_TTL {
                    return Ok(numbers);
                }
                if !state.refreshing {
                    state.refreshing = true;
                    let cache = self.clone();
                    let pool = pool.clone();
                    tokio::spawn(async move {
                        let result = insights(&pool, now).await;
                        let mut state = cache.lock();
                        state.refreshing = false;
                        match result {
                            Ok(fresh) => state.numbers = Some((now, Arc::new(fresh))),
                            Err(error) => {
                                tracing::error!(%error, "cannot refresh the statistics; the old numbers stay")
                            }
                        }
                    });
                }
                return Ok(numbers);
            }
        }
        let _first = self.first.lock().await;
        if let Some((_, numbers)) = self.lock().numbers.clone() {
            return Ok(numbers);
        }
        let fresh = Arc::new(insights(pool, now).await?);
        self.lock().numbers = Some((now, fresh.clone()));
        Ok(fresh)
    }
}

/// `1.5 MB` (binary units, as `pg_size_pretty` prints them).
pub fn pretty_bytes(bytes: i64) -> String {
    const UNITS: [&str; 5] = ["bytes", "kB", "MB", "GB", "TB"];
    let mut value = bytes.max(0) as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{} {}", value as i64, UNITS[0]),
        _ if value >= 100.0 => format!("{value:.0} {}", UNITS[unit]),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(year: i32, month: u8, day: u8) -> OffsetDateTime {
        Date::from_calendar_date(year, time::Month::try_from(month).unwrap(), day)
            .unwrap()
            .with_time(Time::from_hms(10, 0, 0).unwrap())
            .assume_utc()
    }

    fn first_of(year: i32, month: u8) -> i64 {
        unix(utc(year, month, 1).date())
    }

    #[test]
    fn months_run_without_gaps_across_a_year_end() {
        let months = months_between(utc(2026, 11, 20), utc(2027, 2, 3));
        let expected = [
            first_of(2026, 11),
            first_of(2026, 12),
            first_of(2027, 1),
            first_of(2027, 2),
        ];
        assert_eq!(months, expected);
        assert_eq!(months_between(utc(2026, 12, 5), utc(2026, 12, 31)).len(), 1);
        assert!(months_between(utc(2027, 1, 5), utc(2026, 12, 31)).is_empty());
    }

    #[test]
    fn a_series_is_added_up() {
        let points: Vec<TimeCount> = [1, 0, 4]
            .iter()
            .enumerate()
            .map(|(i, &count)| TimeCount {
                time: i as i64,
                count,
            })
            .collect();
        let counts: Vec<i64> = cumulative(&points).iter().map(|p| p.count).collect();
        assert_eq!(counts, [1, 1, 5]);
    }

    #[test]
    fn sizes_are_printed_like_postgres_does() {
        assert_eq!(pretty_bytes(0), "0 bytes");
        assert_eq!(pretty_bytes(1023), "1023 bytes");
        assert_eq!(pretty_bytes(8192), "8.0 kB");
        assert_eq!(pretty_bytes(1_572_864), "1.5 MB");
        assert_eq!(pretty_bytes(300 * 1024 * 1024), "300 MB");
        assert_eq!(pretty_bytes(-5), "0 bytes");
    }

    #[test]
    fn views_per_active_profile_is_rounded_and_safe_for_an_empty_month() {
        let month = |views, active_profiles| MonthViews {
            month: 0,
            views,
            chart_views: views,
            active_profiles,
        };
        assert_eq!(month(0, 0).per_profile(), 0);
        assert_eq!(month(10, 4).per_profile(), 3);
        assert_eq!(month(9, 4).per_profile(), 2);
        // the average is of the limited views, not of all of them
        let flooded = MonthViews {
            views: 2_300_040,
            ..month(10_040, 2)
        };
        assert_eq!(flooded.per_profile(), 5_020);
    }
}
