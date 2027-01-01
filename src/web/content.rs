//! The pages that explain the service, for people and for search engines: `/guide`, `/badges`, `/faq`, `/privacy`,
//! and the sample badges of `/badges`. The text is in `text.rs`; nothing here needs the database except the
//! sign-in state of the visitor.

use askama::Template;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::badge;
use crate::db::profile::ProfileSummary;
use crate::db::stats;
use crate::db::views::{self, ViewCounts};
use crate::guide::GuideView;
use crate::text;
use crate::web::AppState;
use crate::web::auth::current_profile;
use crate::web::pages::{Example, guide_view, json_ld, page};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/guide", get(guide_page))
        .route("/badges", get(badges_page))
        .route("/api", get(api_page))
        .route("/faq", get(faq_page))
        .route("/privacy", get(privacy_page))
        .route("/badges/examples/{file}", get(example_badge))
}

#[derive(Template)]
#[template(path = "guide_page.html")]
struct GuidePage {
    session: Option<ProfileSummary>,
    referrer: i64,
    example: Example,
    guide: GuideView,
}

async fn guide_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session = current_profile(&state, &headers).await;
    let mut guide = guide_view(&state, session.as_ref()).await;
    guide.collapsed = false;
    guide.full = true;
    page(GuidePage {
        example: Example::of(session.as_ref()),
        session,
        referrer: 0,
        guide,
    })
}

/// One badge of `/badges`: what it is, a picture of it (none for the pixel) and the code to paste.
struct BadgeStyle {
    title: &'static str,
    text: &'static str,
    /// the sample badge: `/badges/examples/{file}`
    example: Option<String>,
    markdown: String,
}

#[derive(Template)]
#[template(path = "badges.html")]
struct BadgesPage {
    session: Option<ProfileSummary>,
    referrer: i64,
    styles: Vec<BadgeStyle>,
}

/// `(title, text, the file of the sample, the file of the real badge)`
const STYLES: [(&str, &str, Option<&str>, &str); 6] = [
    (
        text::BADGE_STYLE_ALL_TITLE,
        text::BADGE_STYLE_ALL_TEXT,
        Some("all.svg"),
        "day-week-month-total-count.svg",
    ),
    (
        text::BADGE_STYLE_DAY_TITLE,
        text::BADGE_STYLE_DAY_TEXT,
        Some("day.svg"),
        "day-count.svg",
    ),
    (
        text::BADGE_STYLE_WEEK_TITLE,
        text::BADGE_STYLE_WEEK_TEXT,
        Some("week.svg"),
        "week-count.svg",
    ),
    (
        text::BADGE_STYLE_MONTH_TITLE,
        text::BADGE_STYLE_MONTH_TEXT,
        Some("month.svg"),
        "month-count.svg",
    ),
    (
        text::BADGE_STYLE_TOTAL_TITLE,
        text::BADGE_STYLE_TOTAL_TEXT,
        Some("total.svg"),
        "total-count.svg",
    ),
    (
        text::BADGE_STYLE_PIXEL_TITLE,
        text::BADGE_STYLE_PIXEL_TEXT,
        None,
        "pixel.svg",
    ),
];

fn badge_styles(example: &Example, signed_in: bool) -> Vec<BadgeStyle> {
    let site = crate::env::site_url();
    STYLES
        .iter()
        .map(|(title, text, sample, file)| BadgeStyle {
            title,
            text,
            // a signed-in visitor sees the real badge of their profile (a browser request is not counted as a view);
            // a guest sees the sample with made-up numbers
            example: sample.map(|sample| match signed_in {
                true => format!(
                    "/api/v1/github/profiles/{}/views/{file}",
                    example.provider_user_id
                ),
                false => format!("/badges/examples/{sample}"),
            }),
            markdown: format!(
                "[![{} {}]({site}/api/v1/github/profiles/{}/views/{file})]({site}/github/{})",
                example.username,
                text::PROFILE_BADGE_ALT,
                example.provider_user_id,
                example.username
            ),
        })
        .collect()
}

async fn badges_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session = current_profile(&state, &headers).await;
    page(BadgesPage {
        styles: badge_styles(&Example::of(session.as_ref()), session.is_some()),
        session,
        referrer: 0,
    })
}

/// The sample badges: the real renderer with made-up numbers, so the page shows what the user will get. No profile, nothing is
/// counted, and the answer may be cached.
async fn example_badge(Path(file): Path<String>) -> Response {
    let counts = ViewCounts {
        hour: 0,
        day: 17,
        week: 328,
        month: 986,
        total: 48_656,
    };
    let body = match file.as_str() {
        "all.svg" => badge::all(counts),
        "day.svg" => badge::day(counts.day),
        "week.svg" => badge::week(counts.week),
        "month.svg" => badge::month(counts.month),
        "total.svg" => badge::total(counts.total),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match body {
        Ok(body) => (
            [
                (CONTENT_TYPE, HeaderValue::from_static("image/svg+xml")),
                (
                    CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=86400"),
                ),
            ],
            body,
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot render a sample badge");
            (StatusCode::INTERNAL_SERVER_ERROR, text::ERROR_BADGE).into_response()
        }
    }
}

#[derive(Template)]
#[template(path = "faq.html")]
struct FaqPage {
    session: Option<ProfileSummary>,
    referrer: i64,
    faq: &'static [text::FaqItem],
    json_ld: String,
}

fn faq_json_ld() -> String {
    json_ld(&serde_json::json!({
        "@context": "https://schema.org",
        "@type": "FAQPage",
        "mainEntity": text::FAQ.iter().map(|item| serde_json::json!({
            "@type": "Question",
            "name": item.question,
            "acceptedAnswer": { "@type": "Answer", "text": item.answer },
        })).collect::<Vec<_>>(),
    }))
}

async fn faq_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    page(FaqPage {
        session: current_profile(&state, &headers).await,
        referrer: 0,
        faq: text::FAQ,
        json_ld: faq_json_ld(),
    })
}

#[derive(Template)]
#[template(path = "privacy.html")]
struct PrivacyPage {
    session: Option<ProfileSummary>,
    referrer: i64,
    privacy: &'static [(&'static str, &'static [&'static str])],
}

async fn privacy_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    page(PrivacyPage {
        session: current_profile(&state, &headers).await,
        referrer: 0,
        privacy: text::PRIVACY,
    })
}

/// One endpoint of `/api`: what it returns, the request to try and an example of the answer. `locked`: the request holds the
/// profile ID of the visitor, so a visitor who has not signed in gets a blurred placeholder instead (as on `/badges`).
struct ApiEndpoint {
    title: &'static str,
    text: &'static str,
    request: String,
    locked: bool,
    response: Option<String>,
}

#[derive(Template)]
#[template(path = "api.html")]
struct ApiPage {
    session: Option<ProfileSummary>,
    referrer: i64,
    endpoints: Vec<ApiEndpoint>,
}

/// How many points of a series the page shows: the series has hundreds of them.
const API_SERIES_SHOWN: usize = 3;

/// A series as the API sends it, cut after the first few points (`, …` marks the cut).
fn series_example(series: &[views::TimeCount]) -> String {
    let points: Vec<String> = series
        .iter()
        .take(API_SERIES_SHOWN)
        .map(|p| format!("{{\"time\": {}, \"count\": {}}}", p.time, p.count))
        .collect();
    let cut = if series.len() > API_SERIES_SHOWN {
        ", …"
    } else {
        ""
    };
    format!("[{}{cut}]", points.join(", "))
}

/// The real answers of the three endpoints of the signed-in user, in the order of the page. A failure falls back to the samples.
async fn own_responses(state: &AppState, me: &ProfileSummary) -> Option<[String; 3]> {
    let now = state.clock.now();
    let counts = views::counts(&state.pool, me.id, now).await;
    let hourly = views::hourly_series(&state.pool, me.id, now).await;
    let referrals = stats::referrals_per_day(&state.pool, me.id, now).await;
    match (counts, hourly, referrals) {
        (Ok(Some(c)), Ok(hourly), Ok(referrals)) => Some([
            format!(
                "{{\"day_count\": {}, \"week_count\": {}, \"month_count\": {}, \"total_count\": {}}}",
                c.day, c.week, c.month, c.total
            ),
            series_example(&hourly),
            series_example(&referrals),
        ]),
        (counts, hourly, referrals) => {
            let error = counts.err().or(hourly.err()).or(referrals.err());
            tracing::error!(?error, "cannot read the data for the API examples");
            None
        }
    }
}

fn api_endpoints(example: &Example, signed_in: bool, own: Option<[String; 3]>) -> Vec<ApiEndpoint> {
    let base = format!(
        "{}/api/v1/github/profiles/{}",
        crate::env::site_url(),
        example.provider_user_id
    );
    let [count, hourly, referrals] = match own {
        Some([count, hourly, referrals]) => [count, hourly, referrals],
        None => [
            text::API_COUNT_EXAMPLE.to_owned(),
            text::API_STATS_EXAMPLE.to_owned(),
            text::API_REFERRALS_EXAMPLE.to_owned(),
        ],
    };
    vec![
        ApiEndpoint {
            title: text::API_COUNT_TITLE,
            text: text::API_COUNT_TEXT,
            request: format!("{base}/views/count.json"),
            locked: !signed_in,
            response: Some(count),
        },
        ApiEndpoint {
            title: text::API_STATS_TITLE,
            text: text::API_STATS_TEXT,
            request: format!("{base}/views/stats.json"),
            locked: !signed_in,
            response: Some(hourly),
        },
        ApiEndpoint {
            title: text::API_REFERRALS_TITLE,
            text: text::API_REFERRALS_TEXT,
            request: format!("{base}/referrals/stats.json"),
            locked: !signed_in,
            response: Some(referrals),
        },
        ApiEndpoint {
            title: text::API_USERS_TITLE,
            text: text::API_USERS_TEXT,
            request: format!("{}/api/v1/users/stats.json", crate::env::site_url()),
            locked: false,
            response: None,
        },
    ]
}

async fn api_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session = current_profile(&state, &headers).await;
    let own = match &session {
        Some(me) => own_responses(&state, me).await,
        None => None,
    };
    page(ApiPage {
        endpoints: api_endpoints(&Example::of(session.as_ref()), session.is_some(), own),
        session,
        referrer: 0,
    })
}
