//! The check of the profile README: is our counter in it (docs/decisions.md, "README checks and the guide"). The rules are plain functions; `check_due` is one
//! round of the worker (testable without sleeping); `run` is the loop that `mainserver` spawns.

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use time::OffsetDateTime;

use crate::clock::Clock;
use crate::db::readme_check::{self, CounterState, Due, Finding, RepoState};
use crate::github::{ProbeError, ProfileReadme, ReadmeSource};
use crate::guide::REFRESH_AFTER;
use crate::provider::GitProvider;

/// How often a README with the counter is read again, and one without it (a person may add it any minute), and after a failure.
pub const RECHECK_PRESENT: Duration = Duration::from_secs(24 * 3600);
pub const RECHECK_OTHER: Duration = Duration::from_secs(6 * 3600);
pub const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(3600);
/// When GitHub says "limit" without saying for how long.
pub const DEFAULT_RATE_LIMIT_WAIT: Duration = Duration::from_secs(600);
pub const MAX_RATE_LIMIT_WAIT: Duration = Duration::from_secs(3600);
/// When GitHub does not accept our token: only a person can help, so this is how often the log repeats it.
pub const TOKEN_REFUSED_WAIT: Duration = Duration::from_secs(3600);

/// The strings whose presence in a README means that the counter is there: the badge URL of this deployment only (a production
/// badge does not count on staging: it is another counter). The `//` before the host is a boundary: `staging.u8views.com/api/v1/`
/// must not pass for `u8views.com/api/v1/`, nor the other way round.
pub fn markers(site_host: &str) -> Vec<String> {
    vec![format!("//{site_host}/api/v1/")]
}

pub fn has_counter(readme: &str, markers: &[String]) -> bool {
    markers
        .iter()
        .any(|marker| readme.contains(marker.as_str()))
}

/// The new counter state: what the README says now, and what it said before (a counter that was there and is gone is `Removed`).
pub fn next_counter_state(previous: CounterState, found: bool) -> CounterState {
    match (found, previous) {
        (true, _) => CounterState::Present,
        (false, CounterState::Present | CounterState::Removed) => CounterState::Removed,
        (false, CounterState::Absent | CounterState::Unknown) => CounterState::Absent,
    }
}

pub fn recheck_delay(counter: CounterState) -> Duration {
    match counter {
        CounterState::Present => RECHECK_PRESENT,
        _ => RECHECK_OTHER,
    }
}

/// What a GitHub answer means for the profile.
pub fn interpret<'a>(
    answer: &'a ProfileReadme,
    previous: CounterState,
    markers: &[String],
) -> Finding<'a> {
    let (repo, counter_found) = match answer {
        ProfileReadme::RepoMissing => (RepoState::Missing, false),
        ProfileReadme::NoReadme(_) => (RepoState::Exists, false),
        ProfileReadme::Text(readme) => (RepoState::Exists, has_counter(&readme.text, markers)),
    };
    Finding {
        repo,
        counter: next_counter_state(previous, counter_found),
        counter_found,
        place: answer.place(),
    }
}

/// What one round did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Round {
    pub checked: usize,
    pub failed: usize,
    /// GitHub's limit stopped the round; wait this long before the next one
    pub rate_limited: Option<Duration>,
    /// GitHub does not accept our token: nothing more was asked in this round, everything stays due
    pub token_refused: bool,
}

fn after(now: OffsetDateTime, delay: Duration) -> OffsetDateTime {
    now + time::Duration::try_from(delay).unwrap_or(time::Duration::HOUR)
}

fn before(now: OffsetDateTime, delay: Duration) -> OffsetDateTime {
    now - time::Duration::try_from(delay).unwrap_or(time::Duration::MINUTE)
}

/// Looks at one profile now (at sign-in, or when the user comes back to the page) and stores the answer. `Ok(false)`: nothing new,
/// because GitHub gave no answer (limit, network; the worker will try again), or because somebody has looked within `REFRESH_AFTER`
/// or is looking right now. The attempt is stored before GitHub is asked, so parallel requests of one person ask it once.
pub async fn check_profile(
    pool: &PgPool,
    clock: &Clock,
    source: &dyn ReadmeSource,
    markers: &[String],
    profile_id: i64,
    username: &str,
    previous: CounterState,
) -> Result<bool, sqlx::Error> {
    let started = clock.now();
    if !readme_check::claim(pool, profile_id, started, before(started, REFRESH_AFTER)).await? {
        return Ok(false);
    }
    // a person is waiting: do not hold the page for longer than this
    let answer = tokio::time::timeout(LIVE_CHECK_TIMEOUT, source.fetch(username)).await;
    let Ok(Ok(answer)) = answer else {
        return Ok(false);
    };
    let now = clock.now();
    let finding = interpret(&answer, previous, markers);
    readme_check::record(
        pool,
        profile_id,
        finding,
        now,
        after(now, recheck_delay(finding.counter)),
    )
    .await?;
    Ok(true)
}

/// How long a page waits for GitHub.
pub const LIVE_CHECK_TIMEOUT: Duration = Duration::from_secs(3);

/// Checks up to `batch` due profiles, one at a time, `pause` apart. A failed profile is postponed and the round goes on;
/// the limit of the GitHub API ends the round (the profile stays due).
pub async fn check_due(
    pool: &PgPool,
    clock: &Clock,
    source: &dyn ReadmeSource,
    markers: &[String],
    batch: i64,
    pause: Duration,
) -> Result<Round, sqlx::Error> {
    let due: Vec<Due> = readme_check::due(pool, GitProvider::Github, clock.now(), batch).await?;
    let mut round = Round::default();
    for (index, item) in due.iter().enumerate() {
        if index > 0 && !pause.is_zero() {
            tokio::time::sleep(pause).await;
        }
        let answer = source.fetch(&item.username).await;
        let now = clock.now();
        match answer {
            Ok(answer) => {
                let finding = interpret(&answer, item.counter_state, markers);
                readme_check::record(
                    pool,
                    item.profile_id,
                    finding,
                    now,
                    after(now, recheck_delay(finding.counter)),
                )
                .await?;
                round.checked += 1;
            }
            Err(ProbeError::RateLimited { retry_after }) => {
                round.rate_limited = Some(
                    retry_after
                        .unwrap_or(DEFAULT_RATE_LIMIT_WAIT)
                        .min(MAX_RATE_LIMIT_WAIT),
                );
                return Ok(round);
            }
            Err(ProbeError::TokenRefused) => {
                round.token_refused = true;
                return Ok(round);
            }
            Err(ProbeError::Other(message)) => {
                tracing::warn!(profile_id = item.profile_id, %message, "cannot read the profile README");
                readme_check::postpone(pool, item.profile_id, after(now, RETRY_AFTER_FAILURE))
                    .await?;
                round.failed += 1;
            }
        }
    }
    Ok(round)
}

/// How many profiles one round takes, how long to wait between two requests and when nothing is due.
const BATCH: i64 = 20;
const PAUSE: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_secs(60);

/// The worker loop; never returns.
pub async fn run(pool: PgPool, clock: Clock, source: Arc<dyn ReadmeSource>, markers: Vec<String>) {
    loop {
        let wait = match check_due(&pool, &clock, source.as_ref(), &markers, BATCH, PAUSE).await {
            Ok(Round {
                token_refused: true,
                ..
            }) => {
                tracing::error!(
                    seconds = TOKEN_REFUSED_WAIT.as_secs(),
                    "GitHub refused GITHUB_API_TOKEN (expired or revoked): the README checks wait; set a new token and restart"
                );
                TOKEN_REFUSED_WAIT
            }
            Ok(Round {
                rate_limited: Some(wait),
                ..
            }) => {
                tracing::warn!(
                    seconds = wait.as_secs(),
                    "GitHub API limit: the README checks wait"
                );
                wait
            }
            Ok(round) if round.checked + round.failed > 0 => {
                tracing::info!(
                    checked = round.checked,
                    failed = round.failed,
                    "README checks"
                );
                Duration::ZERO
            }
            Ok(_) => IDLE,
            Err(error) => {
                tracing::error!(%error, "README check round failed");
                IDLE
            }
        };
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{Readme, ReadmePlace};

    fn markers_of(host: &str) -> Vec<String> {
        markers(host)
    }

    #[test]
    fn the_counter_is_found_by_the_badge_url_of_this_site() {
        let readme =
            "[![v](https://staging.u8views.com/api/v1/github/profiles/1/views/total-count.svg)](x)";
        assert!(has_counter(readme, &markers_of("staging.u8views.com")));
        assert!(!has_counter(readme, &markers_of("u8views.com")));
        let production = "![](https://u8views.com/api/v1/github/profiles/1/views/pixel.svg)";
        assert!(!has_counter(production, &markers_of("staging.u8views.com")));
        assert!(has_counter(production, &markers_of("u8views.com")));
        assert!(!has_counter("# hello", &markers_of("u8views.com")));
        // a staging badge is not a production one, and a bare mention in the text is not a badge
        assert!(!has_counter(
            "see u8views.com/api/v1/ docs",
            &markers_of("u8views.com")
        ));
    }

    #[test]
    fn a_deployment_recognises_only_its_own_badge() {
        assert_eq!(
            markers("u8views.com"),
            vec!["//u8views.com/api/v1/".to_owned()]
        );
        assert_eq!(
            markers("staging.u8views.com"),
            vec!["//staging.u8views.com/api/v1/".to_owned()]
        );
    }

    #[test]
    fn a_counter_that_was_there_and_is_gone_is_removed_for_good() {
        use CounterState::*;
        assert_eq!(next_counter_state(Unknown, true), Present);
        assert_eq!(next_counter_state(Unknown, false), Absent);
        assert_eq!(next_counter_state(Absent, false), Absent);
        assert_eq!(next_counter_state(Present, false), Removed);
        assert_eq!(next_counter_state(Removed, false), Removed);
        assert_eq!(next_counter_state(Removed, true), Present);
        assert_eq!(next_counter_state(Absent, true), Present);
    }

    #[test]
    fn answers_map_to_states() {
        let markers = markers_of("u8views.com");
        let finding = |repo, counter, counter_found| Finding {
            repo,
            counter,
            counter_found,
            place: None,
        };
        let master = ReadmePlace {
            branch: "master".to_owned(),
            path: Some("README.md".to_owned()),
        };
        let with = ProfileReadme::Text("https://u8views.com/api/v1/x".into());
        let without = ProfileReadme::Text(Readme {
            text: "hi".to_owned(),
            place: Some(master.clone()),
        });
        assert_eq!(
            interpret(&with, CounterState::Unknown, &markers),
            finding(RepoState::Exists, CounterState::Present, true)
        );
        assert_eq!(
            interpret(&without, CounterState::Present, &markers),
            Finding {
                place: Some(&master),
                ..finding(RepoState::Exists, CounterState::Removed, false)
            }
        );
        assert_eq!(
            interpret(
                &ProfileReadme::NoReadme(None),
                CounterState::Unknown,
                &markers
            ),
            finding(RepoState::Exists, CounterState::Absent, false)
        );
        // a repository that was deleted after the counter was seen: the counter is gone too
        assert_eq!(
            interpret(&ProfileReadme::RepoMissing, CounterState::Present, &markers),
            finding(RepoState::Missing, CounterState::Removed, false)
        );
        assert_eq!(
            interpret(&ProfileReadme::RepoMissing, CounterState::Unknown, &markers),
            finding(RepoState::Missing, CounterState::Absent, false)
        );
    }

    #[test]
    fn present_counters_are_read_less_often() {
        assert!(recheck_delay(CounterState::Present) > recheck_delay(CounterState::Absent));
        assert_eq!(recheck_delay(CounterState::Removed), RECHECK_OTHER);
    }
}
