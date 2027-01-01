//! The guide follows the README check: the steps marked done, the look at sign-in and the new look when the user
//! comes back. GitHub is a fake.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sqlx::PgPool;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::db::{profile, session, views};
use u8views::github::{
    BoxFuture, GithubClient, GithubError, GithubUser, ProbeError, ProfileReadme, Readme,
    ReadmePlace, ReadmeSource,
};
use u8views::provider::GitProvider;
use u8views::web::{AppState, router};

fn at(minute: u8) -> OffsetDateTime {
    let date = Date::from_calendar_date(2026, Month::March, 10).unwrap();
    PrimitiveDateTime::new(date, Time::from_hms(12, minute, 0).unwrap()).assume_utc()
}

struct FakeReadme(Mutex<Result<ProfileReadme, ProbeError>>, Mutex<u32>);

impl FakeReadme {
    fn new(answer: ProfileReadme) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Ok(answer)), Mutex::new(0)))
    }
    fn set(&self, answer: Result<ProfileReadme, ProbeError>) {
        *self.0.lock().unwrap() = answer;
    }
    fn calls(&self) -> u32 {
        *self.1.lock().unwrap()
    }
}

impl ReadmeSource for FakeReadme {
    fn fetch<'a>(&'a self, _login: &'a str) -> BoxFuture<'a, Result<ProfileReadme, ProbeError>> {
        *self.1.lock().unwrap() += 1;
        let answer = self.0.lock().unwrap().clone();
        Box::pin(async move { answer })
    }
}

struct FixedUser;

impl GithubClient for FixedUser {
    fn authorize_url(&self, state: &str, challenge: &str) -> Option<String> {
        Some(format!("https://github.test/a?state={state}&c={challenge}"))
    }
    fn fetch_user<'a>(
        &'a self,
        _code: &'a str,
        _verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        Box::pin(async {
            Ok(GithubUser {
                id: "7".into(),
                login: "newbie".into(),
            })
        })
    }
}

struct Site {
    router: Router,
    pool: PgPool,
    readme: Arc<FakeReadme>,
    now: Arc<Mutex<OffsetDateTime>>,
}

impl Site {
    fn new(pool: PgPool, answer: ProfileReadme) -> Self {
        let readme = FakeReadme::new(answer);
        let now = Arc::new(Mutex::new(at(0)));
        let clock_now = now.clone();
        let router = router(AppState {
            stats_cache: Default::default(),
            oauth_limit: Default::default(),
            pool: pool.clone(),
            clock: Clock::from_fn(move || *clock_now.lock().unwrap()),
            github: Arc::new(FixedUser),
            secure_cookies: true,
            fixtures: false,
            admin_github_ids: Arc::from([]),
            readme_source: readme.clone(),
        });
        Self {
            router,
            pool,
            readme,
            now,
        }
    }

    async fn user(&self, login: &str) -> (i64, String) {
        let now = *self.now.lock().unwrap();
        let id = profile::upsert_login(&self.pool, GitProvider::Github, "7", login, None, now)
            .await
            .unwrap();
        let sid = format!("sid-{login}");
        session::create(&self.pool, &sid, id, now, now + time::Duration::days(30))
            .await
            .unwrap();
        (id, sid)
    }

    async fn page(&self, path: &str, sid: Option<&str>) -> (StatusCode, String, String) {
        let mut request = Request::get(path);
        if let Some(sid) = sid {
            request = request.header(header::COOKIE, format!("u8views_session={sid}"));
        }
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let csp = response
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, csp, String::from_utf8_lossy(&body).into_owned())
    }

    fn advance(&self, seconds: i64) {
        let mut now = self.now.lock().unwrap();
        *now += time::Duration::seconds(seconds);
    }
}

const BADGE: &str = "![](https://u8views.com/api/v1/github/profiles/7/views/pixel.svg)";

#[sqlx::test]
async fn a_visitor_who_is_not_signed_in_sees_the_steps(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (status, csp, body) = site.page("/", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("c-alert"));
    assert!(body.contains("Get your badge in three steps"));
    assert!(!body.contains("Follow these steps to get started:"));
    // a guest sees no help panels: they would show (and link to) somebody else's profile
    assert!(!body.contains("c-guide__more"));
    assert!(!body.contains("No profile README yet?"));
    assert!(!body.contains("/edit/main/README.md"));
    // the reassurance under the hero button
    assert!(body.contains("Public data only: your GitHub user ID and username."));
    assert!(
        !csp.contains("connect-src"),
        "the browser does not call GitHub"
    );
    assert_eq!(site.readme.calls(), 0);
}

#[sqlx::test]
async fn a_user_without_a_repository_gets_the_filled_in_link_everywhere(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (_, sid) = site.user("alice").await;
    let (_, _, body) = site.page("/", Some(&sid)).await;
    let link = "https://github.com/new?owner=alice&#38;name=alice&#38;visibility=public";
    // the step link and the button of the mock form
    assert_eq!(body.matches(link).count(), 2, "{body}");
    assert!(!body.contains("href=\"https://github.com/new\""));
    assert!(!body.contains("Next: create your profile repository"));
    // the link cannot turn the README on: the hint comes before the link
    let hint = body.find("cannot turn the README on").unwrap();
    assert!(hint < body.find(link).unwrap());
    assert!(!body.contains("{username}"));
    assert!(!body.contains("style=\""));
}

#[sqlx::test]
async fn the_page_looks_again_when_the_user_comes_back_after_adding_the_badge(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::Text("# hi".into()));
    let (_, sid) = site.user("alice").await;

    let (_, _, body) = site.page("/", Some(&sid)).await;
    // the steps say it. The repository step is folded to a line, the badge code and the README steps are marked
    assert!(!body.contains("c-alert"));
    assert!(!body.contains("Next: add the badge to your README"));
    assert!(body.contains("Public repository alice/alice is created"));
    assert!(!body.contains("cannot turn the README on"));
    assert!(body.contains("c-guide__step is-done is-compact"));
    assert_eq!(body.matches("c-guide__step is-current").count(), 2);
    assert!(body.contains("https://github.com/alice/alice/edit/main/README.md"));
    assert_eq!(body.matches("js-copy-code-button").count(), 2);
    assert!(body.contains("total-count.svg&quot; alt=&quot;alice profile views&quot;&gt;"));
    assert_eq!(site.readme.calls(), 1);

    // the user adds the badge and reloads at once: not looked at again within the minute
    site.readme.set(Ok(ProfileReadme::Text(BADGE.into())));
    site.advance(20);
    let (_, _, body) = site.page("/", Some(&sid)).await;
    assert!(body.contains("c-guide__step is-current"));
    assert!(!body.contains("The badge is in your README"));
    assert_eq!(site.readme.calls(), 1);

    // a minute later the page looks and sees the badge
    site.advance(60);
    let (_, _, body) = site.page("/", Some(&sid)).await;
    assert!(!body.contains("c-alert"));
    assert!(body.contains("c-guide__step is-done"));
    assert_eq!(site.readme.calls(), 2);

    // from here on the daily worker is enough: no look on page views
    site.advance(3600);
    site.page("/", Some(&sid)).await;
    assert_eq!(site.readme.calls(), 2);
}

#[sqlx::test]
async fn views_show_a_working_counter_and_the_steps_are_done(pool: PgPool) {
    let site = Site::new(pool.clone(), ProfileReadme::Text(BADGE.into()));
    let (id, sid) = site.user("alice").await;
    site.page("/", Some(&sid)).await; // the first look finds the badge
    views::record(&pool, id, at(0)).await.unwrap().unwrap();
    let (_, _, body) = site.page("/github/alice", Some(&sid)).await;
    assert!(!body.contains("Your counter works"));
    assert!(body.contains("c-guide__step is-done"));
    assert!(body.contains("js-guide is-hidden\" data-collapsed"));
    assert!(body.contains("aria-expanded=\"false\""));
}

#[sqlx::test]
async fn the_link_to_the_editor_follows_the_default_branch(pool: PgPool) {
    let on = |branch: &str| {
        ProfileReadme::Text(Readme {
            text: "# hi".into(),
            place: Some(ReadmePlace {
                branch: branch.into(),
                path: Some("README.md".into()),
            }),
        })
    };
    let links = |body: &str, branch: &str| {
        body.matches(&format!(
            "https://github.com/alice/alice/edit/{branch}/README.md"
        ))
        .count()
    };
    let site = Site::new(pool, on("master"));
    let (_, sid) = site.user("alice").await;
    for path in ["/", "/guide", "/github/alice"] {
        let (_, _, body) = site.page(path, Some(&sid)).await;
        assert_eq!(links(&body, "master"), 2, "{path}");
        assert_eq!(links(&body, "main"), 0, "{path}");
    }
    // the branch was renamed
    site.readme.set(Ok(on("main")));
    site.advance(61);
    let (_, _, body) = site.page("/", Some(&sid)).await;
    assert_eq!((links(&body, "main"), links(&body, "master")), (2, 0));
}

#[sqlx::test]
async fn a_repository_without_a_readme_gets_a_link_that_creates_it(pool: PgPool) {
    let place = |path: Option<&str>| ReadmePlace {
        branch: "main".into(),
        path: path.map(str::to_owned),
    };
    let site = Site::new(pool, ProfileReadme::NoReadme(Some(place(None))));
    let (_, sid) = site.user("alice").await;
    let (_, _, body) = site.page("/", Some(&sid)).await;
    let new = "https://github.com/alice/alice/new/main?filename=README.md";
    assert_eq!(body.matches(new).count(), 2, "{body}");
    assert!(body.contains("Go to create the README.md file"));
    assert!(!body.contains("alice/alice/edit/"));

    // it is there now, with a name of its own
    site.readme.set(Ok(ProfileReadme::Text(Readme {
        text: "# hi".into(),
        place: Some(place(Some("readme.md"))),
    })));
    site.advance(61);
    let (_, _, body) = site.page("/", Some(&sid)).await;
    let edit = "https://github.com/alice/alice/edit/main/readme.md";
    assert_eq!(body.matches(edit).count(), 2);
    assert!(body.contains("Go to edit the README.md file"));
    assert!(!body.contains(new));
}

#[sqlx::test]
async fn the_steps_stay_open_until_something_is_counted(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::Text(BADGE.into()));
    let (_, sid) = site.user("alice").await;
    let (_, _, body) = site.page("/", Some(&sid)).await;
    assert!(body.contains("aria-expanded=\"true\""));
    assert!(body.contains("js-guide\">"));
    assert!(!body.contains("data-collapsed"));
}

#[sqlx::test]
async fn a_vanished_badge_sends_the_user_back_to_the_badge_steps(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::Text(BADGE.into()));
    let (_, sid) = site.user("alice").await;
    site.page("/", Some(&sid)).await;
    site.readme.set(Ok(ProfileReadme::Text("nothing".into())));
    site.advance(86_400 + 60);
    // the worker's daily look is simulated by the due check
    sqlx::query("UPDATE profile_readme_checks SET next_check_at = $1")
        .bind(at(0))
        .execute(&site.pool)
        .await
        .unwrap();
    let source = site.readme.clone();
    let clock_now = site.now.clone();
    let clock = Clock::from_fn(move || *clock_now.lock().unwrap());
    u8views::readme::check_due(
        &site.pool,
        &clock,
        source.as_ref(),
        &u8views::readme::markers("u8views.com"),
        10,
        std::time::Duration::ZERO,
    )
    .await
    .unwrap();
    let (_, _, body) = site.page("/", Some(&sid)).await;
    assert!(!body.contains("c-alert"));
    assert_eq!(body.matches("c-guide__step is-current").count(), 2);
}

#[sqlx::test]
async fn a_failed_look_leaves_the_state_alone(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (_, sid) = site.user("alice").await;
    site.readme.set(Err(ProbeError::Other("boom".into())));
    let (status, _, body) = site.page("/", Some(&sid)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("c-alert"));
    // nothing is known yet: no step is marked
    assert!(!body.contains("c-guide__step is-current"));
}

#[sqlx::test]
async fn sign_in_looks_at_the_readme_at_once(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::Text("hello".into()));
    let login = site
        .router
        .clone()
        .oneshot(Request::get("/login/github").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let flow = login
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|c| c.strip_prefix("u8views_oauth="))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let state = flow.split('.').next().unwrap().to_owned();
    let callback = site
        .router
        .clone()
        .oneshot(
            Request::get(format!("/oauth/callback/github?code=x&state={state}"))
                .header(header::COOKIE, format!("u8views_oauth={flow}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(callback.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(site.readme.calls(), 1);
    let (repo, counter): (String, String) =
        sqlx::query_as("SELECT repo_state::TEXT, counter_state::TEXT FROM profile_readme_checks")
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!((repo.as_str(), counter.as_str()), ("exists", "absent"));
}

#[sqlx::test]
async fn a_visitor_gets_a_blurred_placeholder_of_the_badge_code_and_a_sign_in_button(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (_, _, body) = site.page("/", None).await;
    assert_eq!(body.matches("c-copy c-copy--locked").count(), 2);
    assert!(body.contains("c-guide__panel--locked"));
    assert!(body.contains("c-guide__lock"));
    assert!(
        body.contains("/profiles/0000000/"),
        "the placeholder, not a real id"
    );
    assert!(
        !body.contains("c-copy__button"),
        "nothing to copy before signing in"
    );
    assert!(!body.contains("-blur.jpg"), "no pictures: the blur is CSS");
}

#[sqlx::test]
async fn a_signed_in_user_gets_the_real_badge_code_to_copy(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (_, sid) = site.user("alice").await;
    let (_, _, body) = site.page("/", Some(&sid)).await;
    assert!(!body.contains("c-copy--locked"));
    assert!(body.contains("Follow these steps to get started:"));
    assert!(!body.contains("c-guide__more"));
    assert!(!body.contains("Public data only"));
    assert_eq!(body.matches("js-copy-code-button").count(), 2);
    assert!(
        body.contains("/profiles/7/views/"),
        "the provider id of the account"
    );
}

#[sqlx::test]
async fn the_api_page_hides_the_profile_urls_from_a_visitor(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (status, _, body) = site.page("/api", None).await;
    assert_eq!(status, StatusCode::OK);
    // the three URLs with a profile ID are blurred placeholders, the one without an ID is not
    assert_eq!(body.matches("c-copy c-copy--locked").count(), 3);
    assert!(body.contains("/api/v1/users/stats.json"));
    assert!(body.contains("<a href=\"/login/github\" class=\"c-link\">"));
    // the responses are samples
    assert!(body.contains("day_count&#34;: 17"));
}

#[sqlx::test]
async fn the_api_page_shows_the_signed_in_user_their_own_urls_and_data(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (id, sid) = site.user("alice").await;
    for _ in 0..3 {
        views::record(&site.pool, id, at(1)).await.unwrap();
    }
    let (status, _, body) = site.page("/api", Some(&sid)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("c-copy--locked"));
    assert!(body.contains("/api/v1/github/profiles/7/views/count.json"));
    assert!(body.contains(
        "day_count&#34;: 3, &#34;week_count&#34;: 3, &#34;month_count&#34;: 3, &#34;total_count&#34;: 3"
    ));
    // the series is cut after the first points
    assert!(body.contains(", …]"));
    assert!(!body.contains("day_count&#34;: 17"));
}

#[sqlx::test]
async fn the_home_page_puts_the_registrations_and_the_offer_right_after_the_steps(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (alice, _) = site.user("alice").await;
    views::record(&site.pool, alice, at(1)).await.unwrap();
    let (_, _, guest) = site.page("/", None).await;
    let pos = |needle: &str| guest.find(needle).unwrap_or_else(|| panic!("{needle}"));
    let steps = pos("Get your badge in three steps");
    let joined = pos("Recently joined");
    let offer = pos("Let us do the README part");
    let charts = pos("Charts on your page");
    let questions = pos("<h2 class=\"c-section__title\">Questions");
    let ready = pos("Ready to count your views?");
    let footer = pos("<footer");
    assert!(steps < joined && joined < offer && offer < charts);
    assert!(questions < ready && ready < footer);
    assert!(guest.contains("no email"));
    assert!(guest.contains("we may open a pull request"));

    // the offer is for a visitor: a signed-in user has the steps instead
    let (_, sid) = site.user("bob").await;
    let (_, _, member) = site.page("/", Some(&sid)).await;
    assert!(!member.contains("Let us do the README part"));
    assert!(!member.contains("Ready to count your views?"));
}

#[sqlx::test]
async fn the_home_page_has_no_empty_registration_list(pool: PgPool) {
    let site = Site::new(pool, ProfileReadme::RepoMissing);
    let (_, _, body) = site.page("/", None).await;
    assert!(!body.contains("Recently joined"));
    assert!(body.contains("Charts on your page"));
}
