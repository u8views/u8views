//! `/admin`: who gets in, the search for a profile and its deletion on behalf of an owner who asked by email.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderName, Request, StatusCode, header};
use sqlx::PgPool;
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::db::{admin, profile, session};
use u8views::github::{BoxFuture, ProbeError, ProfileReadme, ReadmeSource};
use u8views::provider::GitProvider;
use u8views::web::auth::csrf_token;
use u8views::web::{AppState, router};

fn at(day: u8, hour: u8) -> OffsetDateTime {
    let date = Date::from_calendar_date(2026, Month::March, day).unwrap();
    PrimitiveDateTime::new(date, Time::from_hms(hour, 0, 0).unwrap()).assume_utc()
}

struct NoReadme;

impl ReadmeSource for NoReadme {
    fn fetch<'a>(&'a self, _login: &'a str) -> BoxFuture<'a, Result<ProfileReadme, ProbeError>> {
        Box::pin(async { Ok(ProfileReadme::NoReadme) })
    }
}

const ADMIN_SID: &str = "sid-admin";

struct Reply {
    status: StatusCode,
    location: Option<String>,
    cache: Option<String>,
    robots: Option<String>,
    body: String,
}

struct Site {
    router: Router,
    pool: PgPool,
    admin: i64,
}

impl Site {
    async fn new(pool: PgPool) -> Self {
        Self::with(pool, &["1"], false).await
    }

    async fn with(pool: PgPool, admins: &[&str], development: bool) -> Self {
        let now = Arc::new(Mutex::new(at(10, 12)));
        let router = router(AppState {
            stats_cache: Default::default(),
            oauth_limit: Default::default(),
            pool: pool.clone(),
            clock: Clock::from_fn(move || *now.lock().unwrap()),
            github: Arc::new(u8views::github::Unconfigured),
            secure_cookies: true,
            fixtures: development,
            admin_github_ids: admins.iter().map(|id| id.to_string()).collect(),
            readme_source: Arc::new(NoReadme),
        });
        let admin = sign_in(&pool, "1", "boss", at(1, 9)).await;
        session::create(&pool, ADMIN_SID, admin, at(10, 0), at(30, 0))
            .await
            .unwrap();
        Self {
            router,
            pool,
            admin,
        }
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let text = |name| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let (location, cache) = (text(header::LOCATION), text(header::CACHE_CONTROL));
        let robots = text(HeaderName::from_static("x-robots-tag"));
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            location,
            cache,
            robots,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn get(&self, path: &str, sid: Option<&str>) -> Reply {
        let mut request = Request::get(path);
        if let Some(sid) = sid {
            request = request.header(header::COOKIE, format!("u8views_session={sid}"));
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn delete(&self, profile: i64, sid: Option<&str>, csrf: &str, username: &str) -> Reply {
        let mut request = Request::post(format!("/admin/profile/{profile}/delete"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(sid) = sid {
            request = request.header(header::COOKIE, format!("u8views_session={sid}"));
        }
        self.send(
            request
                .body(Body::from(format!("csrf={csrf}&username={username}")))
                .unwrap(),
        )
        .await
    }

    async fn hidden_since(&self, profile: i64) -> Option<OffsetDateTime> {
        sqlx::query_scalar("SELECT deletion_requested_at FROM profiles WHERE id = $1")
            .bind(profile)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }
}

async fn sign_in(pool: &PgPool, id: &str, login: &str, now: OffsetDateTime) -> i64 {
    profile::upsert_login(pool, GitProvider::Github, id, login, None, now)
        .await
        .unwrap()
}

const JOURNAL: &str = "SELECT COUNT(*) FROM admin_actions";

#[sqlx::test]
async fn nobody_but_an_admin_gets_in(pool: PgPool) {
    let site = Site::new(pool).await;
    let alice = sign_in(&site.pool, "2", "alice", at(1, 9)).await;
    let other = sign_in(&site.pool, "3", "mallory", at(1, 9)).await;
    session::create(&site.pool, "sid-other", other, at(10, 0), at(30, 0))
        .await
        .unwrap();
    for sid in [None, Some("sid-other")] {
        for path in [
            "/admin".to_owned(),
            "/admin?q=alice".to_owned(),
            format!("/admin/profile/{alice}"),
        ] {
            assert_eq!(
                site.get(&path, sid).await.status,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
        // a valid token of that session does not help
        let reply = site
            .delete(alice, sid, &csrf_token("sid-other"), "alice")
            .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(site.hidden_since(alice).await, None);
}

#[sqlx::test]
async fn the_admin_gets_the_search_page_in_its_own_layout(pool: PgPool) {
    let site = Site::new(pool).await;
    let page = site.get("/admin", Some(ADMIN_SID)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.cache.as_deref(), Some("no-store"));
    assert_eq!(page.robots.as_deref(), Some("noindex"));
    // docs/design-system.md §5: the appbar, no public footer
    assert!(page.body.contains("class=\"c-appbar\""));
    assert!(!page.body.contains("c-footer"));
    assert!(!page.body.contains("style=\""), "no inline styles (CSP)");
}

#[sqlx::test]
async fn in_development_every_signed_in_user_is_an_admin(pool: PgPool) {
    let site = Site::with(pool, &[], true).await;
    assert_eq!(
        site.get("/admin", Some(ADMIN_SID)).await.status,
        StatusCode::OK
    );
    // still not for a visitor who is not signed in
    assert_eq!(site.get("/admin", None).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn nobody_is_admin_when_the_list_is_empty(pool: PgPool) {
    let site = Site::with(pool, &[], false).await;
    assert_eq!(
        site.get("/admin", Some(ADMIN_SID)).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn a_profile_is_found_by_its_name_an_earlier_name_or_its_id(pool: PgPool) {
    let site = Site::new(pool).await;
    let alice = sign_in(&site.pool, "583231", "old-alice", at(1, 9)).await;
    sign_in(&site.pool, "583231", "Alice", at(2, 9)).await;
    let there = format!("/admin/profile/{alice}");
    for q in ["alice", "%20%40ALICE%20", "Old-Alice", "583231"] {
        let reply = site.get(&format!("/admin?q={q}"), Some(ADMIN_SID)).await;
        assert_eq!(reply.location.as_ref(), Some(&there), "{q}");
    }
    let page = site.get(&there, Some(ADMIN_SID)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.cache.as_deref(), Some("no-store"));
    assert!(page.body.contains("583231") && page.body.contains("old-alice"));
    assert!(
        page.body
            .contains("href=\"https://api.github.com/user/583231\"")
    );

    for q in ["nobody", "alice%00", "", "%25"] {
        let reply = site.get(&format!("/admin?q={q}"), Some(ADMIN_SID)).await;
        assert_eq!(reply.status, StatusCode::OK, "{q}");
        assert!(!reply.body.contains("/admin/profile/"), "{q}");
    }
    for path in ["/admin/profile/999999", "/admin/profile/alice"] {
        assert_eq!(
            site.get(path, Some(ADMIN_SID)).await.status,
            StatusCode::NOT_FOUND
        );
    }
    let list = site.get("/admin", Some(ADMIN_SID)).await;
    assert!(list.body.contains("action=\"/admin\""));
}

/// A name that went from one person to another names both: the admin chooses, the one who has it now is first.
#[sqlx::test]
async fn a_name_that_two_people_had_shows_both(pool: PgPool) {
    let site = Site::new(pool).await;
    let first = sign_in(&site.pool, "2", "alice", at(1, 9)).await;
    let second = sign_in(&site.pool, "3", "alice", at(2, 9)).await;
    sign_in(&site.pool, "2", "alice-renamed", at(3, 9)).await;
    let reply = site.get("/admin?q=alice", Some(ADMIN_SID)).await;
    assert_eq!(reply.status, StatusCode::OK);
    let place = |id: i64| {
        reply
            .body
            .find(&format!("href=\"/admin/profile/{id}\""))
            .unwrap()
    };
    assert!(place(second) < place(first));
}

#[sqlx::test]
async fn the_admin_deletes_a_profile_which_the_owner_can_bring_back(pool: PgPool) {
    let site = Site::new(pool).await;
    let alice = sign_in(&site.pool, "2", "Alice", at(1, 9)).await;
    session::create(&site.pool, "sid-alice", alice, at(10, 0), at(30, 0))
        .await
        .unwrap();
    let path = format!("/admin/profile/{alice}");
    let page = site.get(&path, Some(ADMIN_SID)).await.body;
    assert!(page.contains(&format!("action=\"{path}/delete\"")));

    // case does not matter, spaces around the name neither
    let csrf = csrf_token(ADMIN_SID);
    let reply = site
        .delete(alice, Some(ADMIN_SID), &csrf, "%20alice%20")
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some(path.as_str()));
    assert_eq!(site.hidden_since(alice).await, Some(at(10, 12)));
    assert_eq!(
        site.get("/github/Alice", None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        site.count("SELECT COUNT(*) FROM sessions").await,
        1,
        "only the session of the admin is left"
    );

    // the page tells what happens next, and offers no second deletion
    let page = site.get(&path, Some(ADMIN_SID)).await.body;
    assert!(page.contains("Hidden since 2026-03-10 12:00"));
    assert!(page.contains("The data is erased after 2026-04-09 12:00"));
    assert!(!page.contains(&format!("{path}/delete")));
    // a hidden profile is still found
    let found = site.get("/admin?q=alice", Some(ADMIN_SID)).await;
    assert_eq!(found.location.as_deref(), Some(path.as_str()));

    // the journal says who did it and nothing about the letter; the same form sent again adds nothing
    let again = site.delete(alice, Some(ADMIN_SID), &csrf, "alice").await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
    let journal: Vec<(String, Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT admin_provider_user_id, profile_id, detail FROM admin_actions WHERE action = 'profile_delete'",
    )
    .fetch_all(&site.pool)
    .await
    .unwrap();
    assert_eq!(journal, [("1".to_owned(), Some(alice), None)]);

    // the owner signs in: the profile is back
    sign_in(&site.pool, "2", "Alice", at(12, 9)).await;
    assert_eq!(site.hidden_since(alice).await, None);
    assert_eq!(site.get("/github/Alice", None).await.status, StatusCode::OK);
}

#[sqlx::test]
async fn after_the_grace_period_the_journal_goes_with_the_profile(pool: PgPool) {
    let site = Site::new(pool).await;
    let alice = sign_in(&site.pool, "2", "alice", at(1, 9)).await;
    site.delete(alice, Some(ADMIN_SID), &csrf_token(ADMIN_SID), "alice")
        .await;
    assert_eq!(site.count(JOURNAL).await, 1);
    let due = at(10, 12) + u8views::erasure::GRACE;
    let erase = |now| u8views::erasure::erase_due(&site.pool, now);
    assert_eq!(erase(due - Duration::seconds(1)).await.unwrap(), 0);
    assert_eq!(erase(due).await.unwrap(), 1);
    assert_eq!(site.count(JOURNAL).await, 0);
    let page = site
        .get(&format!("/admin/profile/{alice}"), Some(ADMIN_SID))
        .await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn a_wrong_token_or_name_deletes_nothing(pool: PgPool) {
    let site = Site::new(pool).await;
    let alice = sign_in(&site.pool, "2", "alice", at(1, 9)).await;
    let csrf = csrf_token(ADMIN_SID);

    let forged = site.delete(alice, Some(ADMIN_SID), "forged", "alice").await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    for name in ["", "alic", "bob"] {
        let reply = site.delete(alice, Some(ADMIN_SID), &csrf, name).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{name}");
        assert!(reply.body.contains("Nothing was deleted"), "{name}");
        assert!(reply.body.contains("<details class=\"c-danger\" open>"));
    }
    assert_eq!(site.hidden_since(alice).await, None);

    // the form names the profile by its id: when the username has passed to somebody else, the name typed does not fit any more
    sign_in(&site.pool, "2", "alice-renamed", at(2, 9)).await;
    let newcomer = sign_in(&site.pool, "3", "alice", at(3, 9)).await;
    let stale = site.delete(alice, Some(ADMIN_SID), &csrf, "alice").await;
    assert_eq!(stale.status, StatusCode::BAD_REQUEST);
    assert_eq!(site.hidden_since(alice).await, None);
    assert_eq!(site.hidden_since(newcomer).await, None);
    assert_eq!(site.count(JOURNAL).await, 0);
}

#[sqlx::test]
async fn the_admin_does_not_delete_their_own_profile_here(pool: PgPool) {
    let site = Site::new(pool).await;
    let page = site
        .get(&format!("/admin/profile/{}", site.admin), Some(ADMIN_SID))
        .await
        .body;
    assert!(page.contains("href=\"/delete\"") && !page.contains("c-danger"));
    let reply = site
        .delete(site.admin, Some(ADMIN_SID), &csrf_token(ADMIN_SID), "boss")
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(site.hidden_since(site.admin).await, None);
}

/// One transaction: when the line of the journal cannot be written, the profile stays, with its sessions and pull request.
#[sqlx::test]
async fn a_profile_is_not_deleted_without_its_journal_entry(pool: PgPool) {
    let site = Site::new(pool).await;
    let alice = sign_in(&site.pool, "2", "alice", at(1, 9)).await;
    session::create(&site.pool, "sid-alice", alice, at(10, 0), at(30, 0))
        .await
        .unwrap();
    sqlx::query(
        "ALTER TABLE admin_actions ADD CONSTRAINT refuse CHECK (action <> 'profile_delete')",
    )
    .execute(&site.pool)
    .await
    .unwrap();
    let reply = site
        .delete(alice, Some(ADMIN_SID), &csrf_token(ADMIN_SID), "alice")
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(site.hidden_since(alice).await, None);
    assert_eq!(site.count("SELECT COUNT(*) FROM sessions").await, 2);
    assert_eq!(admin::ACTION_PROFILE_DELETE, "profile_delete");
}
