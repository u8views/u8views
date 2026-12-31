//! Public badge and statistics endpoints. The URLs never change: every one of them is embedded in READMEs.

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, EXPIRES, PRAGMA, USER_AGENT};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Serialize;

use crate::db::views::{self, ViewCounts};
use crate::db::{profile, stats};
use crate::provider::GitProvider;
use crate::web::AppState;
use crate::{badge, text};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/users/stats.json", get(users_stats_json))
        .route(
            "/api/v1/github/profiles/{id}/referrals/stats.json",
            get(referrals_stats_json),
        )
        .route(
            "/api/v1/github/profiles/{id}/views/count.json",
            get(count_json),
        )
        .route(
            "/api/v1/github/profiles/{id}/views/stats.json",
            get(stats_json),
        )
        .route(
            "/api/v1/github/profiles/{id}/views/day-week-month-total-count.svg",
            get(all_badge),
        )
        .route("/api/v1/github/profiles/{id}/views/pixel.svg", get(pixel))
        .route(
            "/api/v1/github/profiles/{id}/views/day-count.svg",
            get(day_badge),
        )
        .route(
            "/api/v1/github/profiles/{id}/views/week-count.svg",
            get(week_badge),
        )
        .route(
            "/api/v1/github/profiles/{id}/views/month-count.svg",
            get(month_badge),
        )
        .route(
            "/api/v1/github/profiles/{id}/views/total-count.svg",
            get(total_badge),
        )
}

const PROVIDER: GitProvider = GitProvider::Github;

/// GitHub fetches README images through its Camo proxy, so a request from Camo is a real view of the README. Any other
/// client (a browser, a crawler, `curl`) only reads. Per-provider policy: docs/decisions.md, "Counting views".
const CAMO_USER_AGENT_PREFIX: &str = "github-camo";

fn counts_as_view(headers: &HeaderMap) -> bool {
    headers
        .get(USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|agent| agent.starts_with(CAMO_USER_AGENT_PREFIX))
}

/// What can go wrong in a handler. The two kinds of endpoint report it differently: `IntoResponse for ApiError` (JSON)
/// and `SvgError`.
#[derive(Debug)]
enum ApiError {
    ProfileNotFound,
    Database(sqlx::Error),
    Badge(askama::Error),
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<askama::Error> for ApiError {
    fn from(error: askama::Error) -> Self {
        Self::Badge(error)
    }
}

impl ApiError {
    fn log(&self) {
        match self {
            Self::ProfileNotFound => {}
            Self::Database(error) => tracing::error!(%error, "database error"),
            Self::Badge(error) => tracing::error!(%error, "cannot render badge"),
        }
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error_message: &'static str,
}

/// `.json` endpoints: a JSON body and the status that says what happened.
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        self.log();
        let (status, message) = match self {
            Self::ProfileNotFound => (StatusCode::NOT_FOUND, text::ERROR_PROFILE_NOT_FOUND),
            Self::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, text::ERROR_DATABASE),
            Self::Badge(_) => (StatusCode::INTERNAL_SERVER_ERROR, text::ERROR_BADGE),
        };
        (
            status,
            Json(ErrorBody {
                error_message: message,
            }),
        )
            .into_response()
    }
}

/// `.svg` endpoints: the error is itself a badge, so whoever embedded a wrong ID sees "profile not found" in the README
/// instead of a broken image (an `<img>` cannot show a JSON body).
///
/// An unknown profile is answered with **200**: GitHub's image proxy (Camo) serves only 2xx responses and replaces any
/// other status with its own "not found", which would hide the message. Nothing is counted for it, and the answer is
/// uncacheable like every badge. A database failure stays a **500** (the badge is still in the body for a browser): that
/// is a fault of ours, and proxies should treat it as one.
struct SvgError(ApiError);

impl<E> From<E> for SvgError
where
    ApiError: From<E>,
{
    fn from(error: E) -> Self {
        Self(ApiError::from(error))
    }
}

impl IntoResponse for SvgError {
    fn into_response(self) -> Response {
        self.0.log();
        let (status, message) = match self.0 {
            ApiError::ProfileNotFound => (StatusCode::OK, text::BADGE_ERROR_PROFILE_NOT_FOUND),
            ApiError::Database(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                text::BADGE_ERROR_UNAVAILABLE,
            ),
            // the template itself failed: there is no badge to show
            ApiError::Badge(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, text::ERROR_BADGE).into_response();
            }
        };
        match badge::error(message) {
            Ok(body) => (status, svg_headers(), body).into_response(),
            Err(error) => {
                tracing::error!(%error, "cannot render the error badge");
                (StatusCode::INTERNAL_SERVER_ERROR, text::ERROR_BADGE).into_response()
            }
        }
    }
}

async fn profile_id(state: &AppState, provider_user_id: &str) -> Result<i64, ApiError> {
    profile::find_visible_id(&state.pool, PROVIDER, provider_user_id)
        .await?
        .ok_or(ApiError::ProfileNotFound)
}

/// The counters for a badge request; a view is counted first when the client is a counted one.
async fn counts(
    state: &AppState,
    headers: &HeaderMap,
    provider_user_id: &str,
) -> Result<ViewCounts, ApiError> {
    let now = state.clock.now();
    // an unknown or hidden profile fails here, before anything is written
    let id = profile_id(state, provider_user_id).await?;
    let counts = if counts_as_view(headers) {
        views::record(&state.pool, id, now).await?
    } else {
        views::counts(&state.pool, id, now).await?
    };
    counts.ok_or(ApiError::ProfileNotFound)
}

/// Badges must reach the reader fresh, and must not be cached by GitHub's proxy, or views would not be counted.
fn svg_headers() -> [(HeaderName, HeaderValue); 4] {
    [
        (CONTENT_TYPE, HeaderValue::from_static("image/svg+xml")),
        (
            CACHE_CONTROL,
            HeaderValue::from_static("no-cache, no-store, must-revalidate"),
        ),
        (PRAGMA, HeaderValue::from_static("no-cache")),
        (EXPIRES, HeaderValue::from_static("0")),
    ]
}

fn svg(body: String) -> Response {
    (svg_headers(), body).into_response()
}

#[derive(Serialize)]
struct CountJson {
    day_count: i64,
    week_count: i64,
    month_count: i64,
    total_count: i64,
}

async fn count_json(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<CountJson>, ApiError> {
    let c = counts(&state, &headers, &id).await?;
    Ok(Json(CountJson {
        day_count: c.day,
        week_count: c.week,
        month_count: c.month,
        total_count: c.total,
    }))
}

async fn stats_json(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<views::TimeCount>>, ApiError> {
    let profile = profile_id(&state, &id).await?;
    let series = views::hourly_series(&state.pool, profile, state.clock.now()).await?;
    Ok(Json(series))
}

async fn users_stats_json(
    State(state): State<AppState>,
) -> Result<Json<Vec<views::TimeCount>>, ApiError> {
    // the same kept numbers as the statistics page (at most ten minutes old), not a scan of `profiles` per request
    let insights = state
        .stats_cache
        .get(&state.pool, state.clock.now())
        .await?;
    Ok(Json(insights.registrations.clone()))
}

async fn referrals_stats_json(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<views::TimeCount>>, ApiError> {
    let profile = profile_id(&state, &id).await?;
    Ok(Json(
        stats::referrals_per_day(&state.pool, profile, state.clock.now()).await?,
    ))
}

async fn all_badge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, SvgError> {
    let c = counts(&state, &headers, &id).await?;
    if c.hour > badge::HOUR_VIEWS_PIXEL_LIMIT {
        return Ok(svg(badge::pixel()?));
    }
    Ok(svg(badge::all(c)?))
}

async fn total_badge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, SvgError> {
    let c = counts(&state, &headers, &id).await?;
    if c.hour > badge::HOUR_VIEWS_PIXEL_LIMIT {
        return Ok(svg(badge::pixel()?));
    }
    Ok(svg(badge::total(c.total)?))
}

async fn day_badge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, SvgError> {
    let c = counts(&state, &headers, &id).await?;
    Ok(svg(badge::day(c.day)?))
}

async fn week_badge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, SvgError> {
    let c = counts(&state, &headers, &id).await?;
    Ok(svg(badge::week(c.week)?))
}

async fn month_badge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, SvgError> {
    let c = counts(&state, &headers, &id).await?;
    Ok(svg(badge::month(c.month)?))
}

/// An invisible image: counts the view (for a counted client) and shows nothing, for READMEs that want the count only.
async fn pixel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, SvgError> {
    let profile_id = profile_id(&state, &id).await?;
    if counts_as_view(&headers) {
        views::record(&state.pool, profile_id, state.clock.now())
            .await?
            .ok_or(ApiError::ProfileNotFound)?;
    }
    Ok(svg(badge::pixel()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_camo_counts() {
        let with_agent = |agent: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(USER_AGENT, HeaderValue::from_str(agent).unwrap());
            headers
        };
        assert!(counts_as_view(&with_agent("github-camo (3f2a9c1b)")));
        assert!(!counts_as_view(&with_agent("Mozilla/5.0")));
        assert!(!counts_as_view(&with_agent("curl github-camo")));
        assert!(!counts_as_view(&HeaderMap::new()));
    }
}
