//! "Delete profile": the confirmation with GitHub, the deletion, the restore by signing in again and the erasure after 30 days.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use sqlx::PgPool;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::db::{profile, session, views};
use u8views::github::{BoxFuture, GithubClient, GithubError, GithubUser};
use u8views::provider::GitProvider;
use u8views::web::auth::csrf_token;
use u8views::web::{AppState, router};

fn at(day: u8, hour: u8, minute: u8) -> OffsetDateTime {
    let date = Date::from_calendar_date(2026, Month::March, day).unwrap();
    PrimitiveDateTime::new(date, Time::from_hms(hour, minute, 0).unwrap()).assume_utc()
}

/// GitHub answers with the account that is "signed in at GitHub" right now.
struct FakeGithub(Mutex<(String, String)>);

impl GithubClient for FakeGithub {
    fn authorize_url(&self, state: &str, challenge: &str) -> Option<String> {
        Some(format!("https://github.test/a?state={state}&c={challenge}"))
    }
    fn fetch_user<'a>(
        &'a self,
        _code: &'a str,
        _verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        let (id, login) = self.0.lock().unwrap().clone();
        Box::pin(async move { Ok(GithubUser { id, login }) })
    }
}

struct Site {
    router: Router,
    pool: PgPool,
    github: Arc<FakeGithub>,
    now: Arc<Mutex<OffsetDateTime>>,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn location(&self) -> Option<&str> {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
    }
    fn set_cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.starts_with(&format!("{name}=")))
            .map(str::to_owned)
    }
}

impl Site {
    fn new(pool: PgPool) -> Self {
        let github = Arc::new(FakeGithub(Mutex::new(("2".into(), "alice".into()))));
        let now = Arc::new(Mutex::new(at(10, 12, 0)));
        let clock_now = now.clone();
        let router = router(AppState {
            stats_cache: Default::default(),
            oauth_limit: Default::default(),
            pool: pool.clone(),
            clock: Clock::from_fn(move || *clock_now.lock().unwrap()),
            github: github.clone(),
            secure_cookies: true,
            fixtures: false,
            admin_github_ids: Arc::from(["1".to_string()]),
            readme_source: Arc::new(u8views::github::NoReadmeSource),
        });
        Self {
            router,
            pool,
            github,
            now,
        }
    }

    fn now(&self) -> OffsetDateTime {
        *self.now.lock().unwrap()
    }

    fn advance(&self, seconds: i64) {
        *self.now.lock().unwrap() += time::Duration::seconds(seconds);
    }

    async fn user(&self, id: &str, login: &str) -> (i64, String) {
        let profile =
            profile::upsert_login(&self.pool, GitProvider::Github, id, login, None, self.now())
                .await
                .unwrap();
        let sid = format!("sid-{login}");
        session::create(
            &self.pool,
            &sid,
            profile,
            self.now(),
            self.now() + time::Duration::days(30),
        )
        .await
        .unwrap();
        (profile, sid)
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn get(&self, path: &str, cookie: Option<String>) -> Reply {
        let mut request = Request::get(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn post_delete(&self, sid: &str, csrf: &str) -> Reply {
        self.send(
            Request::post("/delete")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::COOKIE, format!("u8views_session={sid}"))
                .body(Body::from(format!("csrf={csrf}")))
                .unwrap(),
        )
        .await
    }

    /// Runs the confirmation flow for the session `sid` as the account that is signed in at GitHub now.
    async fn confirm(&self, sid: &str) -> Reply {
        let session_cookie = format!("u8views_session={sid}");
        let login = self
            .get("/login/github?purpose=delete", Some(session_cookie.clone()))
            .await;
        assert_eq!(login.status, StatusCode::TEMPORARY_REDIRECT);
        let flow = login
            .set_cookie("u8views_oauth")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim_start_matches("u8views_oauth=")
            .to_owned();
        assert!(flow.ends_with(".delete"), "{flow}");
        let state = flow.split('.').next().unwrap().to_owned();
        self.get(
            &format!("/oauth/callback/github?code=x&state={state}"),
            Some(format!("{session_cookie}; u8views_oauth={flow}")),
        )
        .await
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }
}

#[sqlx::test]
async fn the_owner_is_offered_the_button_on_their_own_page_only(pool: PgPool) {
    let site = Site::new(pool);
    let (_, sid) = site.user("2", "alice").await;
    site.user("3", "bob").await;
    let cookie = format!("u8views_session={sid}");
    assert!(
        site.get("/github/alice", Some(cookie.clone()))
            .await
            .body
            .contains("href=\"/delete\"")
    );
    // folded away: a <details> after the guide, not a link between the statistics and the guide
    let body = site.get("/github/alice", Some(cookie.clone())).await.body;
    let zone = body.find("<details class=\"c-danger\"").unwrap();
    assert!(body.find("class=\"c-guide\"").unwrap() < zone);
    assert!(body[zone..].contains("href=\"/delete\""));
    assert!(
        !site
            .get("/github/bob", Some(cookie))
            .await
            .body
            .contains("href=\"/delete\"")
    );
    assert!(
        !site
            .get("/github/alice", None)
            .await
            .body
            .contains("href=\"/delete\"")
    );
}

#[sqlx::test]
async fn the_page_asks_for_a_confirmation_with_github_first(pool: PgPool) {
    let site = Site::new(pool);
    let (_, sid) = site.user("2", "alice").await;
    let signed_out = site.get("/delete", None).await;
    assert_eq!(signed_out.status, StatusCode::SEE_OTHER);

    let reply = site
        .get("/delete", Some(format!("u8views_session={sid}")))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("Confirm with GitHub"));
    assert!(reply.body.contains("/login/github?purpose=delete"));
    assert!(
        !reply.body.contains("Delete my profile"),
        "no final button before the confirmation"
    );
    assert!(reply.body.contains("erased for good"));
    assert!(!reply.body.contains("style=\""));
    // the design system: components, not the old account classes
    assert!(reply.body.contains("class=\"c-button\""));
    assert!(!reply.body.contains("account__"));
}

#[sqlx::test]
async fn without_a_fresh_confirmation_nothing_is_deleted(pool: PgPool) {
    let site = Site::new(pool);
    let (profile_id, sid) = site.user("2", "alice").await;

    // no confirmation at all
    let reply = site.post_delete(&sid, &csrf_token(&sid)).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.body.contains("Nothing was deleted"));
    assert!(reply.body.contains("href=\"/delete\""));

    // "Cancel" on the page of GitHub
    let reply = site
        .get(
            "/oauth/callback/github?error=access_denied&state=x",
            Some(format!(
                "u8views_session={sid}; u8views_oauth=x.verifier.0.delete"
            )),
        )
        .await;
    assert!(reply.body.contains("You cancelled the confirmation"));
    assert!(reply.body.contains("href=\"/delete\""));

    // a confirmation, but the wrong token
    assert_eq!(site.confirm(&sid).await.location(), Some("/delete"));
    assert_eq!(
        site.post_delete(&sid, "wrong").await.status,
        StatusCode::FORBIDDEN
    );

    // a confirmation, but eleven minutes old
    site.advance(11 * 60);
    assert_eq!(
        site.post_delete(&sid, &csrf_token(&sid)).await.status,
        StatusCode::FORBIDDEN
    );
    let page = site
        .get("/delete", Some(format!("u8views_session={sid}")))
        .await;
    assert!(
        page.body.contains("Confirm with GitHub"),
        "expired: asks again"
    );

    let hidden: Option<OffsetDateTime> =
        sqlx::query_scalar("SELECT deletion_requested_at FROM profiles WHERE id = $1")
            .bind(profile_id)
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!(hidden, None);
}

#[sqlx::test]
async fn confirming_as_another_github_account_is_refused(pool: PgPool) {
    let site = Site::new(pool);
    let (_, sid) = site.user("2", "alice").await;
    *site.github.0.lock().unwrap() = ("3".into(), "mallory".into());
    let reply = site.confirm(&sid).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    // a page with the way on, for somebody who is still logged in
    assert!(reply.body.contains("another GitHub account"));
    assert!(reply.body.contains("href=\"/delete\""));
    assert!(reply.body.contains("action=\"/logout\""));
    let page = site
        .get("/delete", Some(format!("u8views_session={sid}")))
        .await;
    assert!(!page.body.contains("Delete my profile"));
    // the confirmation flow never creates a profile or a session
    assert_eq!(site.count("SELECT COUNT(*) FROM profiles").await, 1);
    assert_eq!(site.count("SELECT COUNT(*) FROM sessions").await, 1);
}

#[sqlx::test]
async fn a_confirmed_user_deletes_the_profile_which_disappears_at_once(pool: PgPool) {
    let site = Site::new(pool);
    let (profile_id, sid) = site.user("2", "alice").await;
    let (other, _) = site.user("3", "bob").await;
    views::record(&site.pool, profile_id, site.now())
        .await
        .unwrap()
        .unwrap();

    assert_eq!(site.confirm(&sid).await.location(), Some("/delete"));
    let page = site
        .get("/delete", Some(format!("u8views_session={sid}")))
        .await;
    assert!(page.body.contains("Delete my profile"));
    assert!(
        page.body
            .contains(&format!("value=\"{}\"", csrf_token(&sid)))
    );

    let reply = site.post_delete(&sid, &csrf_token(&sid)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location(), Some("/deleted"));
    assert!(
        reply
            .set_cookie("u8views_session")
            .unwrap()
            .contains("Max-Age=0")
    );

    // hidden: no page, no badge, no list, no session
    assert_eq!(
        site.get("/github/alice", None).await.status,
        StatusCode::NOT_FOUND
    );
    let badge = site
        .get("/api/v1/github/profiles/2/views/total-count.svg", None)
        .await;
    assert!(badge.body.contains("profile not found"));
    assert_eq!(
        site.get("/delete", Some(format!("u8views_session={sid}")))
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(site.count("SELECT COUNT(*) FROM sessions WHERE profile_id = (SELECT id FROM profiles WHERE username = 'alice')").await, 0);
    assert!(!site.get("/", None).await.body.contains("alice"));

    // the others are untouched
    assert_eq!(site.get("/github/bob", None).await.status, StatusCode::OK);
    let _ = other;

    // the data is still there for the grace period
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profile_hourly_views")
            .await,
        1
    );

    // the thank-you page is public
    let done = site.get("/deleted", None).await;
    assert_eq!(done.status, StatusCode::OK);
    assert!(done.body.contains("Your profile is deleted"));
    // the permission stays at GitHub until the user removes it there
    assert!(
        done.body
            .contains("href=\"https://github.com/settings/applications\"")
    );
}

#[sqlx::test]
async fn signing_in_again_within_the_grace_period_restores_the_profile(pool: PgPool) {
    let site = Site::new(pool);
    let (profile_id, sid) = site.user("2", "alice").await;
    site.confirm(&sid).await;
    site.post_delete(&sid, &csrf_token(&sid)).await;
    assert_eq!(
        site.get("/github/alice", None).await.status,
        StatusCode::NOT_FOUND
    );

    site.advance(5 * 86_400);
    let login = site.get("/login/github", None).await;
    let flow = login
        .set_cookie("u8views_oauth")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("u8views_oauth=")
        .to_owned();
    let state = flow.split('.').next().unwrap().to_owned();
    let back = site
        .get(
            &format!("/oauth/callback/github?code=x&state={state}"),
            Some(format!("u8views_oauth={flow}")),
        )
        .await;
    assert_eq!(back.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(site.get("/github/alice", None).await.status, StatusCode::OK);
    let hidden: Option<OffsetDateTime> =
        sqlx::query_scalar("SELECT deletion_requested_at FROM profiles WHERE id = $1")
            .bind(profile_id)
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!(hidden, None);
    // erasure leaves it alone now, however much time passes
    assert_eq!(
        u8views::erasure::erase_due(&site.pool, site.now() + time::Duration::days(90))
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test]
async fn the_data_is_erased_after_thirty_days_and_nothing_is_kept(pool: PgPool) {
    let site = Site::new(pool);
    let (alice, sid) = site.user("2", "alice").await;
    let (bob, _) = site.user("3", "bob").await;
    views::record(&site.pool, alice, site.now())
        .await
        .unwrap()
        .unwrap();
    views::record(&site.pool, bob, site.now())
        .await
        .unwrap()
        .unwrap();
    site.confirm(&sid).await;
    site.post_delete(&sid, &csrf_token(&sid)).await;
    let requested = site.now();

    // too early: a day short of the grace period
    let early = requested + u8views::erasure::GRACE - time::Duration::days(1);
    assert_eq!(
        u8views::erasure::erase_due(&site.pool, early)
            .await
            .unwrap(),
        0
    );
    assert_eq!(site.count("SELECT COUNT(*) FROM profiles").await, 2);

    let erased = u8views::erasure::erase_due(&site.pool, requested + u8views::erasure::GRACE)
        .await
        .unwrap();
    assert_eq!(erased, 1);
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profiles WHERE username = 'alice'")
            .await,
        0
    );
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profile_hourly_views")
            .await,
        1,
        "only bob's hours are left"
    );
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profile_view_counters")
            .await,
        1
    );
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profile_username_history WHERE username_lower = 'alice'")
            .await,
        0
    );

    // nothing is kept about the erased profile: no log, no hash
    let log_table: Option<String> = sqlx::query_scalar("SELECT TO_REGCLASS('erasure_log')::TEXT")
        .fetch_one(&site.pool)
        .await
        .unwrap();
    assert_eq!(log_table, None);

    // nothing left to do
    assert_eq!(
        u8views::erasure::erase_due(&site.pool, requested + time::Duration::days(365))
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test]
async fn a_profile_that_cannot_be_erased_does_not_stop_the_others(pool: PgPool) {
    let site = Site::new(pool);
    // the longest hidden comes first: it is the one that fails
    for (id, login) in [("2", "stuck"), ("3", "bob"), ("4", "carol")] {
        let (_, sid) = site.user(id, login).await;
        *site.github.0.lock().unwrap() = (id.into(), login.into());
        site.confirm(&sid).await;
        let reply = site.post_delete(&sid, &csrf_token(&sid)).await;
        assert_eq!(reply.location(), Some("/deleted"));
        site.advance(60);
    }
    for sql in [
        "CREATE FUNCTION refuse() RETURNS TRIGGER LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'refused'; END $$",
        "CREATE TRIGGER refuse BEFORE DELETE ON profiles FOR EACH ROW WHEN (OLD.username = 'stuck') EXECUTE FUNCTION refuse()",
    ] {
        sqlx::query(sql).execute(&site.pool).await.unwrap();
    }

    let due = site.now() + u8views::erasure::GRACE;
    assert_eq!(
        u8views::erasure::erase_due(&site.pool, due).await.unwrap(),
        2
    );
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profiles WHERE username = 'stuck'")
            .await,
        1
    );
    assert_eq!(site.count("SELECT COUNT(*) FROM profiles").await, 1);

    // and it goes in a later round, once the obstacle is gone
    sqlx::query("DROP TRIGGER refuse ON profiles")
        .execute(&site.pool)
        .await
        .unwrap();
    assert_eq!(
        u8views::erasure::erase_due(&site.pool, due).await.unwrap(),
        1
    );
}

/// A sign-in that clears `deletion_requested_at` while the erasure runs must win: the statement waits for the row lock and then
/// finds the profile restored.
#[sqlx::test]
async fn a_profile_restored_while_the_erasure_runs_is_not_erased(pool: PgPool) {
    let site = Site::new(pool);
    let (alice, sid) = site.user("2", "alice").await;
    site.confirm(&sid).await;
    site.post_delete(&sid, &csrf_token(&sid)).await;
    let due = site.now() + u8views::erasure::GRACE;

    // the sign-in: restores the profile and holds the row until it commits
    let mut sign_in = site.pool.begin().await.unwrap();
    sqlx::query("UPDATE profiles SET deletion_requested_at = NULL WHERE id = $1")
        .bind(alice)
        .execute(&mut *sign_in)
        .await
        .unwrap();

    let pool = site.pool.clone();
    let erasure = tokio::spawn(async move { u8views::erasure::erase_due(&pool, due).await });
    // the erasure has picked the profile (it is still due for everybody else) and waits for the lock
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    sign_in.commit().await.unwrap();

    assert_eq!(erasure.await.unwrap().unwrap(), 0);
    assert_eq!(
        site.count("SELECT COUNT(*) FROM profiles WHERE username = 'alice'")
            .await,
        1
    );
}

#[sqlx::test]
async fn the_worker_removes_the_sessions_that_have_expired_and_keeps_the_others(pool: PgPool) {
    let site = Site::new(pool);
    let (alice, _) = site.user("2", "alice").await;
    let now = site.now();
    session::create(&site.pool, "old", alice, now, now - time::Duration::days(1))
        .await
        .unwrap();
    session::create(&site.pool, "ends-now", alice, now, now)
        .await
        .unwrap();
    session::create(
        &site.pool,
        "new",
        alice,
        now,
        now + time::Duration::days(30),
    )
    .await
    .unwrap();
    // `site.user` made one more session that is still valid
    assert_eq!(site.count("SELECT COUNT(*) FROM sessions").await, 4);

    assert_eq!(session::delete_expired(&site.pool, now).await.unwrap(), 2);
    assert_eq!(site.count("SELECT COUNT(*) FROM sessions").await, 2);
    assert!(
        session::find_profile(&site.pool, "new", now)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(session::delete_expired(&site.pool, now).await.unwrap(), 0);
}
