//! Connection pools with limits. Without timeouts one slow query or a transaction that hangs holds a connection until the
//! pool is empty and the site stops answering while `/healthz` stays green.
//!
//! Every process takes the profile of its role (`PoolProfile::WEB`, ...). The database limits travel as start-up options of
//! the connection (`options=-c statement_timeout=...`), so they hold on every pooled connection from its first query, with no
//! extra `SET` round trip and no separate database roles.
//!
//! The values are constants in code (history is git; only a developer changes them). The badge queries take a few
//! milliseconds (docs/adr/0002-view-counters.md), so the ceilings are low: a query that needs seconds is a bug here.

use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

/// Pool size and timeouts of one process. `Duration::ZERO` in a database limit means no limit (as in PostgreSQL).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolProfile {
    pub max_connections: u32,
    /// How long to wait for a free pooled connection before failing (the sqlx default is 30 s).
    pub acquire_timeout: Duration,
    /// The longest query; PostgreSQL cancels it after that (`57014 query_canceled`).
    pub statement_timeout: Duration,
    /// The longest wait for a row or a lock of another transaction (`55P03 lock_not_available`). Concurrent views of one
    /// profile queue on the counters row (`FOR UPDATE`), so this bounds that queue.
    pub lock_timeout: Duration,
    /// A transaction that stays silent is closed together with its connection (`25P03`), so no transaction holds locks
    /// after the code forgot to finish it.
    pub idle_in_transaction_timeout: Duration,
}

const fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

impl PoolProfile {
    /// `mainserver`, requests of people and of GitHub's image proxy. One vCPU and 1 GB of RAM are shared with PostgreSQL
    /// (docs/decisions.md, "Servers"), hence the small pool; nobody waits for a badge longer than a few seconds.
    pub const WEB: Self = Self {
        max_connections: 8,
        acquire_timeout: secs(5),
        statement_timeout: secs(5),
        lock_timeout: secs(3),
        idle_in_transaction_timeout: secs(10),
    };

    /// The limits as start-up options of the connection (milliseconds, `0` is no limit).
    fn apply(self, options: PgConnectOptions) -> PgConnectOptions {
        options.options([
            ("statement_timeout", self.statement_timeout.as_millis()),
            ("lock_timeout", self.lock_timeout.as_millis()),
            (
                "idle_in_transaction_session_timeout",
                self.idle_in_transaction_timeout.as_millis(),
            ),
        ])
    }
}

/// A pool for the URL with the profile of the process. Outside development it checks after connecting that the role is
/// not the owner of the schema (`warn_if_schema_owner`).
pub async fn connect(
    database_url: &str,
    profile: PoolProfile,
    warn_about_owner: bool,
) -> Result<PgPool, sqlx::Error> {
    let pool = connect_with(database_url.parse()?, profile).await?;
    if warn_about_owner {
        warn_if_schema_owner(&pool).await;
    }
    Ok(pool)
}

/// The same with ready connect options (tests take them from the `#[sqlx::test]` pool).
pub async fn connect_with(
    options: PgConnectOptions,
    profile: PoolProfile,
) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(profile.max_connections)
        .acquire_timeout(profile.acquire_timeout)
        .connect_with(profile.apply(options))
        .await
}

/// Services must connect as the DML-only role (`scripts/db/app_role.sql`): the owner of the schema can DROP, TRUNCATE and
/// ALTER, and a compromised application would inherit that. A forgotten `DATABASE_APP_URL` quietly falls back to the owner
/// (so the service does not fail to start); this at least says so in the log.
async fn warn_if_schema_owner(pool: &PgPool) {
    if is_schema_owner(pool).await {
        tracing::warn!(
            "the application connects as the owner of the schema: set DATABASE_APP_URL (role u8views_app, `just db-app-role`)"
        );
    }
}

/// Whether the role of the pool owns (or is a member of the role that owns) the tables; no schema yet or a failure: `false`.
pub(crate) async fn is_schema_owner(pool: &PgPool) -> bool {
    let owner: Result<Option<bool>, _> = sqlx::query_scalar(
        "SELECT PG_HAS_ROLE(CURRENT_USER, c.relowner, 'USAGE') AS is_owner FROM pg_class AS c WHERE c.oid = TO_REGCLASS('public.profiles')",
    )
    .fetch_optional(pool)
    .await;
    matches!(owner, Ok(Some(true)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Row;

    #[sqlx::test]
    async fn limits_reach_every_connection(_: PgPoolOptions, options: PgConnectOptions) {
        let pool = connect_with(options, PoolProfile::WEB).await.unwrap();
        let row = sqlx::query(
            "SELECT CURRENT_SETTING('statement_timeout') AS statement, CURRENT_SETTING('lock_timeout') AS lock, CURRENT_SETTING('idle_in_transaction_session_timeout') AS idle",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.get::<String, _>("statement"), "5s");
        assert_eq!(row.get::<String, _>("lock"), "3s");
        assert_eq!(row.get::<String, _>("idle"), "10s");
    }

    #[sqlx::test]
    async fn the_connecting_role_is_the_owner_in_tests(pool: PgPool) {
        // #[sqlx::test] migrates with the same role it connects with
        assert!(is_schema_owner(&pool).await);
    }

    #[sqlx::test]
    async fn no_schema_is_not_an_owner(_: PgPoolOptions, options: PgConnectOptions) {
        // without the table there is no owner to find
        let pool = connect_with(options, PoolProfile::WEB).await.unwrap();
        sqlx::query("DROP TABLE profiles CASCADE")
            .execute(&pool)
            .await
            .unwrap();
        assert!(!is_schema_owner(&pool).await);
    }
}
