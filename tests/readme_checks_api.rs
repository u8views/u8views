//! The README check (worker rounds with a fake GitHub) against a real PostgreSQL.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sqlx::PgPool;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use u8views::clock::Clock;
use u8views::db::profile;
use u8views::github::{BoxFuture, ProbeError, ProfileReadme, ReadmeSource};
use u8views::provider::GitProvider;
use u8views::readme::{self, RECHECK_OTHER, RETRY_AFTER_FAILURE};

fn at(day: u8, hour: u8) -> OffsetDateTime {
    let date = Date::from_calendar_date(2026, Month::March, day).unwrap();
    PrimitiveDateTime::new(date, Time::from_hms(hour, 0, 0).unwrap()).assume_utc()
}

/// A GitHub whose answers are set per login.
#[derive(Default)]
struct FakeSource {
    answers: Mutex<HashMap<String, Result<ProfileReadme, ProbeError>>>,
    asked: Mutex<Vec<String>>,
}

impl FakeSource {
    fn set(&self, login: &str, answer: Result<ProfileReadme, ProbeError>) {
        self.answers
            .lock()
            .unwrap()
            .insert(login.to_owned(), answer);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl ReadmeSource for FakeSource {
    fn fetch<'a>(&'a self, login: &'a str) -> BoxFuture<'a, Result<ProfileReadme, ProbeError>> {
        self.asked.lock().unwrap().push(login.to_owned());
        let answer = self
            .answers
            .lock()
            .unwrap()
            .get(login)
            .cloned()
            .unwrap_or(Ok(ProfileReadme::RepoMissing));
        Box::pin(async move { answer })
    }
}

async fn register(pool: &PgPool, id: &str, login: &str, now: OffsetDateTime) -> i64 {
    profile::upsert_login(pool, GitProvider::Github, id, login, None, now)
        .await
        .unwrap()
}

fn clock_at(time: Arc<Mutex<OffsetDateTime>>) -> Clock {
    Clock::from_fn(move || *time.lock().unwrap())
}

async fn round(pool: &PgPool, clock: &Clock, source: &FakeSource) -> readme::Round {
    readme::check_due(
        pool,
        clock,
        source,
        &readme::markers("u8views.com"),
        100,
        Duration::ZERO,
    )
    .await
    .unwrap()
}

async fn states(pool: &PgPool, login: &str) -> (String, String) {
    sqlx::query_as::<_, (String, String)>(
        "SELECT c.repo_state::TEXT, c.counter_state::TEXT FROM profile_readme_checks AS c \
         INNER JOIN profiles AS p ON p.id = c.profile_id WHERE p.username = $1",
    )
    .bind(login)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn sign_in_creates_an_unchecked_row_and_the_worker_classifies_it(pool: PgPool) {
    register(&pool, "1", "has", at(10, 9)).await;
    register(&pool, "2", "empty", at(10, 9)).await;
    register(&pool, "3", "norepo", at(10, 9)).await;
    assert_eq!(
        states(&pool, "has").await,
        ("unknown".into(), "unknown".into())
    );

    let source = FakeSource::default();
    source.set(
        "has",
        Ok(ProfileReadme::Text(
            "![](https://u8views.com/api/v1/github/profiles/1/views/pixel.svg)".into(),
        )),
    );
    source.set("empty", Ok(ProfileReadme::Text("# hi".into())));
    let clock = clock_at(Arc::new(Mutex::new(at(10, 10))));
    let result = round(&pool, &clock, &source).await;

    assert_eq!(result.checked, 3);
    assert_eq!(
        states(&pool, "has").await,
        ("exists".into(), "present".into())
    );
    assert_eq!(
        states(&pool, "empty").await,
        ("exists".into(), "absent".into())
    );
    assert_eq!(
        states(&pool, "norepo").await,
        ("missing".into(), "absent".into())
    );

    // nothing is due right after: nobody is asked twice
    let again = round(&pool, &clock, &source).await;
    assert_eq!(again.checked, 0);
    assert_eq!(source.asked().len(), 3);
}

#[sqlx::test]
async fn a_counter_that_disappears_is_removed_and_a_returned_one_is_present(pool: PgPool) {
    register(&pool, "1", "flip", at(10, 9)).await;
    let source = FakeSource::default();
    let time = Arc::new(Mutex::new(at(10, 10)));
    let clock = clock_at(time.clone());

    source.set(
        "flip",
        Ok(ProfileReadme::Text("https://u8views.com/api/v1/x".into())),
    );
    round(&pool, &clock, &source).await;
    let first_seen: OffsetDateTime =
        sqlx::query_scalar("SELECT first_seen_at FROM profile_readme_checks")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(first_seen, at(10, 10));

    // a day later the README no longer has it
    *time.lock().unwrap() = at(12, 10);
    source.set("flip", Ok(ProfileReadme::Text("nothing".into())));
    round(&pool, &clock, &source).await;
    assert_eq!(
        states(&pool, "flip").await,
        ("exists".into(), "removed".into())
    );

    // and it comes back: present again, first_seen_at kept, last_seen_at moved
    *time.lock().unwrap() = at(20, 10);
    source.set(
        "flip",
        Ok(ProfileReadme::Text("https://u8views.com/api/v1/x".into())),
    );
    round(&pool, &clock, &source).await;
    assert_eq!(
        states(&pool, "flip").await,
        ("exists".into(), "present".into())
    );
    let (first, last): (OffsetDateTime, OffsetDateTime) =
        sqlx::query_as("SELECT first_seen_at, last_seen_at FROM profile_readme_checks")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(first, at(10, 10));
    assert_eq!(last, at(20, 10));
}

#[sqlx::test]
async fn a_failure_postpones_that_profile_and_the_round_goes_on(pool: PgPool) {
    register(&pool, "1", "broken", at(10, 9)).await;
    register(&pool, "2", "fine", at(10, 9)).await;
    let source = FakeSource::default();
    source.set("broken", Err(ProbeError::Other("HTTP 500".into())));
    source.set("fine", Ok(ProfileReadme::NoReadme(None)));
    let clock = clock_at(Arc::new(Mutex::new(at(10, 10))));

    let result = round(&pool, &clock, &source).await;
    assert_eq!((result.checked, result.failed), (1, 1));
    assert_eq!(
        states(&pool, "broken").await,
        ("unknown".into(), "unknown".into())
    );
    let next: OffsetDateTime = sqlx::query_scalar(
        "SELECT c.next_check_at FROM profile_readme_checks AS c INNER JOIN profiles AS p ON p.id = c.profile_id WHERE p.username = 'broken'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        next,
        at(10, 10) + time::Duration::try_from(RETRY_AFTER_FAILURE).unwrap()
    );
    assert!(RECHECK_OTHER > Duration::ZERO);
}

#[sqlx::test]
async fn a_live_look_without_an_answer_is_remembered_so_pages_do_not_repeat_it(pool: PgPool) {
    let id = register(&pool, "1", "waiting", at(10, 9)).await;
    let source = FakeSource::default();
    source.set(
        "waiting",
        Err(ProbeError::RateLimited { retry_after: None }),
    );
    let now = at(10, 10);
    let clock = clock_at(Arc::new(Mutex::new(now)));

    let stored = readme::check_profile(
        &pool,
        &clock,
        &source,
        &readme::markers("u8views.com"),
        id,
        "waiting",
        u8views::db::readme_check::CounterState::Unknown,
    )
    .await
    .unwrap();
    assert!(!stored, "no answer");

    let status = u8views::db::readme_check::status(&pool, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.checked_at, None, "an attempt is not a check");
    assert_eq!(status.attempted_at, Some(now));
    assert!(!u8views::guide::needs_refresh(
        &status,
        now + time::Duration::seconds(10)
    ));
    assert!(u8views::guide::needs_refresh(
        &status,
        now + time::Duration::seconds(61)
    ));
}

#[sqlx::test]
async fn of_parallel_looks_at_one_profile_only_one_asks_github(pool: PgPool) {
    let id = register(&pool, "1", "waiting", at(10, 9)).await;
    let source = Arc::new(FakeSource::default());
    source.set("waiting", Ok(ProfileReadme::Text("hello".into())));
    let now = Arc::new(Mutex::new(at(10, 10)));
    let look = || {
        let (pool, source, now) = (pool.clone(), source.clone(), now.clone());
        tokio::spawn(async move {
            readme::check_profile(
                &pool,
                &clock_at(now),
                source.as_ref(),
                &readme::markers("u8views.com"),
                id,
                "waiting",
                u8views::db::readme_check::CounterState::Unknown,
            )
            .await
            .unwrap()
        })
    };
    let mut looked = 0;
    for task in (0..10).map(|_| look()).collect::<Vec<_>>() {
        looked += usize::from(task.await.unwrap());
    }
    assert_eq!((looked, source.asked().len()), (1, 1));

    // the next one is allowed a minute later
    *now.lock().unwrap() += time::Duration::seconds(59);
    assert!(!look().await.unwrap());
    *now.lock().unwrap() += time::Duration::seconds(1);
    assert!(look().await.unwrap());
    assert_eq!(source.asked().len(), 2);
}

#[sqlx::test]
async fn the_rate_limit_ends_the_round_and_leaves_the_rest_due(pool: PgPool) {
    register(&pool, "1", "a", at(10, 9)).await;
    register(&pool, "2", "b", at(10, 9)).await;
    let source = FakeSource::default();
    source.set(
        "a",
        Err(ProbeError::RateLimited {
            retry_after: Some(Duration::from_secs(120)),
        }),
    );
    let clock = clock_at(Arc::new(Mutex::new(at(10, 10))));

    let result = round(&pool, &clock, &source).await;
    assert_eq!(result.checked, 0);
    assert_eq!(result.rate_limited, Some(Duration::from_secs(120)));
    assert_eq!(
        source.asked(),
        vec!["a".to_owned()],
        "stopped at the first answer of the limit"
    );
    assert_eq!(
        states(&pool, "b").await,
        ("unknown".into(), "unknown".into())
    );
}

#[sqlx::test]
async fn a_refused_token_ends_the_round_and_postpones_nobody(pool: PgPool) {
    register(&pool, "1", "a", at(10, 9)).await;
    register(&pool, "2", "b", at(10, 9)).await;
    let source = FakeSource::default();
    for login in ["a", "b"] {
        source.set(login, Err(ProbeError::TokenRefused));
    }
    let clock = clock_at(Arc::new(Mutex::new(at(10, 10))));
    let result = round(&pool, &clock, &source).await;
    assert!(result.token_refused);
    assert_eq!((result.checked, result.failed), (0, 0));
    assert_eq!(source.asked().len(), 1, "no point in asking about the next");

    // with a new token both are checked at once, not an hour later
    for login in ["a", "b"] {
        source.set(login, Ok(ProfileReadme::Text("hello".into())));
    }
    let result = round(&pool, &clock, &source).await;
    assert_eq!((result.checked, result.token_refused), (2, false));
}

#[sqlx::test]
async fn hidden_profiles_are_not_checked(pool: PgPool) {
    let id = register(&pool, "1", "gone", at(10, 9)).await;
    sqlx::query("UPDATE profiles SET deletion_requested_at = $2 WHERE id = $1")
        .bind(id)
        .bind(at(10, 9))
        .execute(&pool)
        .await
        .unwrap();
    let source = FakeSource::default();
    let clock = clock_at(Arc::new(Mutex::new(at(10, 10))));
    assert_eq!(round(&pool, &clock, &source).await.checked, 0);
    assert!(source.asked().is_empty());
}

#[sqlx::test]
async fn never_checked_profiles_go_first_newest_first_then_the_longest_waiting(pool: PgPool) {
    register(&pool, "1", "old", at(1, 9)).await;
    register(&pool, "2", "recheck_later", at(5, 9)).await;
    register(&pool, "3", "new", at(9, 9)).await;
    register(&pool, "4", "recheck_sooner", at(2, 9)).await;
    for (login, due_at) in [("recheck_later", at(9, 12)), ("recheck_sooner", at(9, 11))] {
        sqlx::query("UPDATE profile_readme_checks SET checked_at = $2, next_check_at = $2 WHERE profile_id = (SELECT id FROM profiles WHERE username = $1)")
            .bind(login)
            .bind(due_at)
            .execute(&pool)
            .await
            .unwrap();
    }
    let due = u8views::db::readme_check::due(
        &pool,
        u8views::provider::GitProvider::Github,
        at(10, 10),
        10,
    )
    .await
    .unwrap();
    let order: Vec<&str> = due.iter().map(|item| item.username.as_str()).collect();
    assert_eq!(order, ["new", "old", "recheck_sooner", "recheck_later"]);
}
