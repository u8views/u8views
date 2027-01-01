//! The badge and statistics endpoints against a real PostgreSQL (`#[sqlx::test]` gives every test its own database with
//! the migrations applied). Run with `just test`.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sqlx::PgPool;
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::db::{profile, views};
use u8views::provider::GitProvider;
use u8views::web::{AppState, router};
use u8views::windows::truncate_to_hour;

const CAMO: &str = "github-camo (3f2a9c1b)";
const GITHUB_ID: &str = "583231";

struct Harness {
    router: Router,
    pool: PgPool,
    /// Unix seconds of the test clock.
    now: Arc<AtomicI64>,
}

/// A GitHub profile with its counters row, as sign-in leaves it (production goes through `profile::upsert_login`, which
/// also keeps the username history and the referral; the tests that need those sign in through the router). Fails when the
/// identity already exists.
async fn create_profile(
    pool: &PgPool,
    provider_user_id: &str,
    username: &str,
    now: OffsetDateTime,
) -> i64 {
    sqlx::query_scalar(
        r#"
        WITH new_profile AS (
            INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at)
            VALUES ($1, $2, $3, $4, $4)
            RETURNING id
        ), counters AS (
            INSERT INTO profile_view_counters (profile_id, windows_hour)
            SELECT np.id, $5
            FROM new_profile AS np
        )
        SELECT np.id FROM new_profile AS np
        "#,
    )
    .bind(GitProvider::Github)
    .bind(provider_user_id)
    .bind(username)
    .bind(now)
    .bind(truncate_to_hour(now))
    .fetch_one(pool)
    .await
    .unwrap()
}

fn utc(y: i32, m: u8, d: u8, h: u8, mi: u8) -> OffsetDateTime {
    let date = Date::from_calendar_date(y, Month::try_from(m).unwrap(), d).unwrap();
    PrimitiveDateTime::new(date, Time::from_hms(h, mi, 0).unwrap()).assume_utc()
}

impl Harness {
    fn new(pool: PgPool, start: OffsetDateTime) -> Self {
        let now = Arc::new(AtomicI64::new(start.unix_timestamp()));
        let clock_now = now.clone();
        let clock = Clock::from_fn(move || {
            OffsetDateTime::from_unix_timestamp(clock_now.load(Ordering::SeqCst)).unwrap()
        });
        let router = router(AppState {
            stats_cache: Default::default(),
            oauth_limit: Default::default(),
            pool: pool.clone(),
            clock,
            github: Arc::new(u8views::github::Unconfigured),
            secure_cookies: false,
            fixtures: false,
            admin_github_ids: Arc::from([]),
            readme_source: Arc::new(u8views::github::NoReadmeSource),
        });
        Self { router, pool, now }
    }

    fn set_time(&self, time: OffsetDateTime) {
        self.now.store(time.unix_timestamp(), Ordering::SeqCst);
    }

    fn time(&self) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(self.now.load(Ordering::SeqCst)).unwrap()
    }

    async fn profile(&self) -> i64 {
        create_profile(&self.pool, GITHUB_ID, "octocat", self.time()).await
    }

    async fn get(
        &self,
        path: &str,
        user_agent: Option<&str>,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        let mut request = Request::get(path);
        if let Some(agent) = user_agent {
            request = request.header(header::USER_AGENT, agent);
        }
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn count_json(&self, user_agent: Option<&str>) -> serde_json::Value {
        let (status, _, body) = self.get(&url("count.json"), user_agent).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    /// The truth the cached counters must agree with: sums over the hourly rows.
    async fn brute_force(&self, profile: i64) -> (i64, i64, i64, i64) {
        let w = u8views::windows::Windows::at(self.time());
        sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT COALESCE(SUM(views) FILTER (WHERE hour >= $2), 0)::BIGINT,
                    COALESCE(SUM(views) FILTER (WHERE hour >= $3), 0)::BIGINT,
                    COALESCE(SUM(views) FILTER (WHERE hour >= $4), 0)::BIGINT,
                    COALESCE(SUM(views) FILTER (WHERE hour >= $5), 0)::BIGINT
             FROM profile_hourly_views WHERE profile_id = $1",
        )
        .bind(profile)
        .bind(w.hour)
        .bind(w.day_from)
        .bind(w.week_from)
        .bind(w.month_from)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
}

fn url(file: &str) -> String {
    format!("/api/v1/github/profiles/{GITHUB_ID}/views/{file}")
}

#[sqlx::test]
async fn unknown_profile_on_an_image_url_is_an_error_badge(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    for file in [
        "day-count.svg",
        "week-count.svg",
        "month-count.svg",
        "total-count.svg",
        "day-week-month-total-count.svg",
        "pixel.svg",
    ] {
        let (status, headers, body) = h.get(&url(file), Some(CAMO)).await;
        // 200: GitHub's image proxy shows only 2xx responses, any other status would hide the message
        assert_eq!(status, StatusCode::OK, "{file}");
        assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml", "{file}");
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "no-cache, no-store, must-revalidate"
        );
        assert!(body.starts_with("<svg"), "{file}");
        assert!(body.contains("profile not found"), "{file}");
    }
}

#[sqlx::test]
async fn unknown_profile_on_a_json_url_is_a_404(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    for file in ["count.json", "stats.json"] {
        let (status, headers, body) = h.get(&url(file), Some(CAMO)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{file}");
        assert_eq!(headers[header::CONTENT_TYPE], "application/json");
        assert_eq!(body, r#"{"error_message":"Profile not found"}"#);
    }
}

#[sqlx::test]
async fn an_address_with_a_nul_character_names_nobody(pool: PgPool) {
    // PostgreSQL text cannot hold NUL: such a query fails, and that must not look like a fault of the database
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;
    for id in ["%00", &format!("{GITHUB_ID}%00")] {
        for file in ["count.json", "stats.json"] {
            let path = format!("/api/v1/github/profiles/{id}/views/{file}");
            let (status, _, body) = h.get(&path, Some(CAMO)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(body, r#"{"error_message":"Profile not found"}"#);
        }
        let path = format!("/api/v1/github/profiles/{id}/views/total-count.svg");
        let (status, _, body) = h.get(&path, Some(CAMO)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(body.contains("profile not found"), "{path}");
    }
    for path in ["/github/%00", "/github/octocat%00"] {
        assert_eq!(h.get(path, None).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

#[sqlx::test]
async fn a_database_failure_is_a_500_and_still_a_badge_on_image_urls(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;
    // the counters table is gone: the lookup works, the counting fails
    sqlx::query("DROP TABLE profile_view_counters")
        .execute(&h.pool)
        .await
        .unwrap();

    let (status, headers, body) = h.get(&url("day-count.svg"), Some(CAMO)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml");
    assert!(body.contains("temporarily unavailable"));

    let (status, headers, body) = h.get(&url("count.json"), Some(CAMO)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body, r#"{"error_message":"Database error"}"#);
}

#[sqlx::test]
async fn only_camo_requests_count(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;

    let before = h.count_json(Some("Mozilla/5.0")).await;
    assert_eq!(before["total_count"], 0);
    h.count_json(None).await;
    h.get(&url("day-count.svg"), Some("curl/8")).await;
    assert_eq!(h.count_json(Some("Mozilla/5.0")).await["total_count"], 0);

    let first = h.count_json(Some(CAMO)).await;
    assert_eq!(first["total_count"], 1);
    assert_eq!(first["day_count"], 1);
    assert_eq!(first["week_count"], 1);
    assert_eq!(first["month_count"], 1);
    let second = h.count_json(Some(CAMO)).await;
    assert_eq!(second["total_count"], 2);
    assert_eq!(h.count_json(None).await["total_count"], 2);
}

#[sqlx::test]
async fn every_badge_url_counts_a_camo_view_once(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;
    let files = [
        "day-count.svg",
        "week-count.svg",
        "month-count.svg",
        "total-count.svg",
        "day-week-month-total-count.svg",
        "pixel.svg",
        "count.json",
    ];
    for file in files {
        let (status, _, _) = h.get(&url(file), Some(CAMO)).await;
        assert_eq!(status, StatusCode::OK, "{file}");
    }
    assert_eq!(h.count_json(None).await["total_count"], files.len() as i64);
}

#[sqlx::test]
async fn badges_are_uncacheable_svg(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;
    for file in [
        "day-count.svg",
        "week-count.svg",
        "month-count.svg",
        "total-count.svg",
        "day-week-month-total-count.svg",
        "pixel.svg",
    ] {
        let (status, headers, body) = h.get(&url(file), None).await;
        assert_eq!(status, StatusCode::OK, "{file}");
        assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml", "{file}");
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "no-cache, no-store, must-revalidate"
        );
        assert_eq!(headers[header::PRAGMA], "no-cache");
        assert_eq!(headers[header::EXPIRES], "0");
        assert!(body.starts_with("<svg"), "{file}");
    }
}

#[sqlx::test]
async fn badges_show_the_counts(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;
    for _ in 0..3 {
        h.get(&url("pixel.svg"), Some(CAMO)).await;
    }
    let (_, _, day) = h.get(&url("day-count.svg"), None).await;
    assert!(day.contains("Views per day") && day.contains(">3<"));
    let (_, _, all) = h.get(&url("day-week-month-total-count.svg"), None).await;
    assert_eq!(all.matches(">3<").count(), 4);
    let (_, _, total) = h.get(&url("total-count.svg"), None).await;
    assert!(total.contains("Total views") && total.contains(">3<"));
}

#[sqlx::test]
async fn windows_roll_over_hours_days_and_weeks(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 1, 22, 30));
    let profile = h.profile().await;

    // (time of the view, expected hour / day / week / month / total counters after it)
    let steps = [
        // two views in one hour
        (utc(2026, 12, 1, 22, 30), (1, 1, 1, 1, 1)),
        (utc(2026, 12, 1, 22, 59), (2, 2, 2, 2, 2)),
        // the next hour of the same day: the hour window restarts
        (utc(2026, 12, 1, 23, 0), (1, 3, 3, 3, 3)),
        // after midnight: the day window goes on, it is the last 24 hours
        (utc(2026, 12, 2, 0, 5), (1, 4, 4, 4, 4)),
        // a day later: the hour of the first views is the oldest one of the day window, an hour later it is out
        (utc(2026, 12, 2, 22, 10), (1, 5, 5, 5, 5)),
        (utc(2026, 12, 2, 23, 10), (1, 4, 6, 6, 6)),
    ];
    for (time, expected) in steps {
        h.set_time(time);
        h.get(&url("pixel.svg"), Some(CAMO)).await;
        let c = views::counts(&h.pool, profile, time)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (c.hour, c.day, c.week, c.month, c.total),
            expected,
            "at {time}"
        );
        let (hour, day, week, month) = h.brute_force(profile).await;
        assert_eq!(
            (c.hour, c.day, c.week, c.month),
            (hour, day, week, month),
            "at {time}, against the hourly rows"
        );
    }

    // no view since: the first two views leave the week and the month an hour after they are 7 days and a calendar month old
    for (time, expected) in [
        (utc(2026, 12, 8, 22, 59), (0, 0, 6, 6, 6)),
        (utc(2026, 12, 8, 23, 0), (0, 0, 4, 6, 6)),
        (utc(2027, 1, 1, 22, 59), (0, 0, 0, 6, 6)),
        (utc(2027, 1, 1, 23, 0), (0, 0, 0, 4, 6)),
    ] {
        h.set_time(time);
        let c = views::counts(&h.pool, profile, time)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (c.hour, c.day, c.week, c.month, c.total),
            expected,
            "at {time}"
        );
    }

    // a month later only the new view is left in every window, the total keeps everything
    h.set_time(utc(2027, 1, 10, 12, 0));
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    let c = views::counts(&h.pool, profile, h.time())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((c.hour, c.day, c.week, c.month, c.total), (1, 1, 1, 1, 7));
}

#[sqlx::test]
async fn reading_after_the_hour_changed_is_fresh_and_writes_nothing(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let profile = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;

    h.set_time(h.time() + Duration::hours(1));
    let json = h.count_json(None).await;
    assert_eq!(
        (json["day_count"].as_i64(), json["total_count"].as_i64()),
        (Some(1), Some(1))
    );
    let cached: (OffsetDateTime, i64) = sqlx::query_as(
        "SELECT windows_hour, hour_views FROM profile_view_counters WHERE profile_id = $1",
    )
    .bind(profile)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(cached, (utc(2026, 12, 3, 10, 0), 1));
}

#[sqlx::test]
async fn total_is_the_same_as_the_total_of_counts_and_needs_no_windows(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    assert_eq!(views::total(&h.pool, id).await.unwrap(), Some(0));
    for _ in 0..3 {
        h.get(&url("pixel.svg"), Some(CAMO)).await;
    }
    // inside the cached hour, then long after it (stale windows): the total does not depend on the windows
    for time in [h.time(), h.time() + Duration::days(40)] {
        let counts = views::counts(&h.pool, id, time).await.unwrap().unwrap();
        assert_eq!(
            views::total(&h.pool, id).await.unwrap(),
            Some(counts.total),
            "{time}"
        );
        assert_eq!(counts.total, 3);
    }
    // no counters row: nothing
    assert_eq!(views::total(&h.pool, id + 1000).await.unwrap(), None);
}

#[sqlx::test]
async fn the_history_counts_agree_with_counts_inside_and_after_the_cached_hour(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    for _ in 0..3 {
        h.get(&url("pixel.svg"), Some(CAMO)).await;
    }
    // inside the cached hour, then after the hour, the day and the week have rolled over without a view
    for time in [
        h.time(),
        h.time() + Duration::hours(1),
        h.time() + Duration::days(1),
        h.time() + Duration::days(8),
    ] {
        let history = profile::recent_with_views(&h.pool, GitProvider::Github, 10, time)
            .await
            .unwrap();
        let expected = views::counts(&h.pool, id, time).await.unwrap().unwrap();
        assert_eq!(history.len(), 1, "{time}");
        assert_eq!(history[0].profile.id, id);
        assert_eq!(history[0].counts, expected, "{time}");
        assert_eq!(expected.total, 3);
    }
}

async fn cached_windows(h: &Harness, profile: i64) -> (OffsetDateTime, i64, i64, i64, i64, i64) {
    sqlx::query_as(
        "SELECT windows_hour, total_views, hour_views, day_views, week_views, month_views
         FROM profile_view_counters WHERE profile_id = $1",
    )
    .bind(profile)
    .fetch_one(&h.pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn the_history_refreshes_stale_windows_in_the_cache(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    // a profile without views is not in the list and is not touched
    let quiet = create_profile(&h.pool, "2", "quiet", h.time()).await;
    for _ in 0..3 {
        h.get(&url("pixel.svg"), Some(CAMO)).await;
    }
    let quiet_before = cached_windows(&h, quiet).await;

    // every round adds one view after the check, so the total is 3, 4, 5
    for (round, later) in [Duration::hours(2), Duration::days(1), Duration::days(40)]
        .into_iter()
        .enumerate()
    {
        h.set_time(utc(2026, 12, 3, 10, 15) + later);
        let history = profile::recent_with_views(&h.pool, GitProvider::Github, 10, h.time())
            .await
            .unwrap();
        assert_eq!(history.len(), 1, "{later}");
        let (hour, day, week, month) = h.brute_force(id).await;
        assert_eq!(
            (
                history[0].counts.hour,
                history[0].counts.day,
                history[0].counts.week,
                history[0].counts.month
            ),
            (hour, day, week, month),
            "{later}"
        );
        // the cache holds the same numbers now, under the current hour
        let cached = cached_windows(&h, id).await;
        assert_eq!(
            cached,
            (
                truncate_to_hour(h.time()),
                3 + round as i64,
                hour,
                day,
                week,
                month
            ),
            "{later}"
        );
        // so a view of that profile takes the fast path and keeps the windows true
        h.get(&url("pixel.svg"), Some(CAMO)).await;
        let counts = views::counts(&h.pool, id, h.time()).await.unwrap().unwrap();
        let (hour, day, week, month) = h.brute_force(id).await;
        assert_eq!(
            (counts.hour, counts.day, counts.week, counts.month),
            (hour, day, week, month),
            "{later}"
        );
        assert_eq!(
            counts.total,
            views::total(&h.pool, id).await.unwrap().unwrap()
        );
    }
    assert_eq!(cached_windows(&h, quiet).await, quiet_before);
}

#[sqlx::test]
async fn the_history_refresh_does_not_lose_concurrent_views(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    // the next hour: the list and the views below all start with stale windows
    h.set_time(utc(2026, 12, 3, 11, 5));

    let mut tasks = Vec::new();
    for i in 0..30 {
        let router = h.router.clone();
        let pool = h.pool.clone();
        let now = h.time();
        tasks.push(tokio::spawn(async move {
            if i % 3 == 0 {
                profile::recent_with_views(&pool, GitProvider::Github, 10, now)
                    .await
                    .unwrap();
                StatusCode::OK
            } else {
                let request = Request::get(url("pixel.svg"))
                    .header(header::USER_AGENT, CAMO)
                    .body(Body::empty())
                    .unwrap();
                router.oneshot(request).await.unwrap().status()
            }
        }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap(), StatusCode::OK);
    }

    // 20 views of the 30 requests, plus the first one
    let cached = cached_windows(&h, id).await;
    let (hour, day, week, month) = h.brute_force(id).await;
    assert_eq!(
        cached,
        (truncate_to_hour(h.time()), 21, hour, day, week, month)
    );
    assert_eq!((hour, day), (20, 21));
}

#[sqlx::test]
async fn an_unknown_or_hidden_profile_fails_before_anything_is_written(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    let now = h.time();
    // the identity is resolved first: an unknown ID, and another provider with the same user ID (another identity), are not found
    let find = |provider, user_id: &'static str| {
        let pool = h.pool.clone();
        async move {
            profile::find_visible_id(&pool, provider, user_id)
                .await
                .unwrap()
        }
    };
    assert_eq!(find(GitProvider::Github, "1").await, None);
    assert_eq!(find(GitProvider::Gitlab, GITHUB_ID).await, None);
    assert_eq!(find(GitProvider::Github, GITHUB_ID).await, Some(id));

    // an error badge (the SVG endpoints answer 200 with it), not a counted view
    let (_, _, body) = h
        .get("/api/v1/github/profiles/1/views/pixel.svg", Some(CAMO))
        .await;
    assert!(body.contains("profile not found"));

    sqlx::query("UPDATE profiles SET deletion_requested_at = $2 WHERE id = $1")
        .bind(id)
        .bind(now)
        .execute(&h.pool)
        .await
        .unwrap();
    // the cached hour (fast path) and a later hour (slow path)
    for time in [now, now + Duration::hours(2)] {
        h.set_time(time);
        let (_, _, body) = h.get(&url("pixel.svg"), Some(CAMO)).await;
        assert!(body.contains("profile not found"), "{time}");
    }
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM profile_hourly_views")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(h.brute_force(id).await, (0, 0, 0, 0));
}

#[sqlx::test]
async fn concurrent_views_are_not_lost(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let profile = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    // the next hour: every request below starts with stale windows
    h.set_time(utc(2026, 12, 3, 11, 5));

    let mut tasks = Vec::new();
    for _ in 0..20 {
        let router = h.router.clone();
        tasks.push(tokio::spawn(async move {
            let request = Request::get(url("pixel.svg"))
                .header(header::USER_AGENT, CAMO)
                .body(Body::empty())
                .unwrap();
            router.oneshot(request).await.unwrap().status()
        }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap(), StatusCode::OK);
    }

    let counts = views::counts(&h.pool, profile, h.time())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((counts.hour, counts.day, counts.total), (20, 21, 21));
    let (hour, day, week, month) = h.brute_force(profile).await;
    assert_eq!(
        (counts.hour, counts.day, counts.week, counts.month),
        (hour, day, week, month)
    );
}

/// A request reads the clock, then waits for a connection: it may reach the database after a view of the next hour.
#[sqlx::test]
async fn a_late_view_of_the_previous_hour_is_not_lost(pool: PgPool) {
    for (before, after) in [
        // a new hour, a new day, a new year
        (utc(2026, 12, 3, 13, 59), utc(2026, 12, 3, 14, 0)),
        (utc(2026, 12, 3, 23, 59), utc(2026, 12, 4, 0, 0)),
        (utc(2026, 12, 31, 23, 59), utc(2027, 1, 1, 0, 0)),
    ] {
        sqlx::query("DELETE FROM profiles")
            .execute(&pool)
            .await
            .unwrap();
        let h = Harness::new(pool.clone(), before);
        let profile = h.profile().await;
        for time in [before, after, before] {
            h.set_time(time);
            h.count_json(Some(CAMO)).await;
        }

        h.set_time(after);
        // a read, the next view and a read again: the late view moved the cached windows back, nobody may see that
        for (agent, total) in [(None, 3), (Some(CAMO), 4), (None, 4)] {
            let json = h.count_json(agent).await;
            let (_, day, week, month) = h.brute_force(profile).await;
            assert_eq!(json["day_count"], day, "{after}");
            assert_eq!(json["week_count"], week, "{after}");
            assert_eq!(json["month_count"], month, "{after}");
            assert_eq!((month, json["total_count"].as_i64()), (total, Some(total)));
        }
    }
}

#[sqlx::test]
async fn concurrent_views_on_both_sides_of_an_hour_are_not_lost(pool: PgPool) {
    const VIEWS: i64 = 200;
    let (before, after) = (utc(2026, 12, 3, 13, 59), utc(2026, 12, 3, 14, 0));
    let h = Harness::new(pool.clone(), before);
    let profile = h.profile().await;

    let mut tasks = Vec::new();
    for i in 0..VIEWS {
        let pool = pool.clone();
        tasks.push(tokio::spawn(async move {
            // the pages that refresh the cached windows run in between
            if i % 5 == 0 {
                views::counts_warming_cache(&pool, profile, after)
                    .await
                    .unwrap();
                profile::recent_with_views(&pool, GitProvider::Github, 10, after)
                    .await
                    .unwrap();
            }
            let now = if i % 3 == 0 { before } else { after };
            views::record(&pool, profile, now).await.unwrap().unwrap();
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }

    let counts = views::counts(&h.pool, profile, after)
        .await
        .unwrap()
        .unwrap();
    h.set_time(after);
    assert_eq!(
        (counts.hour, counts.day, counts.week, counts.month),
        h.brute_force(profile).await
    );
    assert_eq!((counts.day, counts.total), (VIEWS, VIEWS));
}

/// A view that is committed while a page refreshes the cached windows is in them: the sum must not read a snapshot from before the lock.
#[sqlx::test]
async fn a_refresh_at_the_turn_of_the_hour_keeps_the_last_views_of_the_old_one(pool: PgPool) {
    let (before, after) = (utc(2026, 12, 3, 13, 59), utc(2026, 12, 3, 14, 0));
    let h = Harness::new(pool.clone(), before);
    let profile = h.profile().await;
    // newer profiles with a month of views: the list refreshes them first, so there is time for a view before it comes to ours
    for i in 0..20 {
        let id = create_profile(&pool, &format!("9{i}"), &format!("newer{i}"), before).await;
        sqlx::query(
            "INSERT INTO profile_hourly_views (profile_id, hour, views)
             SELECT $1, $2 - n * INTERVAL '1 hour', 1 FROM GENERATE_SERIES(1, 700) AS n",
        )
        .bind(id)
        .bind(truncate_to_hour(before))
        .execute(&pool)
        .await
        .unwrap();
        views::record(&pool, id, before).await.unwrap().unwrap();
    }
    for round in 0..60 {
        // all the cached windows are of the old hour again
        views::record(&pool, profile, before)
            .await
            .unwrap()
            .unwrap();
        sqlx::query("UPDATE profile_view_counters SET windows_hour = $1")
            .bind(truncate_to_hour(before))
            .execute(&pool)
            .await
            .unwrap();
        let list = tokio::spawn({
            let pool = pool.clone();
            async move { profile::recent_with_views(&pool, GitProvider::Github, 32, after).await }
        });
        // one view: a second one would sum the windows anew and hide the loss
        tokio::time::sleep(std::time::Duration::from_micros(250 * (round % 20))).await;
        views::record(&pool, profile, before)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(list.await.unwrap().unwrap().len(), 21);
        // every view is of the last day, whichever hour the cache is at
        let (_, total, _, day, week, month) = cached_windows(&h, profile).await;
        assert_eq!((day, week, month), (total, total, total), "round {round}");
    }
}

#[sqlx::test]
async fn a_busy_hour_turns_the_badge_into_a_pixel(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let profile = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    sqlx::query("UPDATE profile_view_counters SET hour_views = 1025 WHERE profile_id = $1")
        .bind(profile)
        .execute(&h.pool)
        .await
        .unwrap();

    for file in ["total-count.svg", "day-week-month-total-count.svg"] {
        let (_, _, body) = h.get(&url(file), None).await;
        assert!(body.contains(r#"width="1" height="1""#), "{file}");
    }
    // the single-period badges are not limited
    let (_, _, day) = h.get(&url("day-count.svg"), None).await;
    assert!(day.contains("Views per day"));
}

#[sqlx::test]
async fn a_profile_waiting_for_deletion_is_hidden_and_not_counted(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let profile = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    sqlx::query("UPDATE profiles SET deletion_requested_at = $2 WHERE id = $1")
        .bind(profile)
        .bind(h.time())
        .execute(&h.pool)
        .await
        .unwrap();

    let (status, _, _) = h.get(&url("count.json"), Some(CAMO)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let total: i64 =
        sqlx::query_scalar("SELECT total_views FROM profile_view_counters WHERE profile_id = $1")
            .bind(profile)
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert_eq!(total, 1);
}

#[sqlx::test]
async fn stats_json_is_an_hourly_series_with_empty_hours(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    h.set_time(utc(2026, 12, 3, 12, 40));
    h.get(&url("pixel.svg"), Some(CAMO)).await;

    let (status, _, body) = h.get(&url("stats.json"), None).await;
    assert_eq!(status, StatusCode::OK);
    let series: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    // 2026-11-03 12:00 .. 2026-12-03 12:00, both ends included: 30 days * 24 + 1 hours
    assert_eq!(series.len(), 30 * 24 + 1);
    assert_eq!(series[0]["time"], utc(2026, 11, 3, 12, 0).unix_timestamp());
    let last = series.last().unwrap();
    assert_eq!(
        (last["time"].as_i64(), last["count"].as_i64()),
        (Some(utc(2026, 12, 3, 12, 0).unix_timestamp()), Some(1))
    );
    let at_ten = series
        .iter()
        .find(|p| p["time"] == utc(2026, 12, 3, 10, 0).unix_timestamp())
        .unwrap();
    assert_eq!(at_ten["count"], 2);
    let at_eleven = series
        .iter()
        .find(|p| p["time"] == utc(2026, 12, 3, 11, 0).unix_timestamp())
        .unwrap();
    assert_eq!(at_eleven["count"], 0);
    assert_eq!(
        series
            .iter()
            .map(|p| p["count"].as_i64().unwrap())
            .sum::<i64>(),
        3
    );
}

#[sqlx::test]
async fn forgetting_a_profile_removes_its_counters(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let profile = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(profile)
        .execute(&h.pool)
        .await
        .unwrap();

    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM profile_view_counters) + (SELECT COUNT(*) FROM profile_hourly_views)",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let (status, _, _) = h.get(&url("count.json"), Some(CAMO)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

async fn add_profile(
    h: &Harness,
    provider_user_id: &str,
    name: &str,
    created: OffsetDateTime,
) -> i64 {
    create_profile(&h.pool, provider_user_id, name, created).await
}

fn points(body: &str) -> Vec<(i64, i64)> {
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["time"].as_i64().unwrap(), p["count"].as_i64().unwrap()))
        .collect()
}

#[sqlx::test]
async fn users_stats_is_a_daily_series_of_registrations(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    add_profile(&h, "1", "a", utc(2026, 12, 3, 9, 0)).await;
    add_profile(&h, "2", "b", utc(2026, 12, 3, 0, 0)).await;
    add_profile(&h, "3", "c", utc(2026, 11, 20, 23, 59)).await;
    // before the series: not counted; hidden by "forget me": counted until erased
    add_profile(&h, "4", "old", utc(2026, 10, 1, 12, 0)).await;
    let hidden = add_profile(&h, "5", "gone", utc(2026, 12, 1, 12, 0)).await;
    sqlx::query("UPDATE profiles SET deletion_requested_at = $2 WHERE id = $1")
        .bind(hidden)
        .bind(utc(2026, 12, 2, 0, 0))
        .execute(&h.pool)
        .await
        .unwrap();

    let (status, _, body) = h.get("/api/v1/users/stats.json", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let series = points(&body);
    // 2026-11-03 .. 2026-12-03 inclusive: 31 days
    assert_eq!(series.len(), 31);
    assert_eq!(series[0].0, utc(2026, 11, 3, 0, 0).unix_timestamp());
    assert_eq!(series[30], (utc(2026, 12, 3, 0, 0).unix_timestamp(), 2));
    assert_eq!(series[17], (utc(2026, 11, 20, 0, 0).unix_timestamp(), 1));
    assert_eq!(series[28], (utc(2026, 12, 1, 0, 0).unix_timestamp(), 1));
    assert_eq!(series.iter().map(|p| p.1).sum::<i64>(), 4);
}

#[sqlx::test]
async fn referrals_stats_counts_the_profiles_a_profile_referred(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let referrer = h.profile().await;
    let a = add_profile(&h, "1", "a", utc(2026, 12, 2, 8, 0)).await;
    let b = add_profile(&h, "2", "b", utc(2026, 12, 2, 20, 0)).await;
    let other = add_profile(&h, "3", "c", utc(2026, 12, 3, 1, 0)).await;
    let stranger = add_profile(&h, "4", "d", utc(2026, 12, 3, 2, 0)).await;
    for (referred, by) in [(a, referrer), (b, referrer), (other, stranger)] {
        sqlx::query("INSERT INTO profile_referrals (referred_profile_id, referrer_profile_id) VALUES ($1, $2)")
            .bind(referred)
            .bind(by)
            .execute(&h.pool)
            .await
            .unwrap();
    }

    let path = format!("/api/v1/github/profiles/{GITHUB_ID}/referrals/stats.json");
    let (status, _, body) = h.get(&path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let series = points(&body);
    assert_eq!(series.len(), 31);
    assert_eq!(series[29], (utc(2026, 12, 2, 0, 0).unix_timestamp(), 2));
    assert_eq!(series[30].1, 0);
    assert_eq!(series.iter().map(|p| p.1).sum::<i64>(), 2);

    let (status, _, body) = h
        .get("/api/v1/github/profiles/999/referrals/stats.json", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("error_message"));
}

#[sqlx::test]
async fn the_profile_counts_agree_with_the_brute_force_and_warm_the_cache(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    for _ in 0..3 {
        h.get(&url("pixel.svg"), Some(CAMO)).await;
    }
    // no counters row: nothing
    assert_eq!(
        views::counts_warming_cache(&h.pool, id + 1000, h.time())
            .await
            .unwrap(),
        None
    );
    // inside the cached hour, then after the hour, the day, the week and the month have rolled over without a view
    for later in [
        Duration::minutes(10),
        Duration::hours(1),
        Duration::days(1),
        Duration::days(8),
        Duration::days(40),
    ] {
        h.set_time(utc(2026, 12, 3, 10, 15) + later);
        let counts = views::counts_warming_cache(&h.pool, id, h.time())
            .await
            .unwrap()
            .unwrap();
        let (hour, day, week, month) = h.brute_force(id).await;
        assert_eq!(
            (
                counts.hour,
                counts.day,
                counts.week,
                counts.month,
                counts.total
            ),
            (hour, day, week, month, 3),
            "{later}"
        );
        // the same numbers as the read that writes nothing
        assert_eq!(
            counts,
            views::counts(&h.pool, id, h.time()).await.unwrap().unwrap(),
            "{later}"
        );
        // and the cache holds them under the current hour now
        assert_eq!(
            cached_windows(&h, id).await,
            (truncate_to_hour(h.time()), 3, hour, day, week, month),
            "{later}"
        );
    }
}

#[sqlx::test]
async fn the_profile_page_warms_the_stale_windows(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;

    // the next day, nobody has looked at the profile: the windows are stale
    h.set_time(utc(2026, 12, 4, 12, 5));
    assert_eq!(cached_windows(&h, id).await.0, utc(2026, 12, 3, 10, 0));
    let (status, _, _) = h.get("/github/octocat", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cached_windows(&h, id).await,
        (utc(2026, 12, 4, 12, 0), 1, 0, 0, 1, 1)
    );
    // the badge read still writes nothing (see reading_after_the_hour_changed_is_fresh_and_writes_nothing)
}

#[sqlx::test]
async fn a_locked_row_is_not_waited_for_and_the_profile_counts_stay_true(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    h.set_time(utc(2026, 12, 3, 12, 5));

    // somebody holds the counters row (a view in the middle of its transaction)
    let mut tx = h.pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM profile_view_counters WHERE profile_id = $1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();

    let counts = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        views::counts_warming_cache(&h.pool, id, h.time()),
    )
    .await
    .expect("the page must not wait for the lock")
    .unwrap()
    .unwrap();
    let (hour, day, week, month) = h.brute_force(id).await;
    assert_eq!(
        (
            counts.hour,
            counts.day,
            counts.week,
            counts.month,
            counts.total
        ),
        (hour, day, week, month, 1)
    );
    tx.rollback().await.unwrap();
    // the row was skipped, not refreshed
    assert_eq!(cached_windows(&h, id).await.0, utc(2026, 12, 3, 10, 0));
}

#[sqlx::test]
async fn the_profile_page_does_not_lose_concurrent_views(pool: PgPool) {
    let h = Harness::new(pool, utc(2026, 12, 3, 10, 15));
    let id = h.profile().await;
    h.get(&url("pixel.svg"), Some(CAMO)).await;
    // the next hour: the page reads and the views below all start with stale windows
    h.set_time(utc(2026, 12, 3, 11, 5));

    let mut tasks = Vec::new();
    for i in 0..30 {
        let router = h.router.clone();
        let pool = h.pool.clone();
        let now = h.time();
        tasks.push(tokio::spawn(async move {
            if i % 3 == 0 {
                views::counts_warming_cache(&pool, id, now).await.unwrap();
                StatusCode::OK
            } else {
                let request = Request::get(url("pixel.svg"))
                    .header(header::USER_AGENT, CAMO)
                    .body(Body::empty())
                    .unwrap();
                router.oneshot(request).await.unwrap().status()
            }
        }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap(), StatusCode::OK);
    }

    // 20 views of the 30 requests, plus the first one
    let cached = cached_windows(&h, id).await;
    let (hour, day, week, month) = h.brute_force(id).await;
    assert_eq!(
        cached,
        (utc(2026, 12, 3, 11, 0), 21, hour, day, week, month)
    );
    assert_eq!(hour, 20);
}
