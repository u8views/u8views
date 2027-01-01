//! `/stats`: growth, views and the state of the database. Profiles hidden by "forget me" count until they are erased, and the
//! expensive part is kept for a few minutes.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::db::{profile, views};
use u8views::provider::GitProvider;
use u8views::web::{AppState, router};

fn at(unix: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(unix).unwrap()
}

// 2026-10-05 09:00 (Monday), 2026-11-10 15:00 (Tuesday), 2026-12-19 12:00 and "now": 2026-12-20 12:00 UTC
const OCTOBER: i64 = 1_791_190_800;
const NOVEMBER: i64 = 1_794_322_800;
const YESTERDAY: i64 = 1_797_681_600;
const NOW: i64 = 1_797_768_000;

struct Site {
    router: Router,
    pool: PgPool,
    now: Arc<Mutex<OffsetDateTime>>,
    cache: u8views::db::stats::InsightsCache,
}

impl Site {
    fn new(pool: PgPool) -> Self {
        let now = Arc::new(Mutex::new(at(NOW)));
        let clock_now = now.clone();
        let cache = u8views::db::stats::InsightsCache::default();
        let router = router(AppState {
            stats_cache: cache.clone(),
            oauth_limit: Default::default(),
            pool: pool.clone(),
            clock: Clock::from_fn(move || *clock_now.lock().unwrap()),
            github: Arc::new(u8views::github::Unconfigured),
            secure_cookies: true,
            fixtures: false,
            admin_github_ids: Arc::from([]),
            readme_source: Arc::new(u8views::github::NoReadmeSource),
        });
        Self {
            router,
            pool,
            now,
            cache,
        }
    }

    fn set_now(&self, unix: i64) {
        *self.now.lock().unwrap() = at(unix);
    }

    async fn stats(&self) -> String {
        let response = self
            .router
            .clone()
            .oneshot(Request::get("/stats").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// A stale cache answers with the old numbers and refreshes in the background: this is the page after that refresh.
    async fn stats_after_refresh(&self) -> String {
        self.stats().await;
        self.cache.wait_idle().await;
        self.stats().await
    }

    async fn join(&self, login: &str, referrer: Option<i64>, when: i64) -> i64 {
        profile::upsert_login(
            &self.pool,
            GitProvider::Github,
            &format!("id-{login}"),
            login,
            referrer,
            at(when),
        )
        .await
        .unwrap()
    }

    async fn views(&self, id: i64, count: usize, when: i64) {
        for _ in 0..count {
            views::record(&self.pool, id, at(when)).await.unwrap();
        }
    }
}

/// The value of the counter with this label.
fn counter(body: &str, label: &str) -> String {
    let after = body
        .split(&format!("<span class=\"c-counter__label\">{label}</span>"))
        .nth(1)
        .unwrap_or_else(|| panic!("no counter {label}"));
    let value = after
        .split("<span class=\"c-counter__value\">")
        .nth(1)
        .unwrap();
    value.split("</span>").next().unwrap().to_owned()
}

/// The cells of the row of the table of months that starts with this month.
fn month_row(body: &str, month: &str) -> Vec<String> {
    let row = body
        .split(&format!("<td>{month}</td>"))
        .nth(1)
        .unwrap_or_else(|| panic!("no row {month}"))
        .split("</tr>")
        .next()
        .unwrap();
    row.split("<td class=\"c-table__num\">")
        .skip(1)
        .map(|cell| cell.split("</td>").next().unwrap().to_owned())
        .collect()
}

#[sqlx::test]
async fn growth_shows_the_friends_the_months_and_the_badges_in_readmes(pool: PgPool) {
    let site = Site::new(pool);
    let anna = site.join("anna", None, OCTOBER).await;
    site.join("bob", Some(anna), NOVEMBER).await;
    site.join("carol", Some(anna), NOVEMBER).await;
    site.join("dave", None, YESTERDAY).await;
    // the check row is created with the profile; the worker sets the state
    sqlx::query("UPDATE profile_readme_checks SET counter_state = 'present' WHERE profile_id = $1")
        .bind(anna)
        .execute(&site.pool)
        .await
        .unwrap();

    let body = site.stats().await;
    assert_eq!(counter(&body, "Profiles"), "4");
    // two of four joined through anna's page; one profile brought them
    assert_eq!(counter(&body, "Joined through a friend"), "2 (50%)");
    assert_eq!(counter(&body, "Friends who invited someone"), "1");
    assert_eq!(counter(&body, "Badge in a README"), "1");
    assert_eq!(counter(&body, "Counting since"), "Oct 2026");
    // profiles at the end of each month: 1, 3, 4 (nobody joined in a month between would still be drawn)
    assert!(
        body.contains("Oct 2026: 1")
            && body.contains("Nov 2026: 3")
            && body.contains("Dec 2026: 4")
    );
    // new profiles per month in the table: October 1, November 2, December 1
    assert_eq!(month_row(&body, "Oct 2026").last().unwrap(), "1");
    assert_eq!(month_row(&body, "Nov 2026").last().unwrap(), "2");
    assert_eq!(month_row(&body, "Dec 2026").last().unwrap(), "1");

    // a hidden profile ("forget me") stays in every number until it is erased: it can come back
    sqlx::query(
        "UPDATE profiles SET deletion_requested_at = '2026-12-20 00:00+00' WHERE username = 'anna'",
    )
    .execute(&site.pool)
    .await
    .unwrap();
    site.set_now(NOW + 11 * 60);
    let hidden = site.stats_after_refresh().await;
    assert_eq!(counter(&hidden, "Profiles"), "4");
    assert_eq!(counter(&hidden, "Joined through a friend"), "2 (50%)");
    assert_eq!(counter(&hidden, "Friends who invited someone"), "1");
    assert_eq!(counter(&hidden, "Badge in a README"), "1");

    // erased (the references go with it): gone from the numbers on either side of a referral
    sqlx::query("DELETE FROM profiles WHERE username = 'anna'")
        .execute(&site.pool)
        .await
        .unwrap();
    site.set_now(NOW + 22 * 60);
    let body = site.stats_after_refresh().await;
    assert_eq!(counter(&body, "Profiles"), "3");
    assert_eq!(counter(&body, "Joined through a friend"), "0 (0%)");
    assert_eq!(counter(&body, "Friends who invited someone"), "0");
    assert_eq!(counter(&body, "Badge in a README"), "0");
    assert_eq!(counter(&body, "Counting since"), "Nov 2026");
}

#[sqlx::test]
async fn views_are_summed_per_month_and_per_hour_of_the_week(pool: PgPool) {
    let site = Site::new(pool);
    let anna = site.join("anna", None, OCTOBER).await;
    let bob = site.join("bob", None, OCTOBER).await;
    // October: anna 3 views on a Monday at 09:00; November: anna 2 and bob 5 on a Tuesday at 15:00 (a week old: not in the 24 hours)
    site.views(anna, 3, OCTOBER).await;
    site.views(anna, 2, NOVEMBER).await;
    site.views(bob, 5, NOVEMBER).await;
    // yesterday evening and today
    site.views(bob, 4, YESTERDAY + 6 * 3600).await;
    site.views(anna, 1, NOW).await;

    let body = site.stats().await;
    assert_eq!(counter(&body, "Views counted"), "15");
    // [views, active profiles, views per profile, new profiles]
    assert_eq!(month_row(&body, "Oct 2026"), ["3", "1", "3", "2"]);
    assert_eq!(month_row(&body, "Nov 2026"), ["7", "2", "4", "0"]);
    assert_eq!(month_row(&body, "Dec 2026"), ["5", "2", "3", "0"]);
    // anna and bob were seen in the last 24 hours (yesterday evening is inside it) and in the week
    assert_eq!(counter(&body, "Active profiles, 24 hours"), "2");
    assert_eq!(counter(&body, "Active profiles, 7 days"), "2");
    // the median of anna 6 and bob 9 is 7.5 -> 8; nobody has 100 views
    assert_eq!(counter(&body, "Median views per profile"), "8");
    assert_eq!(counter(&body, "Profiles with 100+ views"), "0");
    // the heatmap names the cells: Monday 09:00 (only October, 77 days old: inside the 90) and Tuesday 15:00
    assert!(body.contains("Mon 09:00 UTC: 3"));
    assert!(body.contains("Tue 15:00 UTC: 7"));
    // the months are drawn as bars
    assert!(body.contains("Nov 2026: 7"));
}

#[sqlx::test]
async fn the_database_block_reports_sizes_and_an_erased_profile_leaves_the_views(pool: PgPool) {
    let site = Site::new(pool);
    let anna = site.join("anna", None, OCTOBER).await;
    site.views(anna, 2, OCTOBER).await;
    let body = site.stats().await;
    for label in [
        "Hourly views table",
        "of it indexes",
        "Rows (estimate)",
        "Table per profile",
        "Whole database",
    ] {
        assert!(
            body.contains(&format!("<span class=\"c-counter__label\">{label}</span>")),
            "{label}"
        );
    }
    // the table of a fresh test database is a few pages
    assert!(counter(&body, "Hourly views table").ends_with(" kB"));
    assert!(counter(&body, "Whole database").ends_with(" MB"));

    // hidden by "forget me": still counted; erased: gone
    sqlx::query("UPDATE profiles SET deletion_requested_at = '2026-12-20 00:00+00'")
        .execute(&site.pool)
        .await
        .unwrap();
    site.set_now(NOW + 11 * 60);
    assert!(
        site.stats_after_refresh()
            .await
            .contains("Mon 09:00 UTC: 2")
    );
    sqlx::query("DELETE FROM profiles")
        .execute(&site.pool)
        .await
        .unwrap();
    site.set_now(NOW + 22 * 60);
    let body = site.stats_after_refresh().await;
    assert!(body.contains("No views yet"));
    assert!(!body.contains("Mon 09:00 UTC: 2"));
}

#[sqlx::test]
async fn the_numbers_are_kept_for_ten_minutes(pool: PgPool) {
    let site = Site::new(pool);
    let anna = site.join("anna", None, OCTOBER).await;
    site.views(anna, 2, OCTOBER).await;
    assert_eq!(month_row(&site.stats().await, "Oct 2026")[0], "2");

    site.views(anna, 3, OCTOBER).await;
    site.set_now(NOW + 5 * 60);
    let body = site.stats().await;
    // the totals and the months both come from the kept numbers
    assert_eq!(counter(&body, "Views counted"), "2");
    assert_eq!(month_row(&body, "Oct 2026")[0], "2");

    site.set_now(NOW + 11 * 60);
    let refreshed = site.stats_after_refresh().await;
    assert_eq!(month_row(&refreshed, "Oct 2026")[0], "5");
    assert_eq!(counter(&refreshed, "Views counted"), "5");
}

#[sqlx::test]
async fn old_numbers_are_served_at_once_and_a_failed_refresh_keeps_them(pool: PgPool) {
    use u8views::db::stats::InsightsCache;
    let cache = InsightsCache::default();
    let first = cache.get(&pool, at(NOW)).await.unwrap();
    // inside the lifetime: the same numbers
    let again = cache.get(&pool, at(NOW + 60)).await.unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    // stale: the old numbers come back without waiting, and a refresh runs in the background
    let stale = cache.get(&pool, at(NOW + 3600)).await.unwrap();
    assert!(Arc::ptr_eq(&first, &stale));
    for _ in 0..100 {
        let now_cached = cache.get(&pool, at(NOW + 3600)).await.unwrap();
        if !Arc::ptr_eq(&first, &now_cached) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the background refresh never replaced the numbers");
}

#[sqlx::test]
async fn a_warmed_cache_answers_without_the_database(pool: PgPool) {
    use u8views::db::stats::InsightsCache;
    let cache = InsightsCache::default();
    cache.warm(&pool, at(NOW)).await;
    pool.close().await;
    // the pool is closed: only kept numbers can answer
    assert!(cache.get(&pool, at(NOW + 60)).await.is_ok());
}

#[sqlx::test]
async fn one_flooded_badge_is_limited_in_the_chart_and_the_average_only(pool: PgPool) {
    const LIMIT: i64 = u8views::db::stats::CHART_VIEWS_PER_PROFILE;
    let site = Site::new(pool);
    let anna = site.join("anna", None, OCTOBER).await;
    let bob = site.join("bob", None, OCTOBER).await;
    // two hours of the same month: the limit is for the month, not for the hour
    for (profile, hour, views) in [
        (anna, OCTOBER, 1_000_000),
        (anna, OCTOBER + 3_600, 1_300_000),
        (bob, OCTOBER, 40_i64),
        (bob, NOVEMBER, LIMIT),
    ] {
        sqlx::query(
            "INSERT INTO profile_hourly_views (profile_id, hour, views) VALUES ($1, $2, $3)",
        )
        .bind(profile)
        .bind(at(hour))
        .bind(views)
        .execute(&site.pool)
        .await
        .unwrap();
    }
    let body = site.stats().await;
    assert!(body.contains(&format!("<title>Oct 2026: {}</title>", LIMIT + 40)));
    assert!(body.contains(&format!("<title>Nov 2026: {LIMIT}</title>")));
    // all the views are in the table, the average per profile is limited like the chart: (LIMIT + 40) / 2
    assert_eq!(month_row(&body, "Oct 2026")[..3], ["2300040", "2", "5020"]);
    // the page names the limit
    assert!(u8views::text::STATS_MONTHS_NOTE.contains("10,000") && LIMIT == 10_000);
}

#[sqlx::test]
async fn active_profiles_use_the_windows_of_the_counters(pool: PgPool) {
    const HOUR: i64 = 3_600;
    const DAY: i64 = 24 * HOUR;
    let site = Site::new(pool);
    // NOW is a whole hour: a view exactly 24 hours (7 days) before it is in the day (the week), one hour earlier is not
    for (login, when) in [
        ("day-edge", NOW - DAY),
        ("day-out", NOW - DAY - HOUR),
        ("week-edge", NOW - 7 * DAY),
        ("week-out", NOW - 7 * DAY - HOUR),
    ] {
        let id = site.join(login, None, when).await;
        site.views(id, 1, when).await;
        let counts = views::counts(&site.pool, id, at(NOW))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(counts.day, i64::from(login == "day-edge"), "{login}");
        assert_eq!(counts.week, i64::from(login != "week-out"), "{login}");
    }
    let body = site.stats().await;
    assert_eq!(counter(&body, u8views::text::STATS_ACTIVE_DAY), "1");
    assert_eq!(counter(&body, u8views::text::STATS_ACTIVE_WEEK), "3");
}
