use std::sync::Arc;

use u8views::clock::Clock;
use u8views::db::pool::{self, PoolProfile};
use u8views::env::{self, DATABASE_URL, IS_DEVELOPMENT, LISTEN_ADDR};
use u8views::erasure;
use u8views::github::{
    DevGithubClient, GithubClient, HttpGithubClient, HttpReadmeSource, ReadmeSource, Unconfigured,
};
use u8views::readme;
use u8views::shutdown;
use u8views::web::{self, AppState};

#[tokio::main]
async fn main() {
    env::ensure_safe_secrets();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    if let Err(error) = run().await {
        tracing::error!(%error, "cannot start");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let signals = shutdown::signals()?;
    let (trigger, shutdown) = shutdown::channel();
    tokio::spawn(async move {
        let signal = signals.await;
        tracing::info!(signal, "shutting down");
        trigger.start();
        // the second signal does not have to wait
        if let Ok(again) = shutdown::signals() {
            again.await;
            std::process::exit(1);
        }
    });

    // The schema is migrated by a separate step before the service starts (`just migrate-up`), never by the service:
    // it connects with a role that cannot change the schema.
    let pool = pool::connect(&DATABASE_URL, PoolProfile::WEB, !*IS_DEVELOPMENT).await?;

    // The sign-in emulation (development only) wins over a configured OAuth app: it is an explicit choice of the owner.
    let environment = std::env::var("ENVIRONMENT").ok();
    let github: Arc<dyn GithubClient> = match (
        env::dev_github_user(environment.as_deref(), |name| std::env::var(name).ok()),
        env::github_credentials(|name| std::env::var(name).ok()),
    ) {
        (Some((login, id)), _) => {
            tracing::warn!(%login, %id, "DEV_GITHUB_USER: sign-in is emulated, GitHub is not asked");
            Arc::new(DevGithubClient::new(login, id))
        }
        (None, Some((client_id, client_secret))) => {
            Arc::new(HttpGithubClient::new(client_id, client_secret)?)
        }
        (None, None) => {
            tracing::warn!("GITHUB_CLIENT_ID / GITHUB_CLIENT_SECRET not set: sign-in is disabled");
            Arc::new(Unconfigured)
        }
    };
    let admin_github_ids = env::admin_github_ids(|name| std::env::var(name).ok());
    if admin_github_ids.is_empty() && !*IS_DEVELOPMENT {
        tracing::warn!("ADMIN_GITHUB_IDS not set: /admin is closed to everyone");
    }

    // looks at the README of every profile to see whether the counter is there (docs/decisions.md, "README checks and the guide")
    let api_token = env::github_api_token(|name| std::env::var(name).ok());
    if api_token.is_none() {
        tracing::warn!(
            "GITHUB_API_TOKEN not set: GitHub answers 60 requests an hour, too few to check the READMEs of all profiles"
        );
    }
    let readme_source: Arc<dyn ReadmeSource> = Arc::new(HttpReadmeSource::new(api_token)?);
    // erases the profiles hidden for 30 days (docs/decisions.md, "Deleting a profile")
    tokio::spawn(erasure::run(pool.clone(), Clock::system()));
    tokio::spawn(readme::run(
        pool.clone(),
        Clock::system(),
        readme_source.clone(),
        readme::markers(env::site_host()),
    ));

    // the first visit of /stats would compute the numbers itself (seconds on a big table): do it before anyone comes
    let stats_cache = u8views::db::stats::InsightsCache::default();
    {
        let (cache, pool) = (stats_cache.clone(), pool.clone());
        tokio::spawn(async move { cache.warm(&pool, Clock::system().now()).await });
    }

    let state = AppState {
        stats_cache,
        oauth_limit: Default::default(),
        pool,
        clock: Clock::system(),
        github,
        secure_cookies: !*IS_DEVELOPMENT,
        fixtures: *IS_DEVELOPMENT,
        admin_github_ids: admin_github_ids.into(),
        readme_source,
    };
    let listener = tokio::net::TcpListener::bind(*LISTEN_ADDR).await?;
    tracing::info!(addr = %*LISTEN_ADDR, "listening");
    let stopping = shutdown.clone();
    let server = axum::serve(listener, web::router(state))
        .with_graceful_shutdown(async move { stopping.started().await });
    // the workers are cut where they are: each of their writes is complete by itself
    tokio::select! {
        result = server => Ok(result?),
        () = async {
            shutdown.started().await;
            tokio::time::sleep(shutdown::GRACE).await;
        } => {
            tracing::warn!("not everything finished in time");
            Ok(())
        }
    }
}
