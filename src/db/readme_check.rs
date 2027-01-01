//! What is known about the profile repository and README of each profile (`profile_readme_checks`, docs/decisions.md, "README checks and the guide").

use sqlx::{PgPool, Type};
use time::OffsetDateTime;

use crate::provider::GitProvider;

/// Mirrors the `PROFILE_REPO_STATE` enum of the schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Type)]
#[sqlx(type_name = "profile_repo_state", rename_all = "snake_case")]
pub enum RepoState {
    Unknown,
    Missing,
    Exists,
}

/// Mirrors the `README_COUNTER_STATE` enum of the schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Type)]
#[sqlx(type_name = "readme_counter_state", rename_all = "snake_case")]
pub enum CounterState {
    Unknown,
    Absent,
    Present,
    Removed,
}

/// A profile whose check is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub profile_id: i64,
    pub username: String,
    pub counter_state: CounterState,
}

/// The profiles to look at: first those never looked at, the newest registrations first (they are the likeliest to still want the
/// badge); then the rechecks, the longest-waiting first. Hidden profiles ("forget me") are not looked at.
pub async fn due(
    pool: &PgPool,
    provider: GitProvider,
    now: OffsetDateTime,
    limit: i64,
) -> Result<Vec<Due>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT p.id AS id, p.username AS username, c.counter_state AS "counter_state: CounterState"
        FROM profile_readme_checks AS c
            INNER JOIN profiles AS p ON p.id = c.profile_id
        WHERE p.provider = $1
          AND p.deletion_requested_at IS NULL
          AND c.next_check_at <= $2
        ORDER BY (c.checked_at IS NULL) DESC,
                 CASE WHEN c.checked_at IS NULL THEN p.created_at END DESC,
                 c.next_check_at ASC,
                 p.id ASC
        LIMIT $3
        "#,
        provider as GitProvider,
        now,
        limit,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Due {
            profile_id: r.id,
            username: r.username,
            counter_state: r.counter_state,
        })
        .collect())
}

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding<'a> {
    pub repo: RepoState,
    pub counter: CounterState,
    /// the counter is in the README now
    pub counter_found: bool,
    /// the branch of the README, when there is one
    pub branch: Option<&'a str>,
}

/// Stores the answer of a check. The first sighting of the counter sets `first_seen_at` and is never overwritten.
pub async fn record(
    pool: &PgPool,
    profile_id: i64,
    finding: Finding<'_>,
    now: OffsetDateTime,
    next_check_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE profile_readme_checks
        SET repo_state    = $2,
            counter_state = $3,
            first_seen_at = CASE WHEN $4 = TRUE THEN COALESCE(first_seen_at, $5) ELSE first_seen_at END,
            last_seen_at  = CASE WHEN $4 = TRUE THEN $5 ELSE last_seen_at END,
            checked_at    = $5,
            next_check_at = $6,
            readme_branch = $7
        WHERE profile_id = $1
        "#,
        profile_id,
        finding.repo as RepoState,
        finding.counter as CounterState,
        finding.counter_found,
        now,
        next_check_at,
        finding.branch,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// A failed attempt: only the time of the next one changes.
pub async fn postpone(
    pool: &PgPool,
    profile_id: i64,
    next_check_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE profile_readme_checks
        SET next_check_at = $2
        WHERE profile_id = $1
        "#,
        profile_id,
        next_check_at,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// A live attempt that got no answer from GitHub: `checked_at` stays, `attempted_at` moves, so the pages do not ask again at once.
pub async fn attempted(
    pool: &PgPool,
    profile_id: i64,
    now: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE profile_readme_checks
        SET attempted_at = $2
        WHERE profile_id = $1
        "#,
        profile_id,
        now,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// What is known about one profile: the check and the views counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub repo: RepoState,
    pub counter: CounterState,
    pub total_views: i64,
    pub checked_at: Option<OffsetDateTime>,
    /// the last live attempt, answered or not
    pub attempted_at: Option<OffsetDateTime>,
    /// the branch of the README, when it is known
    pub branch: Option<String>,
}

pub async fn status(pool: &PgPool, profile_id: i64) -> Result<Option<Status>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT c.repo_state AS "repo_state: RepoState", c.counter_state AS "counter_state: CounterState",
               v.total_views AS total_views, c.checked_at AS checked_at, c.attempted_at AS attempted_at,
               c.readme_branch AS readme_branch
        FROM profile_readme_checks AS c
            INNER JOIN profile_view_counters AS v ON v.profile_id = c.profile_id
        WHERE c.profile_id = $1
        "#,
        profile_id,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Status {
        repo: r.repo_state,
        counter: r.counter_state,
        total_views: r.total_views,
        checked_at: r.checked_at,
        attempted_at: r.attempted_at,
        branch: r.readme_branch,
    }))
}
