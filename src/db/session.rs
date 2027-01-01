//! Server-side sessions: the browser holds a random id, the table holds its SHA-256 (`sessions.sid_hash`).

use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::db::profile::ProfileSummary;

/// The value stored for a session id taken from a cookie.
pub fn hash_sid(sid: &str) -> Vec<u8> {
    Sha256::digest(sid.as_bytes()).to_vec()
}

pub async fn create(
    pool: &PgPool,
    sid: &str,
    profile_id: i64,
    now: OffsetDateTime,
    expires_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO sessions (sid_hash, profile_id, created_at, expires_at)
        VALUES ($1, $2, $3, $4)
        "#,
        hash_sid(sid),
        profile_id,
        now,
        expires_at,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The profile of a live session; a hidden profile ("forget me") has no session.
pub async fn find_profile(
    pool: &PgPool,
    sid: &str,
    now: OffsetDateTime,
) -> Result<Option<ProfileSummary>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT p.id AS id, p.provider_user_id AS provider_user_id, p.username AS username
        FROM sessions AS s
        INNER JOIN profiles AS p ON p.id = s.profile_id
        WHERE s.sid_hash = $1
          AND s.expires_at > $2
          AND p.deletion_requested_at IS NULL
        "#,
        hash_sid(sid),
        now,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| ProfileSummary {
        id: r.id,
        provider_user_id: r.provider_user_id,
        username: r.username,
        csrf: String::new(),
    }))
}

pub async fn delete(pool: &PgPool, sid: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        DELETE FROM sessions AS s
        WHERE s.sid_hash = $1
        "#,
        hash_sid(sid),
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Removes the sessions that have expired (an expired session signs nobody in anyway: `find_profile` checks `expires_at`).
/// Returns how many were removed.
pub async fn delete_expired(pool: &PgPool, now: OffsetDateTime) -> Result<u64, sqlx::Error> {
    let done = sqlx::query!(
        r#"
        DELETE FROM sessions AS s
        WHERE s.expires_at <= $1
        "#,
        now,
    )
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

/// Records that the owner of the session has just proved who they are at the provider.
pub async fn mark_reauthed(
    pool: &PgPool,
    sid: &str,
    now: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE sessions AS s
        SET reauthed_at = $2
        WHERE s.sid_hash = $1
        "#,
        hash_sid(sid),
        now,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Whether the session proved who it belongs to at `since` or later.
pub async fn reauthed_since(
    pool: &PgPool,
    sid: &str,
    since: OffsetDateTime,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT (s.reauthed_at >= $2) AS "fresh?"
        FROM sessions AS s
        WHERE s.sid_hash = $1
        "#,
        hash_sid(sid),
        since,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| r.fresh).unwrap_or(false))
}
