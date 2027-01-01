//! Sign in with GitHub, sessions and the profile pages against a real PostgreSQL. GitHub itself is a fake: the real
//! exchange needs an OAuth application and is checked by hand.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use sqlx::PgPool;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::github::{BoxFuture, GithubClient, GithubError, GithubUser};
use u8views::web::{AppState, router};

/// Answers every exchange with the user it was given; remembers the last code and verifier it saw.
struct FakeGithub {
    user: Mutex<Result<GithubUser, String>>,
    seen: Mutex<Option<(String, String)>>,
}

impl FakeGithub {
    fn new(id: &str, login: &str) -> Arc<Self> {
        Arc::new(Self {
            user: Mutex::new(Ok(GithubUser {
                id: id.to_string(),
                login: login.to_string(),
            })),
            seen: Mutex::new(None),
        })
    }

    fn sign_in_as(&self, id: &str, login: &str) {
        *self.user.lock().unwrap() = Ok(GithubUser {
            id: id.to_string(),
            login: login.to_string(),
        });
    }

    fn fail(&self) {
        *self.user.lock().unwrap() = Err("boom".to_string());
    }
}

impl GithubClient for FakeGithub {
    fn authorize_url(&self, state: &str, code_challenge: &str) -> Option<String> {
        Some(format!(
            "https://github.test/authorize?state={state}&code_challenge={code_challenge}"
        ))
    }

    fn fetch_user<'a>(
        &'a self,
        code: &'a str,
        code_verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        *self.seen.lock().unwrap() = Some((code.to_string(), code_verifier.to_string()));
        let result = self.user.lock().unwrap().clone().map_err(GithubError);
        Box::pin(async move { result })
    }
}

struct Harness {
    router: Router,
    pool: PgPool,
    github: Arc<FakeGithub>,
}

fn now() -> OffsetDateTime {
    let date = Date::from_calendar_date(2026, Month::March, 10).unwrap();
    PrimitiveDateTime::new(date, Time::from_hms(12, 30, 0).unwrap()).assume_utc()
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn location(&self) -> &str {
        self.headers
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
    }

    /// The `name=value` of a cookie set by this reply (None when absent or cleared).
    fn cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.starts_with(&format!("{name}=")))
            .map(|c| c.to_string())
    }

    fn cookie_value(&self, name: &str) -> Option<String> {
        let cookie = self.cookie(name)?;
        let value = cookie.split(';').next()?.split_once('=')?.1.to_string();
        (!value.is_empty()).then_some(value)
    }
}

impl Harness {
    fn new(pool: PgPool) -> Self {
        Self::with_github(pool, FakeGithub::new("583231", "octocat"))
    }

    /// The same site with empty statistics numbers: `/stats` keeps them for ten minutes and the clock here does not move.
    fn with_fresh_stats(&self) -> Self {
        Self::with_github(self.pool.clone(), self.github.clone())
    }

    fn with_github(pool: PgPool, github: Arc<FakeGithub>) -> Self {
        let router = router(AppState {
            stats_cache: Default::default(),
            oauth_limit: Default::default(),
            pool: pool.clone(),
            clock: Clock::from_fn(now),
            github: github.clone(),
            secure_cookies: true,
            fixtures: false,
            admin_github_ids: Arc::from([]),
            readme_source: Arc::new(u8views::github::NoReadmeSource),
        });
        Self {
            router,
            pool,
            github,
        }
    }

    async fn get(&self, path: &str, cookie: Option<&str>) -> Reply {
        let mut request = Request::get(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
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
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(), // binary files (fonts) are only checked by status
        }
    }

    /// Runs the whole flow (login, then callback) and returns the callback reply; `referrer` as in `/login/github?referrer=`.
    async fn sign_in(&self, referrer: Option<i64>) -> Reply {
        let path = match referrer {
            Some(id) => format!("/login/github?referrer={id}"),
            None => "/login/github".to_string(),
        };
        let login = self.get(&path, None).await;
        assert_eq!(login.status, StatusCode::TEMPORARY_REDIRECT);
        let flow = login.cookie_value("u8views_oauth").unwrap();
        let state = flow.split('.').next().unwrap();
        self.get(
            &format!("/oauth/callback/github?code=abc&state={state}"),
            Some(&format!("u8views_oauth={flow}")),
        )
        .await
    }

    /// A GET that came through the proxy from this client address (`X-Forwarded-For`, as Caddy sets it).
    async fn get_from(&self, address: &str, path: &str) -> Reply {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::get(path)
                    .header("x-forwarded-for", address)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn post_form(&self, path: &str, cookie: Option<&str>, body: &str) -> Reply {
        let mut request =
            Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::from(body.to_owned())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[sqlx::test]
async fn login_redirects_to_github_with_state_and_pkce(pool: PgPool) {
    let h = Harness::new(pool);
    let reply = h.get("/login/github", None).await;
    assert_eq!(reply.status, StatusCode::TEMPORARY_REDIRECT);
    let flow = reply.cookie_value("u8views_oauth").unwrap();
    let mut parts = flow.split('.');
    let (state, verifier, referrer) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    assert_eq!(referrer, "0");
    assert!(reply.location().contains(&format!("state={state}")));
    assert!(reply.location().contains("code_challenge="));
    assert!(
        !reply.location().contains(verifier),
        "the verifier stays in the cookie"
    );
    let cookie = reply.cookie("u8views_oauth").unwrap();
    for attribute in ["HttpOnly", "SameSite=Lax", "Secure"] {
        assert!(cookie.contains(attribute), "{cookie}");
    }
}

#[sqlx::test]
async fn bad_referrers_are_ignored(pool: PgPool) {
    let h = Harness::new(pool);
    for value in ["abc", "-5", "0", "1%3Bevil"] {
        let reply = h
            .get(&format!("/login/github?referrer={value}"), None)
            .await;
        let flow = reply.cookie_value("u8views_oauth").unwrap();
        assert!(flow.ends_with(".0.login"), "{value}: {flow}");
    }
}

#[sqlx::test]
async fn callback_without_the_login_cookie_or_with_another_state_is_refused(pool: PgPool) {
    let h = Harness::new(pool);
    assert_eq!(
        h.get("/oauth/callback/github?code=abc&state=x", None)
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let login = h.get("/login/github", None).await;
    let flow = login.cookie_value("u8views_oauth").unwrap();
    let reply = h
        .get(
            "/oauth/callback/github?code=abc&state=forged",
            Some(&format!("u8views_oauth={flow}")),
        )
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(h.count("sessions").await, 0);
    assert_eq!(h.count("profiles").await, 0);
    // no `code` at all (the user denied access)
    let state = flow.split('.').next().unwrap();
    let reply = h
        .get(
            &format!("/oauth/callback/github?state={state}"),
            Some(&format!("u8views_oauth={flow}")),
        )
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    // a page of the site with a button to try again, not a bare line
    assert!(reply.body.contains("Logging in failed"));
    assert!(reply.body.contains("href=\"/login/github\""));
    assert!(reply.body.contains("noindex"));
    assert!(reply.headers.contains_key(header::CONTENT_SECURITY_POLICY));
}

#[sqlx::test]
async fn cancelling_at_github_is_not_called_a_failure(pool: PgPool) {
    let h = Harness::new(pool);
    let login = h.get("/login/github", None).await;
    let flow = login.cookie_value("u8views_oauth").unwrap();
    let state = flow.split('.').next().unwrap();
    let reply = h
        .get(
            &format!("/oauth/callback/github?error=access_denied&state={state}"),
            Some(&format!("u8views_oauth={flow}")),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("You cancelled the login"));
    assert!(!reply.body.contains("failed"));
    assert!(reply.body.contains("href=\"/login/github\""));
    assert!(reply.cookie("u8views_oauth").unwrap().contains("Max-Age=0"));
    assert_eq!(h.count("profiles").await, 0);
}

#[sqlx::test]
async fn github_failure_creates_nothing(pool: PgPool) {
    let h = Harness::new(pool);
    h.github.fail();
    let reply = h.sign_in(None).await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert!(
        !reply.body.contains("boom"),
        "internal errors are not shown"
    );
    assert_eq!(h.count("profiles").await, 0);
}

#[sqlx::test]
async fn sign_in_creates_profile_counters_history_and_session(pool: PgPool) {
    let h = Harness::new(pool);
    let reply = h.sign_in(None).await;
    assert_eq!(reply.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(reply.location(), "/github/octocat");

    // the verifier from the login cookie was passed to GitHub
    let (code, verifier) = h.github.seen.lock().unwrap().clone().unwrap();
    assert_eq!(code, "abc");
    assert_eq!(verifier.len(), 43);

    assert_eq!(h.count("profiles").await, 1);
    assert_eq!(h.count("profile_view_counters").await, 1);
    assert_eq!(h.count("profile_username_history").await, 1);
    assert_eq!(h.count("profile_referrals").await, 0);
    assert_eq!(h.count("sessions").await, 1);

    let session = reply.cookie("u8views_session").unwrap();
    for attribute in ["HttpOnly", "SameSite=Lax", "Secure", "Max-Age=31536000"] {
        assert!(session.contains(attribute), "{session}");
    }
    // the table holds the hash, not the id
    let sid = reply.cookie_value("u8views_session").unwrap();
    let stored: Vec<u8> = sqlx::query_scalar("SELECT sid_hash FROM sessions")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(stored, u8views::db::session::hash_sid(&sid));
    assert_ne!(stored, sid.as_bytes());
    // the login cookie is spent
    assert!(reply.cookie("u8views_oauth").unwrap().contains("Max-Age=0"));
}

#[sqlx::test]
async fn second_sign_in_keeps_the_profile_and_follows_a_rename(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    h.github.sign_in_as("583231", "Octo-Renamed");
    let reply = h.sign_in(None).await;
    assert_eq!(reply.location(), "/github/Octo-Renamed");
    assert_eq!(h.count("profiles").await, 1);
    assert_eq!(h.count("profile_view_counters").await, 1);
    assert_eq!(h.count("profile_username_history").await, 2);
    assert_eq!(h.count("sessions").await, 2);

    // the old page sends visitors to the new name, in any letter case
    let old = h.get("/github/OCTOCAT", None).await;
    assert_eq!(old.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(old.location(), "/github/Octo-Renamed");
    // and a browser asks again: names come back, a kept 301 would send it in circles
    assert_eq!(old.headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(
        h.get("/github/octo-renamed", None).await.status,
        StatusCode::OK
    );
}

#[sqlx::test]
async fn referral_is_recorded_for_a_new_profile_only(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    let referrer: i64 = sqlx::query_scalar("SELECT id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();

    // a new profile that came from the first one's page
    h.github.sign_in_as("2", "alice");
    h.sign_in(Some(referrer)).await;
    assert_eq!(h.count("profile_referrals").await, 1);

    // an existing profile signing in through someone's link does not become their referral
    h.github.sign_in_as("583231", "octocat");
    let alice: i64 = sqlx::query_scalar("SELECT id FROM profiles WHERE username = 'alice'")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    h.sign_in(Some(alice)).await;
    assert_eq!(h.count("profile_referrals").await, 1);

    // an unknown referrer changes nothing
    h.github.sign_in_as("3", "bob");
    h.sign_in(Some(999_999)).await;
    assert_eq!(h.count("profile_referrals").await, 1);
    assert_eq!(h.count("profiles").await, 3);
}

#[sqlx::test]
async fn the_session_cookie_shows_who_is_signed_in_and_logout_ends_it(pool: PgPool) {
    let h = Harness::new(pool);
    let signed_in = h.sign_in(None).await;
    let sid = signed_in.cookie_value("u8views_session").unwrap();
    let cookie = format!("u8views_session={sid}");

    let own = h.get("/github/octocat", Some(&cookie)).await;
    assert_eq!(own.status, StatusCode::OK);
    assert!(
        own.body.contains("js-code-for-copy"),
        "the owner sees the embed code"
    );
    // logging out is a POST with the token of this session, not a link
    let token = u8views::web::auth::csrf_token(&sid);
    assert!(
        own.body
            .contains("<form method=\"post\" action=\"/logout\">")
    );
    assert!(
        own.body
            .contains(&format!("name=\"csrf\" value=\"{token}\""))
    );
    assert!(!own.body.contains("href=\"/logout\""));

    let guest = h.get("/github/octocat", None).await;
    assert!(!guest.body.contains("<textarea"));
    assert!(guest.body.contains("/login/github?referrer="));

    // a made-up session id is just a guest
    let forged = h.get("/", Some("u8views_session=made-up")).await;
    assert!(forged.body.contains("/login/github"));

    // a link (a GET) cannot log anybody out
    assert_eq!(
        h.get("/logout", Some(&cookie)).await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert_eq!(h.count("sessions").await, 1);
    // a POST from another site has no token, or a made-up one: refused, the session stays
    let no_token = h.post_form("/logout", Some(&cookie), "").await;
    assert!(no_token.status.is_client_error());
    assert_eq!(h.count("sessions").await, 1);
    let forged = h.post_form("/logout", Some(&cookie), "csrf=made-up").await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert!(forged.cookie("u8views_session").is_none());
    assert_eq!(h.count("sessions").await, 1);
    // the token of another session is no good either
    let other = h
        .post_form(
            "/logout",
            Some(&cookie),
            &format!("csrf={}", u8views::web::auth::csrf_token("another")),
        )
        .await;
    assert_eq!(other.status, StatusCode::FORBIDDEN);
    assert_eq!(h.count("sessions").await, 1);
    // nobody is signed in: nothing to end, nothing to clear
    let nobody = h.post_form("/logout", None, &format!("csrf={token}")).await;
    assert_eq!(nobody.status, StatusCode::SEE_OTHER);
    assert!(nobody.cookie("u8views_session").is_none());

    let out = h
        .post_form("/logout", Some(&cookie), &format!("csrf={token}"))
        .await;
    assert_eq!(out.status, StatusCode::SEE_OTHER);
    assert_eq!(out.location(), "/");
    assert!(out.cookie("u8views_session").unwrap().contains("Max-Age=0"));
    assert_eq!(h.count("sessions").await, 0);
    let after = h.get("/github/octocat", Some(&cookie)).await;
    assert!(!after.body.contains("<textarea"));
}

#[sqlx::test]
async fn an_expired_session_does_not_sign_in(pool: PgPool) {
    let h = Harness::new(pool);
    let signed_in = h.sign_in(None).await;
    let sid = signed_in.cookie_value("u8views_session").unwrap();
    sqlx::query("UPDATE sessions SET expires_at = '2026-03-10 12:00+00'")
        .execute(&h.pool)
        .await
        .unwrap();
    let page = h
        .get("/github/octocat", Some(&format!("u8views_session={sid}")))
        .await;
    assert!(!page.body.contains("<textarea"));
}

#[sqlx::test]
async fn signing_in_again_restores_a_profile_hidden_by_forget_me(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    sqlx::query("UPDATE profiles SET deletion_requested_at = '2026-03-09 00:00+00'")
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(
        h.get("/github/octocat", None).await.status,
        StatusCode::NOT_FOUND
    );

    let reply = h.sign_in(None).await;
    assert_eq!(reply.location(), "/github/octocat");
    assert_eq!(h.get("/github/octocat", None).await.status, StatusCode::OK);
    assert_eq!(h.count("profiles").await, 1);
}

#[sqlx::test]
async fn a_hidden_profile_has_no_session(pool: PgPool) {
    let h = Harness::new(pool);
    let signed_in = h.sign_in(None).await;
    let sid = signed_in.cookie_value("u8views_session").unwrap();
    sqlx::query("UPDATE profiles SET deletion_requested_at = '2026-03-09 00:00+00'")
        .execute(&h.pool)
        .await
        .unwrap();
    let page = h.get("/", Some(&format!("u8views_session={sid}"))).await;
    assert!(page.body.contains("/login/github"));
}

#[sqlx::test]
async fn profile_page_shows_the_badge_and_an_unknown_profile_is_404(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    let page = h.get("/github/octocat", None).await;
    assert_eq!(page.status, StatusCode::OK);
    // a visitor sees the profile and a way to get a counter of their own, not the guide (that is for a user who signed in)
    assert!(
        page.body
            .contains("<h1 class=\"c-profile__name\">octocat: GitHub profile views</h1>")
    );
    assert!(page.body.contains("/login/github?referrer="));
    assert!(!page.body.contains("class=\"c-guide\""));
    assert!(page.headers.get(header::CONTENT_SECURITY_POLICY).is_some());
    // no inline styles or scripts: every <script> loads a file
    assert!(!page.body.contains("style="));
    assert_eq!(
        page.body.matches("<script").count(),
        page.body.matches("<script src=").count()
            + page
                .body
                .matches("<script type=\"application/ld+json\">")
                .count()
    );
    assert_eq!(
        h.get("/github/nobody", None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn the_owner_page_has_the_embed_code_with_the_provider_user_id(pool: PgPool) {
    let h = Harness::new(pool);
    let signed_in = h.sign_in(None).await;
    let cookie = format!(
        "u8views_session={}",
        signed_in.cookie_value("u8views_session").unwrap()
    );
    let id: String = sqlx::query_scalar("SELECT provider_user_id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    let page = h.get("/github/octocat", Some(&cookie)).await;
    assert!(page.body.contains(&format!(
        "https://u8views.com/api/v1/github/profiles/{id}/views/day-week-month-total-count.svg"
    )));
    // what a screen reader says after a copy
    assert!(page.body.contains("role=\"status\" data-copied=\"Copied\""));
}

#[sqlx::test]
async fn the_stats_page_draws_the_registrations_chart(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    let page = h.get("/stats", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("<svg class=\"c-chart\""));
    assert!(
        page.body.contains("c-chart__line") && page.body.contains("c-chart__dot"),
        "the registrations are a smooth line with a point per day"
    );
    // the design system (docs/design-system.md): a card with the chart, the sign-in callout for a visitor
    assert!(page.body.contains("c-card c-card--roomy") && page.body.contains("c-chart-box"));
    // the numbers of the charts as tables: all profiles, new profiles, the heatmap; the chart of months has a table of its own
    assert_eq!(
        page.body
            .matches("<details class=\"c-chart-data\">")
            .count(),
        3
    );
    assert!(page.body.contains(
        "Show as a table<span class=\"c-visually-hidden\">: New profiles per day, last month</span>"
    ));
    assert!(
        page.body
            .contains("<th scope=\"row\">March 10</th><td class=\"c-table__num\">1</td>")
    );
    assert!(page.body.contains("<th scope=\"row\">23:00</th>"));
    assert!(page.body.contains("class=\"c-callout c-callout--surface\""));
    assert!(page.body.contains("<h1 class=\"c-page-header__title\">"));
    assert!(!page.body.contains("style=\""));
}

#[sqlx::test]
async fn the_first_day_of_the_views_chart_is_a_whole_day(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    // now is March 10, 12:30: the chart starts on February 10, and a view of that morning belongs to it
    let first_day = Date::from_calendar_date(2026, Month::February, 10).unwrap();
    for (date, hour) in [
        (first_day.previous_day().unwrap(), 23),
        (first_day, 0),
        (first_day, 9),
        (first_day, 15),
    ] {
        let time = PrimitiveDateTime::new(date, Time::from_hms(hour, 5, 0).unwrap()).assume_utc();
        u8views::db::views::record(&h.pool, id, time).await.unwrap();
    }
    let page = h.get("/github/octocat", None).await;
    assert!(page.body.contains("February 10: 3<"));
    // the same numbers as a table, the newest day first
    let row = |day: &str, views: i64| {
        let row = format!("<th scope=\"row\">{day}</th><td class=\"c-table__num\">{views}</td>");
        page.body.find(&row).unwrap_or_else(|| panic!("no {row}"))
    };
    assert!(row("March 10", 0) < row("February 10", 3));
    assert!(!page.body.contains("February 09"));
    assert!(page.body.contains("March 10: 0<"));
}

#[sqlx::test]
async fn charts_are_public_and_hidden_only_on_an_owner_page_without_views(pool: PgPool) {
    let h = Harness::new(pool);
    let signed_in = h.sign_in(None).await;
    let cookie = format!(
        "u8views_session={}",
        signed_in.cookie_value("u8views_session").unwrap()
    );
    let charts = |body: &str| body.matches("<svg class=\"c-chart\"").count();
    // a visitor sees the charts of any profile, but not the badge code and gets the sign-in block
    let visitor = h.get("/github/octocat", None).await;
    // only the views chart: nobody has signed up through this page, so there is no sign-ups chart for a visitor
    assert_eq!(charts(&visitor.body), 1);
    assert!(visitor.body.contains("class=\"c-callout\""));
    // the sign-in block comes right after the counters and the views chart, before the rest of the page
    assert!(
        visitor.body.find("class=\"c-callout\"").unwrap()
            > visitor.body.find("c-chart-box").unwrap()
    );
    assert!(!visitor.body.contains("js-code-for-copy"));
    // the owner without a single view yet: no charts, no sign-in block
    let owner = h.get("/github/octocat", Some(&cookie)).await;
    assert_eq!(charts(&owner.body), 0);
    assert!(!owner.body.contains("class=\"c-callout\""));
    // the first view of the badge opens the charts and the badge code
    let id: i64 = sqlx::query_scalar("SELECT id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    u8views::db::views::record(&h.pool, id, now())
        .await
        .unwrap();
    let owner = h.get("/github/octocat", Some(&cookie)).await;
    assert_eq!(charts(&owner.body), 2);
    assert!(owner.body.contains("js-code-for-copy"));
    // the badge is the only content of its link, so the HTML code names it, as the Markdown code does
    assert!(
        owner
            .body
            .contains("total-count.svg&#34; alt=&#34;octocat profile views&#34;&#62;")
    );
    assert!(
        !owner.body.contains("class=\"c-banner\""),
        "the charity links are in the footer only"
    );
    assert!(!owner.body.contains("style=\""));
    // no page has the banner, even for an owner whose badge has been viewed
    for path in ["/", "/stats"] {
        let page = h.get(path, Some(&cookie)).await;
        assert!(!page.body.contains("class=\"c-banner\""), "{path}");
    }
}

fn router_with_fixtures(pool: PgPool, fixtures: bool) -> axum::Router {
    router(AppState {
        stats_cache: Default::default(),
        oauth_limit: Default::default(),
        pool,
        clock: Clock::from_fn(now),
        github: Arc::new(u8views::github::Unconfigured),
        secure_cookies: true,
        fixtures,
        admin_github_ids: Arc::from([]),
        readme_source: Arc::new(u8views::github::NoReadmeSource),
    })
}

#[sqlx::test]
async fn the_fixture_profile_exists_only_when_fixtures_are_on(pool: PgPool) {
    let get = |router: axum::Router, path: &'static str| async move {
        router
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    };
    let off = get(router_with_fixtures(pool.clone(), false), "/github/octocat").await;
    assert_eq!(off.status(), StatusCode::NOT_FOUND);
    let on = get(router_with_fixtures(pool.clone(), true), "/github/Octocat").await;
    assert_eq!(on.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(on.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8_lossy(&bytes);
    assert!(body.contains("class=\"c-profile\""));
    // a visitor sees the views chart; nobody signed up through the fixture, so no sign-ups chart
    assert_eq!(body.matches("<svg class=\"c-chart\"").count(), 1);
    assert!(body.contains("avatars.githubusercontent.com/u/583231"));
    // other names are not fixtures
    let other = get(router_with_fixtures(pool, true), "/github/nobody").await;
    assert_eq!(other.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn usernames_are_escaped_in_pages(pool: PgPool) {
    let h = Harness::new(pool);
    // GitHub logins cannot contain this; the page must still never print it raw
    sqlx::query(
        "INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at) \
         VALUES ('github', '9', '<b>x</b>', '2026-01-01 00:00+00', '2026-01-01 00:00+00')",
    )
    .execute(&h.pool)
    .await
    .unwrap();
    let page = h.get("/github/%3Cb%3Ex%3C%2Fb%3E", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("<b>x</b>"));
    assert!(page.body.contains("&lt;b&gt;x&lt;/b&gt;") || page.body.contains("&#60;b&#62;x"));
}

#[sqlx::test]
async fn the_stylesheet_is_served(pool: PgPool) {
    let h = Harness::new(pool);
    let reply = h.get("/static/style.css", None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.headers.get(header::CONTENT_TYPE).unwrap(),
        "text/css; charset=utf-8"
    );
    // the responsive layer is part of the stylesheet: the page grid and the mobile-first components
    for rule in [
        // at every width: a wide table scrolls inside its card instead of stretching the page
        "grid-template-columns: minmax(0, 1fr);\n  grid-template-rows: auto 1fr auto;",
        "(min-width: 768px)",
        "(min-width: 992px)",
    ] {
        assert!(reply.body.contains(rule), "{rule}");
    }
}

#[sqlx::test]
async fn the_stylesheet_carries_the_design_tokens(pool: PgPool) {
    let h = Harness::new(pool);
    let css = h.get("/static/style.css", None).await.body;
    // the semantic roles, the scales and the focus ring (docs/design-system.md)
    for token in [
        "--color-bg-page:",
        "--color-text-muted:",
        "--space-4:",
        "--radius-lg:",
        "--font-size-5xl:",
        "--shadow-1:",
        ":focus-visible {",
        // a wide chart must not push a grid column out of the page
        ".c-columns > * {",
        "prefers-reduced-motion: reduce",
    ] {
        assert!(css.contains(token), "{token}");
    }
    // every status color is defined for the light theme and in both dark blocks (media query and data-theme)
    for status in ["danger", "success", "warning", "info"] {
        let definition = format!("--color-{status}:");
        assert_eq!(css.matches(&definition).count(), 3, "{definition}");
    }
}

#[sqlx::test]
async fn css_scripts_and_images_are_linked_with_a_content_hash_and_cached_for_a_year(pool: PgPool) {
    let h = Harness::new(pool);
    let page = h.get("/", None).await;
    for path in [
        "style.css",
        "theme-init.js",
        "theme.js",
        "guide.js",
        "img/brand/logo-wordmark.svg",
    ] {
        let marker = format!("/static/{path}?v=");
        let start = page
            .body
            .find(&marker)
            .unwrap_or_else(|| panic!("{path} is not versioned"));
        let version: String = page.body[start + marker.len()..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        assert_eq!(version.len(), 12, "{path}");
        let reply = h.get(&format!("/static/{path}?v={version}"), None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(
            reply.headers.get(header::CACHE_CONTROL).unwrap(),
            "public, max-age=31536000, immutable",
            "{path}"
        );
    }
    // the same bytes, the same version: the link does not change between requests
    assert_eq!(page.body, h.get("/", None).await.body);
}

#[sqlx::test]
async fn the_theme_scripts_are_served(pool: PgPool) {
    let h = Harness::new(pool);
    for path in ["/static/theme-init.js", "/static/theme.js"] {
        let reply = h.get(path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(
            reply.headers.get(header::CONTENT_TYPE).unwrap(),
            "text/javascript; charset=utf-8"
        );
    }
}

#[sqlx::test]
async fn every_static_file_a_page_or_the_css_refers_to_is_served(pool: PgPool) {
    let h = Harness::new(pool);
    let page = h.get("/", None).await;
    let css = h.get("/static/style.css", None).await;
    let mut paths = std::collections::BTreeSet::new();
    for text in [&page.body, &css.body] {
        for part in text.split("/static/").skip(1) {
            let end = part.find(['"', '\'', ')', ' ']).unwrap();
            paths.insert(format!("/static/{}", &part[..end]));
        }
    }
    assert!(paths.len() >= 10, "found only {paths:?}");
    for path in &paths {
        assert_eq!(h.get(path, None).await.status, StatusCode::OK, "{path}");
    }
    assert_eq!(
        h.get("/static/nope.css", None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn the_icons_and_the_manifest_are_served_from_the_root(pool: PgPool) {
    let h = Harness::new(pool);
    let page = h.get("/", None).await;
    for (path, content_type) in [
        ("/favicon.ico", "image/x-icon"),
        ("/favicon-16x16.png", "image/png"),
        ("/favicon-32x32.png", "image/png"),
        ("/favicon-96x96.png", "image/png"),
        ("/apple-icon-180x180.png", "image/png"),
        ("/manifest.json", "application/manifest+json"),
    ] {
        assert!(
            page.body.contains(&format!("href=\"{path}\"")),
            "{path} is linked"
        );
        let reply = h.get(path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(
            reply.headers.get(header::CONTENT_TYPE).unwrap(),
            content_type
        );
    }
    // the manifest names icons that exist
    let manifest = h.get("/manifest.json", None).await;
    for icon in ["/android-icon-144x144.png", "/android-icon-192x192.png"] {
        assert!(manifest.body.contains(icon));
        assert_eq!(h.get(icon, None).await.status, StatusCode::OK, "{icon}");
    }
    let csp = page
        .headers
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("manifest-src 'self'"));
}

#[sqlx::test]
async fn the_main_page_lists_recent_profiles_that_have_views(pool: PgPool) {
    let h = Harness::new(pool);
    for (id, username, views) in [(1_i64, "viewed", 5_i64), (2, "unseen", 0)] {
        sqlx::query(
            "INSERT INTO profiles (id, provider, provider_user_id, username, created_at, last_login_at) \
             VALUES ($1, 'github', $2, $3, '2026-01-01 00:00+00', '2026-01-01 00:00+00')",
        )
        .bind(id)
        .bind(format!("90{id}"))
        .bind(username)
        .execute(&h.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO profile_view_counters (profile_id, total_views, windows_hour) VALUES ($1, $2, '2026-01-01 00:00+00')",
        )
        .bind(id)
        .bind(views)
        .execute(&h.pool)
        .await
        .unwrap();
    }
    let page = h.get("/", None).await;
    assert!(page.body.contains("u8views.com/github/viewed"));
    assert!(
        page.body
            .contains("https://avatars.githubusercontent.com/u/901?")
    );
    assert!(
        !page.body.contains("github/unseen"),
        "a profile without views is not listed"
    );
    // the home page has no charity banner (the footer carries the links)
    assert!(!page.body.contains("class=\"c-banner\""));
    let csp = page
        .headers
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("img-src 'self' https://avatars.githubusercontent.com"));
}

#[sqlx::test]
async fn pages_are_responsive_themeable_and_free_of_inline_code(pool: PgPool) {
    let h = Harness::new(pool);
    let page = h.get("/", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("name=\"viewport\""));
    assert!(page.body.contains("name=\"color-scheme\""));
    assert!(page.body.contains("src=\"/static/theme-init.js?v="));
    assert!(page.body.contains("id=\"theme-toggle\""));
    // CSP: no inline styles or scripts; every <script> has a src
    assert!(!page.body.contains("style=\""));
    assert_eq!(
        page.body.matches("<script").count(),
        page.body.matches("<script src=").count()
            + page
                .body
                .matches("<script type=\"application/ld+json\">")
                .count()
    );
    let csp = page
        .headers
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("script-src 'self'"));
}

#[sqlx::test]
async fn login_answers_503_without_an_oauth_application(pool: PgPool) {
    let router = router(AppState {
        stats_cache: Default::default(),
        oauth_limit: Default::default(),
        pool,
        clock: Clock::from_fn(now),
        github: Arc::new(u8views::github::Unconfigured),
        secure_cookies: true,
        fixtures: false,
        admin_github_ids: Arc::from([]),
        readme_source: Arc::new(u8views::github::NoReadmeSource),
    });
    let response = router
        .oneshot(Request::get("/login/github").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[sqlx::test]
async fn robots_and_humans_are_served_and_robots_points_at_the_sitemap(pool: PgPool) {
    let h = Harness::new(pool);
    let robots = h.get("/robots.txt", None).await;
    assert_eq!(robots.status, StatusCode::OK);
    assert!(
        robots
            .headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/plain")
    );
    assert!(robots.body.contains("Disallow: /login/github"));
    assert!(
        robots
            .body
            .contains("Sitemap: https://u8views.com/sitemap.xml")
    );
    let humans = h.get("/humans.txt", None).await;
    assert_eq!(humans.status, StatusCode::OK);
    assert!(humans.body.contains("/* TEAM */"));
}

#[sqlx::test]
async fn sitemaps_list_the_pages_and_only_visible_profiles(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    // only a viewed profile is listed (the page of an unviewed one is `noindex`): all of them but `unviewed-one` have a view
    for (id, name, hidden, views) in [
        ("9", "visible-one", false, 1),
        ("10", "hidden-one", true, 1),
        ("11", "unviewed-one", false, 0),
    ] {
        sqlx::query(
            "WITH p AS (INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at, deletion_requested_at) \
             VALUES ('github', $1, $2, '2026-01-01 00:00+00', '2026-01-01 00:00+00', \
                     CASE WHEN $3 THEN '2026-01-02 00:00+00'::TIMESTAMPTZ END) RETURNING id) \
             INSERT INTO profile_view_counters (profile_id, total_views, windows_hour) \
             SELECT p.id, $4, '2026-01-01 00:00+00' FROM p",
        )
        .bind(id)
        .bind(name)
        .bind(hidden)
        .bind(views)
        .execute(&h.pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE profile_view_counters SET total_views = 1 WHERE profile_id = (SELECT id FROM profiles WHERE username = 'octocat')")
        .execute(&h.pool)
        .await
        .unwrap();

    let root = h.get("/sitemap.xml", None).await;
    assert_eq!(root.status, StatusCode::OK);
    assert_eq!(
        root.headers.get(header::CONTENT_TYPE).unwrap(),
        "application/xml"
    );
    assert!(
        root.body
            .contains("<loc>https://u8views.com/sitemap-main.xml</loc>")
    );
    assert!(
        root.body
            .contains("<loc>https://u8views.com/sitemap/github/profiles.xml</loc>")
    );

    let main = h.get("/sitemap-main.xml", None).await;
    assert!(main.body.contains("<loc>https://u8views.com/</loc>"));
    assert!(main.body.contains("<loc>https://u8views.com/stats</loc>"));

    // 2 listed profiles (octocat and visible-one): one file
    let index = h.get("/sitemap/github/profiles.xml", None).await;
    assert_eq!(index.status, StatusCode::OK);
    assert_eq!(index.body.matches("<sitemap>").count(), 1);
    assert!(
        index
            .body
            .contains("<loc>https://u8views.com/sitemap/github/0/1024/profiles.xml</loc>")
    );

    let page = h.get("/sitemap/github/0/1024/profiles.xml", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("<loc>https://u8views.com/github/octocat</loc>")
    );
    assert!(
        page.body
            .contains("<loc>https://u8views.com/github/visible-one</loc>")
    );
    assert!(!page.body.contains("hidden-one"));
    assert!(!page.body.contains("unviewed-one"));

    // the offset and the limit page through the list, oldest first
    let second = h.get("/sitemap/github/1/1/profiles.xml", None).await;
    assert_eq!(second.body.matches("<url>").count(), 1);
    assert!(second.body.contains("/github/visible-one"));

    for bad in [
        "/sitemap/github/0/0/profiles.xml",
        "/sitemap/github/0/8097/profiles.xml",
        "/sitemap/github/-1/10/profiles.xml",
    ] {
        assert_eq!(
            h.get(bad, None).await.status,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
}

#[sqlx::test]
async fn the_development_emulation_runs_the_real_flow_without_github(pool: PgPool) {
    let app = router(AppState {
        stats_cache: Default::default(),
        oauth_limit: Default::default(),
        pool: pool.clone(),
        clock: Clock::from_fn(now),
        github: Arc::new(u8views::github::DevGithubClient::new(
            "octocat".to_owned(),
            "583231".to_owned(),
        )),
        secure_cookies: false,
        fixtures: false,
        admin_github_ids: Arc::from([]),
        readme_source: Arc::new(u8views::github::NoReadmeSource),
    });
    let h = Harness {
        router: app,
        pool,
        github: FakeGithub::new("0", "unused"),
    };

    // the login redirects to our own callback, not to GitHub; the state and PKCE cookie are set as usual
    let login = h.get("/login/github", None).await;
    assert_eq!(login.status, StatusCode::TEMPORARY_REDIRECT);
    let to = login.location().to_owned();
    assert!(
        to.starts_with("/oauth/callback/github?code=dev&state="),
        "{to}"
    );
    let flow = login.cookie_value("u8views_oauth").unwrap();

    // following it signs the account in: the profile, the session cookie
    let callback = h.get(&to, Some(&format!("u8views_oauth={flow}"))).await;
    assert_eq!(callback.location(), "/github/octocat");
    assert_eq!(h.count("profiles").await, 1);
    assert_eq!(h.count("sessions").await, 1);
    let sid = callback.cookie_value("u8views_session").unwrap();
    let home = h.get("/", Some(&format!("u8views_session={sid}"))).await;
    assert!(home.body.contains("View your statistics"));

    // another code is not accepted, and the state is still checked
    let forged = h
        .get(
            &to.replace("code=dev", "code=other"),
            Some(&format!("u8views_oauth={flow}")),
        )
        .await;
    assert_eq!(forged.status, StatusCode::BAD_GATEWAY);
    let wrong = h
        .get(
            "/oauth/callback/github?code=dev&state=forged",
            Some(&format!("u8views_oauth={flow}")),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
}

const NOINDEX: &str = "<meta name=\"robots\" content=\"noindex\">";

#[sqlx::test]
async fn the_public_pages_are_indexable_and_say_what_they_are(pool: PgPool) {
    let h = Harness::new(pool);
    for (path, canonical) in [("/", "/"), ("/stats", "/stats")] {
        let page = h.get(path, None).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(!page.body.contains(NOINDEX), "{path}");
        assert!(
            page.body.contains(&format!(
                "<link rel=\"canonical\" href=\"https://u8views.com{canonical}\">"
            )),
            "{path}"
        );
        assert!(
            page.body.contains("<meta name=\"description\" content=\""),
            "{path}"
        );
        assert!(
            page.body.contains("<meta property=\"og:site_name\""),
            "{path}"
        );
        assert!(page.headers.get("x-robots-tag").is_none(), "{path}");
    }
    let robots = h.get("/robots.txt", None).await;
    for path in ["/admin", "/oauth/", "/logout", "/delete", "/styleguide"] {
        assert!(robots.body.contains(&format!("Disallow: {path}")), "{path}");
    }
}

#[sqlx::test]
async fn a_profile_nobody_has_viewed_stays_out_of_the_search_index(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    let sitemap = "/sitemap/github/0/1024/profiles.xml";

    // no views: noindex in the page and in the header, no canonical, not in the sitemap
    let page = h.get("/github/octocat", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(NOINDEX));
    assert!(!page.body.contains("rel=\"canonical\""));
    assert_eq!(page.headers.get("x-robots-tag").unwrap(), "noindex");
    assert!(!h.get(sitemap, None).await.body.contains("/github/octocat"));
    // the index has no file for a site without a viewed profile
    assert!(
        !h.get("/sitemap/github/profiles.xml", None)
            .await
            .body
            .contains("<sitemap>")
    );

    // the first view: indexable, with the numbers in the description, listed in the sitemap
    let id: i64 = sqlx::query_scalar("SELECT id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    u8views::db::views::record(&h.pool, id, now())
        .await
        .unwrap();
    let page = h.get("/github/octocat", None).await;
    assert!(!page.body.contains(NOINDEX));
    assert!(page.headers.get("x-robots-tag").is_none());
    assert!(
        page.body
            .contains("<link rel=\"canonical\" href=\"https://u8views.com/github/octocat\">")
    );
    assert!(page.body.contains("1 in total, 1 in the last month"));
    assert!(
        page.body
            .contains("<title>octocat: GitHub profile views | u8views</title>")
    );
    assert!(
        h.get(sitemap, None)
            .await
            .body
            .contains("https://u8views.com/github/octocat")
    );
}

#[sqlx::test]
async fn an_unknown_profile_is_a_page_with_a_way_on_and_not_indexed(pool: PgPool) {
    let h = Harness::new(pool);
    let page = h.get("/github/nobody-here", None).await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
    assert!(
        page.body
            .contains("<h1 class=\"c-page-header__title\">Profile not found</h1>")
    );
    assert!(page.body.contains("href=\"/\""));
    assert!(page.body.contains(NOINDEX));
    assert!(!page.body.contains("rel=\"canonical\""));
}

/// The `<span>` of a counter with this label, with its value.
fn counter_value(body: &str, label: &str) -> Option<String> {
    let after = body
        .split(&format!("<span class=\"c-counter__label\">{label}</span>"))
        .nth(1)?;
    let value = after.split("<span class=\"c-counter__value\">").nth(1)?;
    Some(value.split("</span>").next()?.to_owned())
}

#[sqlx::test]
async fn the_stats_page_shows_the_totals_until_a_profile_is_erased(pool: PgPool) {
    let h = Harness::new(pool);
    let empty = h.get("/stats", None).await;
    assert_eq!(counter_value(&empty.body, "Profiles").as_deref(), Some("0"));
    assert_eq!(
        counter_value(&empty.body, "Views counted").as_deref(),
        Some("0")
    );

    h.sign_in(None).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    for _ in 0..3 {
        u8views::db::views::record(&h.pool, id, now())
            .await
            .unwrap();
    }
    let page = h.with_fresh_stats().get("/stats", None).await;
    assert_eq!(counter_value(&page.body, "Profiles").as_deref(), Some("1"));
    assert_eq!(
        counter_value(&page.body, "Views counted").as_deref(),
        Some("3")
    );
    assert_eq!(
        counter_value(&page.body, "New this week").as_deref(),
        Some("1")
    );
    assert!(
        page.body
            .contains("<h1 class=\"c-page-header__title\">u8views in numbers</h1>")
    );

    // a profile hidden by "forget me" is counted with its views until it is erased: it can come back
    sqlx::query("UPDATE profiles SET deletion_requested_at = '2026-03-09 00:00+00'")
        .execute(&h.pool)
        .await
        .unwrap();
    let hidden = h.with_fresh_stats().get("/stats", None).await;
    assert_eq!(
        counter_value(&hidden.body, "Profiles").as_deref(),
        Some("1")
    );
    assert_eq!(
        counter_value(&hidden.body, "Views counted").as_deref(),
        Some("3")
    );

    // erased: the profile and its views are gone from the numbers
    sqlx::query("DELETE FROM profiles")
        .execute(&h.pool)
        .await
        .unwrap();
    let erased = h.with_fresh_stats().get("/stats", None).await;
    assert_eq!(
        counter_value(&erased.body, "Profiles").as_deref(),
        Some("0")
    );
    assert_eq!(
        counter_value(&erased.body, "Views counted").as_deref(),
        Some("0")
    );
}

#[sqlx::test]
async fn the_home_page_says_why_and_shows_sample_charts_not_pictures(pool: PgPool) {
    let h = Harness::new(pool);
    let page = h.get("/", None).await;
    assert!(page.body.contains("Example badge"));
    // one sample chart (views); the sign-ups chart means nothing to a visitor who has no page yet
    assert_eq!(page.body.matches("<svg class=\"c-chart").count(), 1);
    // made-up numbers need no table
    assert!(!page.body.contains("c-chart-data"));
    assert!(!page.body.contains("More than a number"));
    assert!(!page.body.contains("signed up through your page"));
    // the guide (the way to get the badge) comes before the sample chart and the reasons
    let guide = page.body.find("class=\"c-guide\"").unwrap();
    assert!(guide < page.body.find("<svg class=\"c-chart").unwrap());
    assert!(guide < page.body.find("Only public data").unwrap());
    for title in [
        "Only public data",
        "Free and open source",
        "What is counted",
    ] {
        assert!(page.body.contains(title), "{title}");
    }
    // the old screenshots and the old label are gone; decorative icons have an empty alt
    for gone in [
        "INSTRUCTION",
        "views-statistics.png",
        "graph.png",
        "browser.png",
    ] {
        assert!(!page.body.contains(gone), "{gone}");
    }
    for bad in [
        "alt=\"arrow\"",
        "alt=\"done\"",
        "alt=\"github\"",
        "alt=\"photo\"",
    ] {
        assert!(!page.body.contains(bad), "{bad}");
    }
}

#[sqlx::test]
async fn a_visitor_sees_the_signups_chart_of_a_profile_only_when_somebody_signed_up(pool: PgPool) {
    let h = Harness::new(pool);
    h.sign_in(None).await;
    let referrer: i64 = sqlx::query_scalar("SELECT id FROM profiles")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    let charts = |body: &str| body.matches("<svg class=\"c-chart\"").count();
    assert_eq!(charts(&h.get("/github/octocat", None).await.body), 1);
    h.github.sign_in_as("2", "alice");
    h.sign_in(Some(referrer)).await;
    assert_eq!(charts(&h.get("/github/octocat", None).await.body), 2);
}

#[sqlx::test]
async fn one_client_cannot_walk_the_sign_in_routes_without_end(pool: PgPool) {
    let h = Harness::new(pool);
    let flood = "203.0.113.7";
    for _ in 0..u8views::guard::OAUTH_REQUESTS_PER_WINDOW {
        let reply = h.get_from(flood, "/login/github").await;
        assert_eq!(reply.status, StatusCode::TEMPORARY_REDIRECT);
    }
    // over the limit: refused, with the time to wait, on both routes (they share the count)
    let blocked = h.get_from(flood, "/login/github").await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(blocked.headers.get(header::RETRY_AFTER).unwrap(), "60");
    assert!(blocked.cookie("u8views_oauth").is_none());
    let callback = h
        .get_from(
            flood,
            "/oauth/callback/github?code=0123456789abcdef0123&state=anything",
        )
        .await;
    assert_eq!(callback.status, StatusCode::TOO_MANY_REQUESTS);
    // and GitHub was never asked
    assert!(h.github.seen.lock().unwrap().is_none());
    assert_eq!(h.count("profiles").await, 0);

    // somebody else is not affected, nor is the same person on another network of the same provider
    assert_eq!(
        h.get_from("203.0.113.8", "/login/github").await.status,
        StatusCode::TEMPORARY_REDIRECT
    );
    // what the client wrote itself in the header is not trusted: the proxy's entry is the last
    let spoofed = h
        .get_from(&format!("198.51.100.1, {flood}"), "/login/github")
        .await;
    assert_eq!(spoofed.status, StatusCode::TOO_MANY_REQUESTS);
    // the rest of the site is not limited
    assert_eq!(h.get_from(flood, "/stats").await.status, StatusCode::OK);
}
