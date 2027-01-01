//! Housekeeping of the account data (docs/decisions.md, "Deleting a profile"): the physical erasure of the profiles that asked to be deleted (the data
//! goes after the grace period, in which signing in again restores the profile) and the removal of the sessions that have expired.
//! Nothing is kept about an erased profile.

use std::time::Duration;

use sqlx::PgPool;
use time::OffsetDateTime;

use crate::clock::Clock;
use crate::db::session;

/// How long a hidden profile can still be restored.
pub const GRACE: time::Duration = time::Duration::days(30);

/// Erases the profiles hidden for at least `GRACE`, the longest hidden first, each with its own statement: one profile with years
/// of hourly rows takes about a tenth of a second, many of them in one statement would run into `statement_timeout`, and the same
/// statement would fail again every hour. A profile that cannot be erased is logged and tried again in the next round, the others
/// go on. Returns how many were erased; an error only when the database cannot be asked at all.
pub async fn erase_due(pool: &PgPool, now: OffsetDateTime) -> Result<u64, sqlx::Error> {
    let hidden_until = now - GRACE;
    let due = sqlx::query!(
        r#"
        SELECT p.id AS id
        FROM profiles AS p
        WHERE p.deletion_requested_at <= $1
        ORDER BY p.deletion_requested_at ASC
        "#,
        hidden_until,
    )
    .fetch_all(pool)
    .await?;
    let mut erased = 0;
    for profile in due {
        match erase(pool, profile.id, hidden_until).await {
            Ok(true) => erased += 1,
            // restored meanwhile
            Ok(false) => {}
            Err(error @ sqlx::Error::Database(_)) => {
                tracing::error!(%error, profile_id = profile.id, "cannot erase the profile");
            }
            Err(error) => return Err(error),
        }
    }
    Ok(erased)
}

/// Erases one profile: its row and, by `ON DELETE CASCADE`, everything that belongs to it, in one statement, so it is never half
/// erased. The condition is checked here again on purpose: when somebody signs in while this runs (`upsert_login` clears
/// `deletion_requested_at`), the statement waits for that row and looks at its new version, so a profile that has just been
/// restored is not erased (`false`).
async fn erase(
    pool: &PgPool,
    profile_id: i64,
    hidden_until: OffsetDateTime,
) -> Result<bool, sqlx::Error> {
    let erased = sqlx::query!(
        r#"
        DELETE FROM profiles AS p
        WHERE p.id = $1
          AND p.deletion_requested_at <= $2
        "#,
        profile_id,
        hidden_until,
    )
    .execute(pool)
    .await?;
    Ok(erased.rows_affected() == 1)
}

const IDLE: Duration = Duration::from_secs(3600);

/// The worker loop (hourly); never returns.
pub async fn run(pool: PgPool, clock: Clock) {
    loop {
        let now = clock.now();
        match erase_due(&pool, now).await {
            Ok(0) => {}
            Ok(erased) => tracing::info!(erased, "profiles erased"),
            Err(error) => tracing::error!(%error, "erasure failed"),
        }
        match session::delete_expired(&pool, now).await {
            Ok(0) => {}
            Ok(removed) => tracing::info!(removed, "expired sessions removed"),
            Err(error) => tracing::error!(%error, "cannot remove the expired sessions"),
        }
        tokio::time::sleep(IDLE).await;
    }
}
