//! What the admin needs to delete a profile on request (docs/decisions.md, "Deleting a profile"): finding it, hidden ones included, and hiding it.

use sqlx::PgPool;
use time::OffsetDateTime;

use crate::db::profile::{hide, storable};

/// The action of a deletion in `admin_actions`.
pub const ACTION_PROFILE_DELETE: &str = "profile_delete";

/// More matches than this are not a search result anybody needs.
const FIND_LIMIT: i64 = 20;

/// A profile as the admin sees it, hidden or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub provider_user_id: String,
    pub username: String,
    pub registered_at: OffsetDateTime,
    pub last_login_at: OffsetDateTime,
    pub deletion_requested_at: Option<OffsetDateTime>,
    pub total_views: i64,
    /// every username this account had that is not the current one, in lower case, the latest first
    pub former_usernames: Vec<String>,
}

/// A line of the search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub id: i64,
    pub provider_user_id: String,
    pub username: String,
    pub hidden: bool,
}

/// The GitHub profiles that `needle` may mean: the username now, a username before (both case-insensitive) or the GitHub user id.
/// Several people can have had the same name, so all of them are returned: whoever has it now (or that id) first.
pub async fn find(pool: &PgPool, needle: &str) -> Result<Vec<Match>, sqlx::Error> {
    if needle.is_empty() || !storable(needle) {
        return Ok(Vec::new());
    }
    let rows = sqlx::query!(
        r#"
        SELECT p.id AS id, p.provider_user_id AS provider_user_id, p.username AS username,
               (p.deletion_requested_at IS NOT NULL) AS "hidden!"
        FROM profiles AS p
        WHERE p.id IN (
            SELECT i.id
            FROM profiles AS i
            WHERE i.provider = 'github' AND i.provider_user_id = $1
            UNION
            SELECT n.id
            FROM profiles AS n
            WHERE n.provider = 'github' AND n.username_lower = LOWER($1)
            UNION
            SELECT h.profile_id
            FROM profile_username_history AS h
            WHERE h.provider = 'github' AND h.username_lower = LOWER($1)
        )
        ORDER BY (p.provider_user_id = $1 OR p.username_lower = LOWER($1)) DESC, p.last_login_at DESC, p.id ASC
        LIMIT $2
        "#,
        needle,
        FIND_LIMIT,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Match {
            id: r.id,
            provider_user_id: r.provider_user_id,
            username: r.username,
            hidden: r.hidden,
        })
        .collect())
}

pub async fn account(pool: &PgPool, profile_id: i64) -> Result<Option<Account>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT p.id AS id, p.provider_user_id AS provider_user_id, p.username AS username, p.created_at AS registered_at,
               p.last_login_at AS last_login_at, p.deletion_requested_at AS deletion_requested_at,
               COALESCE(v.total_views, 0) AS "total_views!",
               ARRAY(
                   SELECT h.username_lower
                   FROM profile_username_history AS h
                   WHERE h.profile_id = p.id AND h.username_lower <> p.username_lower
                   ORDER BY h.last_seen_at DESC
               ) AS "former_usernames!"
        FROM profiles AS p
            LEFT JOIN profile_view_counters AS v ON v.profile_id = p.id
        WHERE p.id = $1
          AND p.provider = 'github'
        "#,
        profile_id,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Account {
        id: r.id,
        provider_user_id: r.provider_user_id,
        username: r.username,
        registered_at: r.registered_at,
        last_login_at: r.last_login_at,
        deletion_requested_at: r.deletion_requested_at,
        total_views: r.total_views,
        former_usernames: r.former_usernames,
    }))
}

/// The admin deletes a profile because its owner asked by email: the same as "Delete profile" (`profile::request_deletion`), plus a
/// line in the journal of the admin, all in one transaction: no deletion without its line. `false` when the profile was hidden
/// already (or is gone): nothing changes and nothing is written.
pub async fn request_deletion(
    pool: &PgPool,
    profile_id: i64,
    admin_provider_user_id: &str,
    now: OffsetDateTime,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !hide(&mut tx, profile_id, now).await? {
        tx.rollback().await?;
        return Ok(false);
    }
    log_action(
        &mut *tx,
        admin_provider_user_id,
        ACTION_PROFILE_DELETE,
        Some(profile_id),
        None,
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Appends to the journal of the admin; inside a transaction when the entry must not be there without the change (or the other way
/// round).
async fn log_action(
    executor: impl sqlx::PgExecutor<'_>,
    admin_provider_user_id: &str,
    action: &str,
    profile_id: Option<i64>,
    detail: Option<&str>,
    now: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO admin_actions (admin_provider_user_id, action, profile_id, detail, created_at)
        VALUES ($1, $2, $3, $4, $5)
        "#,
        admin_provider_user_id,
        action,
        profile_id,
        detail,
        now,
    )
    .execute(executor)
    .await?;
    Ok(())
}
