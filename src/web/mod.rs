use axum::Router;
use axum::routing::get;
use sqlx::PgPool;

use std::sync::Arc;

use crate::clock::Clock;
use crate::github::{GithubClient, ReadmeSource};

pub mod account;
pub mod admin;
pub mod auth;
pub mod badges;
pub mod content;
pub mod pages;
pub mod sitemap;
pub mod styleguide;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub clock: Clock,
    pub github: Arc<dyn GithubClient>,
    /// `Secure` on the cookies: everywhere but a development laptop on plain HTTP.
    pub secure_cookies: bool,
    /// Serve the demo page `/github/octocat` without a database row (development only): a page to test the design on.
    pub fixtures: bool,
    /// GitHub account ids that may open `/admin` (`ADMIN_GITHUB_IDS`)
    pub admin_github_ids: Arc<[String]>,
    /// reads the profile README: at sign-in and when a user who has still to act comes back (docs/decisions.md, "README checks and the guide")
    pub readme_source: Arc<dyn ReadmeSource>,
    /// the expensive numbers of `/stats`, kept for a few minutes
    pub stats_cache: crate::db::stats::InsightsCache,
    /// how often one client may walk the sign-in routes: each visit to the callback can cost a request to GitHub (`guard`)
    pub oauth_limit: crate::guard::RateLimiter,
}

/// Builds the application router. Kept in the library so tests can call it without a socket.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .merge(badges::router())
        .merge(content::router())
        .merge(account::router())
        .merge(admin::router())
        .merge(auth::router())
        .merge(pages::router())
        .merge(sitemap::router())
        .merge(styleguide::router())
        .fallback(pages::page_not_found)
        .with_state(state)
}

async fn healthz() -> &'static str {
    "ok"
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    #[tokio::test]
    async fn healthz_returns_ok() {
        // a pool that never connects: /healthz does not touch the database
        let pool = PgPoolOptions::new()
            .connect_lazy("postgresql://nobody@127.0.0.1:1/none")
            .unwrap();
        let state = AppState {
            stats_cache: Default::default(),
            oauth_limit: Default::default(),
            pool,
            clock: Clock::system(),
            github: Arc::new(crate::github::Unconfigured),
            secure_cookies: true,
            fixtures: false,
            admin_github_ids: Arc::from([]),
            readme_source: Arc::new(crate::github::NoReadmeSource),
        };
        let response = router(state)
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
    }
}
