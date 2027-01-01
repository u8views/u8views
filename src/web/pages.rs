//! The HTML pages: `/`, `/github/{username}` and `/stats`, plus the files of `static/` (stylesheet, theme scripts, icons, fonts; built from `frontend/`). No inline styles or
//! scripts: the CSP below allows only the site's own scripts, stylesheet, images and fonts.

use std::collections::HashMap;
use std::sync::LazyLock;

use askama::Template;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderName;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use sha2::{Digest, Sha256};

use crate::chart;
use crate::db::profile::{self, ProfileSummary};
use crate::db::readme_check;
use crate::db::views::TimeCount;
use crate::db::{stats, views};
use crate::guide::{self, GuideView, Stage};
use crate::provider::GitProvider;
use crate::text;
use crate::web::AppState;
use crate::web::auth::current_profile;
use time::OffsetDateTime;

/// A file of `static/` (built from `frontend/` by `just fe-sync`) compiled into the binary.
struct Asset {
    /// the URL: `/static/<file>` for the page assets, a root path for the icons that browsers look for there
    url: &'static str,
    path: &'static str,
    content_type: &'static str,
    max_age: u32,
    body: &'static [u8],
}

macro_rules! asset {
    ($path:literal, $content_type:expr, $max_age:expr) => {
        Asset {
            url: concat!("/static/", $path),
            path: $path,
            content_type: $content_type,
            max_age: $max_age,
            body: include_bytes!(concat!("../../static/", $path)),
        }
    };
}

const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const SVG: &str = "image/svg+xml";
const WOFF2: &str = "font/woff2";

/// An icon served from the root (`/favicon.ico`, ...); the files live in `static/favicon/`.
macro_rules! root_asset {
    ($name:literal, $content_type:expr) => {
        Asset {
            url: concat!("/", $name),
            path: concat!("favicon/", $name),
            content_type: $content_type,
            max_age: 86400,
            body: include_bytes!(concat!("../../static/favicon/", $name)),
        }
    };
}

/// A text file served from the root (`/robots.txt`, `/humans.txt`); the files live in `static/seo/`.
macro_rules! seo_asset {
    ($name:literal) => {
        Asset {
            url: concat!("/", $name),
            path: concat!("seo/", $name),
            content_type: "text/plain; charset=utf-8",
            max_age: 3600,
            body: include_bytes!(concat!("../../static/seo/", $name)),
        }
    };
}

const ICO: &str = "image/x-icon";
const PNG: &str = "image/png";
const MANIFEST: &str = "application/manifest+json";

const ROOT_ASSETS: &[Asset] = &[
    root_asset!("favicon.ico", ICO),
    root_asset!("favicon-16x16.png", PNG),
    root_asset!("favicon-32x32.png", PNG),
    root_asset!("favicon-96x96.png", PNG),
    root_asset!("apple-icon-180x180.png", PNG),
    root_asset!("android-icon-144x144.png", PNG),
    root_asset!("android-icon-192x192.png", PNG),
    root_asset!("manifest.json", MANIFEST),
    seo_asset!("robots.txt"),
    seo_asset!("humans.txt"),
];

/// CSS, JS and images are referenced with a content hash (`/static/style.css?v=<hash>`, see `asset_url`), so a changed file is a new
/// URL and an unchanged one can be cached for a year. Fonts are not versioned (they are referenced from the CSS): a day.
const VERSIONED_MAX_AGE: u32 = 31_536_000;

const ASSETS: &[Asset] = &[
    asset!("style.css", CSS, VERSIONED_MAX_AGE),
    asset!("theme-init.js", JS, VERSIONED_MAX_AGE),
    asset!("theme.js", JS, VERSIONED_MAX_AGE),
    asset!("guide.js", JS, VERSIONED_MAX_AGE),
    asset!("img/icons/chevron-down.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/icons/arrow-external.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/icons/check.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/partners/come-back-alive.png", PNG, VERSIONED_MAX_AGE),
    asset!("img/icons/copy.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/icons/check-circle.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/edit.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/preview.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/ukraine/flag.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/icons/github-white.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/icons/github.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/icons/log-out.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/brand/logo-wordmark.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/ukraine/map.png", PNG, VERSIONED_MAX_AGE),
    asset!("img/partners/nbu.png", PNG, VERSIONED_MAX_AGE),
    asset!("img/og-image.png", PNG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/tab-book.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/tab-packages.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/tab-project.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/tab-repo.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/tab-star.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/gh-mock/code.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/brand/logo-mark.svg", SVG, VERSIONED_MAX_AGE),
    asset!("img/avatar-placeholder.svg", SVG, VERSIONED_MAX_AGE),
    asset!("fonts/inter-latin-wght-normal.woff2", WOFF2, 86400),
    asset!("fonts/inter-cyrillic-wght-normal.woff2", WOFF2, 86400),
];
const X_ROBOTS_TAG: HeaderName = HeaderName::from_static("x-robots-tag");
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' https://avatars.githubusercontent.com; font-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

pub fn router() -> Router<AppState> {
    let mut router = Router::new()
        .route("/", get(index))
        .route("/github/{username}", get(profile_page))
        .route("/stats", get(stats_page))
        .route("/static/{*path}", get(static_file));
    for asset in ROOT_ASSETS {
        router = router.route(asset.url, get(move || async move { serve(asset) }));
    }
    router
}

/// The profile the guide (and its copyable code) is written for: the signed-in user, otherwise a sample account.
pub(crate) struct Example {
    pub(crate) username: String,
    pub(crate) provider_user_id: String,
}

impl Example {
    pub(crate) fn of(session: Option<&ProfileSummary>) -> Self {
        match session {
            Some(me) => Self {
                username: me.username.clone(),
                provider_user_id: me.provider_user_id.clone(),
            },
            None => Self {
                username: text::EXAMPLE_USERNAME.to_owned(),
                provider_user_id: text::EXAMPLE_PROVIDER_USER_ID.to_owned(),
            },
        }
    }
}

struct HistoryRow {
    username: String,
    provider_user_id: String,
    day: i64,
    week: i64,
    month: i64,
    created_at: String,
}

/// `15:04, Jan  2 2006` (UTC).
fn history_time(time: OffsetDateTime) -> String {
    let time = time.to_offset(time::UtcOffset::UTC);
    format!(
        "{:02}:{:02}, {} {:>2} {}",
        time.hour(),
        time.minute(),
        text::MONTHS_SHORT[time.month() as usize - 1],
        time.day(),
        time.year()
    )
}

/// The body of a `<script type="application/ld+json">` block. It is data, not code (the CSP does not run it), but a `<` in a
/// string must not end the block early, so it is escaped.
pub(crate) fn json_ld(value: &serde_json::Value) -> String {
    value.to_string().replace('<', "\\u003c")
}

fn web_application_json_ld() -> String {
    json_ld(&serde_json::json!({
        "@context": "https://schema.org",
        "@type": "WebApplication",
        "name": text::SITE_NAME,
        "url": format!("{}/", crate::env::site_url()),
        "description": text::INDEX_DESCRIPTION,
        "applicationCategory": "DeveloperApplication",
        "operatingSystem": "Any",
        "isAccessibleForFree": true,
        "offers": { "@type": "Offer", "price": "0", "priceCurrency": "USD" },
        "image": format!("{}{}", crate::env::site_url(), asset_url("img/og-image.png")),
    }))
}

#[derive(Template)]
#[template(path = "index.html")]
struct IndexPage {
    session: Option<ProfileSummary>,
    /// the profile whose page the visitor is on: `/login/github?referrer=` (0: none)
    referrer: i64,
    example: Example,
    guide: GuideView,
    history: Vec<HistoryRow>,
    /// sample charts (made-up numbers), drawn by the same code as the real ones
    example_views_chart: String,
    /// the first questions of the FAQ
    faq: &'static [text::FaqItem],
    json_ld: String,
}

#[derive(Template)]
#[template(path = "profile.html")]
struct ProfilePage {
    session: Option<ProfileSummary>,
    referrer: i64,
    example: Example,
    guide: GuideView,
    profile: ProfileSummary,
    counts: Counts,
    is_owner: bool,
    /// the views chart and the referral chart (hidden only from an owner without views)
    show_charts: bool,
    /// the sign-ups chart: always for the owner, for others only when somebody signed up through the page
    show_referrals: bool,
    views_chart: String,
    views_rows: Vec<chart::Row>,
    referral_chart: String,
    referral_rows: Vec<chart::Row>,
    embed_markdown: String,
    embed_html: String,
    /// the `description` of the page; a profile nobody has viewed is `noindex` (`indexable`), as it is not in the sitemap
    description: String,
    indexable: bool,
}

#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFoundPage {
    session: Option<ProfileSummary>,
    referrer: i64,
}

/// A profile that does not exist: a page with a way on, not a bare line. Search engines are told to forget the address.
async fn profile_not_found(state: &AppState, headers: &HeaderMap) -> Response {
    let mut response = page(NotFoundPage {
        session: current_profile(state, headers).await,
        referrer: 0,
    });
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

#[derive(Template)]
#[template(path = "notice.html")]
struct NoticePage {
    session: Option<ProfileSummary>,
    referrer: i64,
    notice: &'static text::Notice,
}

/// Any address that no route answers (the fallback of the router): a page with a way on. The API keeps its bare 404, its
/// clients are programs.
pub(crate) async fn page_not_found(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if uri.path().starts_with("/api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let session = current_profile(&state, &headers).await;
    notice(StatusCode::NOT_FOUND, &text::NOTICE_PAGE_NOT_FOUND, session)
}

/// A failed login or deletion as a page with a way on, not a bare line. `session` is for the header only.
pub(crate) fn notice(
    status: StatusCode,
    notice: &'static text::Notice,
    session: Option<ProfileSummary>,
) -> Response {
    let mut response = page(NoticePage {
        session,
        referrer: 0,
        notice,
    });
    // a page that could not be rendered is a 500 already
    if response.status().is_success() {
        *response.status_mut() = status;
    }
    response
}

/// The four numbers of the badge.
#[derive(Clone, Copy, Default)]
struct Counts {
    day: i64,
    week: i64,
    month: i64,
    total: i64,
}

#[derive(Template)]
#[template(path = "stats.html")]
struct StatsPage {
    session: Option<ProfileSummary>,
    referrer: i64,
    totals: stats::Totals,
    /// "12 (30%)": how many came through a friend and what share of all profiles that is
    friends: String,
    insights: std::sync::Arc<stats::Insights>,
    chart: String,
    registration_rows: Vec<chart::Row>,
    profiles_chart: String,
    profiles_rows: Vec<chart::Row>,
    /// it has no table of its own: `months` is next to it
    months_chart: String,
    heatmap: String,
    heatmap_rows: Vec<chart::HourRow>,
    months: Vec<MonthRow>,
    since: String,
    table_total: String,
    table_indexes: String,
    table_rows: String,
    table_per_profile: String,
    database: String,
}

/// One row of the table of months, already formatted.
struct MonthRow {
    month: String,
    views: i64,
    active_profiles: i64,
    per_profile: i64,
    new_profiles: i64,
}

/// How many months the table shows (the chart shows all).
const MONTH_ROWS: usize = 24;

fn month_label(time: i64) -> String {
    match OffsetDateTime::from_unix_timestamp(time) {
        Ok(date) => format!(
            "{} {}",
            text::MONTHS_SHORT[date.month() as usize - 1],
            date.year()
        ),
        Err(_) => String::new(),
    }
}

/// `12 (30%)`; just the count when there is no whole to take a share of.
fn with_share(part: i64, whole: i64) -> String {
    match whole {
        0 => part.to_string(),
        _ => format!("{part} ({}%)", (part * 100 + whole / 2) / whole),
    }
}

fn badge_path(provider_user_id: &str) -> String {
    format!("/api/v1/github/profiles/{provider_user_id}/views/day-week-month-total-count.svg")
}

pub(crate) fn page(template: impl Template) -> Response {
    match template.render() {
        Ok(body) => {
            let mut response = Html(body).into_response();
            response
                .headers_mut()
                .insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
            response
        }
        Err(error) => {
            tracing::error!(%error, "cannot render a page");
            (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response()
        }
    }
}

/// The guide of a signed-in user follows what the README check knows. A user who still has to act (no repository, no badge,
/// a removed badge) may have acted since the last look, so the README is read again when they come back (at most once a minute).
pub(crate) async fn guide_view(state: &AppState, session: Option<&ProfileSummary>) -> GuideView {
    let Some(me) = session else {
        return guide::view(Stage::SignedOut, "", None);
    };
    let read = || async {
        readme_check::status(&state.pool, me.id)
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "cannot read the README check");
                None
            })
    };
    let mut facts = read().await;
    if let Some(known) = &facts
        && guide::needs_refresh(known, state.clock.now())
    {
        let looked = crate::readme::check_profile(
            &state.pool,
            &state.clock,
            state.readme_source.as_ref(),
            &crate::readme::markers(crate::env::site_host()),
            me.id,
            &me.username,
            known.counter,
        )
        .await;
        match looked {
            Ok(true) => facts = read().await,
            Ok(false) => {}
            Err(error) => tracing::error!(%error, "cannot store the README check"),
        }
    }
    let stage = match &facts {
        Some(facts) => guide::stage(Some(facts)),
        None => Stage::Checking,
    };
    let place = facts.as_ref().and_then(|facts| facts.place.as_ref());
    guide::view(stage, &me.username, place)
}

const HISTORY_LIMIT: i64 = 32;

/// Made-up daily numbers for the sample charts of the home page: one point per day of the last month, `base` plus a repeating
/// wave of `spread` values. No randomness, so the page stays the same between requests (and cacheable).
fn example_series(now: OffsetDateTime, base: i64, spread: i64) -> Vec<TimeCount> {
    let last = crate::windows::start_of_day(now).unix_timestamp();
    (0..31)
        .map(|day| TimeCount {
            time: last - (30 - day) * 86_400,
            count: base + (day * 7 + day * day) % spread.max(1),
        })
        .collect()
}

async fn index(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session = current_profile(&state, &headers).await;
    let now = state.clock.now();
    // a failure of the history must not take the main page down: it is shown empty
    let recent = profile::recent_with_views(&state.pool, GitProvider::Github, HISTORY_LIMIT, now)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "cannot read the registration history");
            Vec::new()
        });
    let history = recent
        .into_iter()
        .map(|item| HistoryRow {
            created_at: history_time(item.created_at),
            username: item.profile.username,
            provider_user_id: item.profile.provider_user_id,
            day: item.counts.day,
            week: item.counts.week,
            month: item.counts.month,
        })
        .collect();
    let guide = guide_view(&state, session.as_ref()).await;
    page(IndexPage {
        example: Example::of(session.as_ref()),
        session,
        referrer: 0,
        guide,
        history,
        faq: &text::FAQ[..3],
        json_ld: web_application_json_ld(),
        example_views_chart: chart::area_chart(
            &example_series(now, 40, 23),
            text::PROFILE_VIEWS_CHART_TITLE,
        ),
    })
}

/// The demo profile of `/github/octocat` (development): the page with empty data, to test the design.
fn fixture_profile(state: &AppState, username: &str) -> Option<ProfileSummary> {
    (state.fixtures && username.eq_ignore_ascii_case(text::EXAMPLE_USERNAME)).then(|| {
        ProfileSummary {
            id: 0,
            provider_user_id: text::EXAMPLE_PROVIDER_USER_ID.to_owned(),
            username: text::EXAMPLE_USERNAME.to_owned(),
            csrf: String::new(),
        }
    })
}

async fn profile_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(username): Path<String>,
) -> Response {
    let found = match profile::find_by_username(&state.pool, GitProvider::Github, &username).await {
        Ok(found) => found,
        Err(error) => {
            tracing::error!(%error, "cannot read the profile");
            return (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response();
        }
    };
    let Some(profile) = found.or_else(|| fixture_profile(&state, &username)) else {
        // a renamed account: send the visitor to the current name
        return match profile::find_by_former_username(&state.pool, GitProvider::Github, &username)
            .await
        {
            Ok(Some(current)) => {
                // the name moved for good: search engines should carry the old address over to the new one. But a browser keeps
                // a 301 for as long as it likes, and names come back: after a rename and a rename back the two kept answers
                // would send it in circles, and a name taken by somebody else would still lead to the old owner. So: ask again
                let mut response = StatusCode::MOVED_PERMANENTLY.into_response();
                response
                    .headers_mut()
                    .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
                if let Ok(location) =
                    HeaderValue::from_str(&format!("/github/{}", current.username))
                {
                    response.headers_mut().insert(LOCATION, location);
                }
                response
            }
            Ok(None) => profile_not_found(&state, &headers).await,
            Err(error) => {
                tracing::error!(%error, "cannot read the username history");
                (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response()
            }
        };
    };

    let session = current_profile(&state, &headers).await;
    let now = state.clock.now();
    let is_owner = session.as_ref().is_some_and(|me| me.id == profile.id);
    let loaded = async {
        // the fixture has no row and no data
        if profile.id == 0 {
            return Ok::<_, sqlx::Error>((None, Vec::new(), Vec::new()));
        }
        // the page warms the cache of the windows, as the history of the home page does
        let counts = views::counts_warming_cache(&state.pool, profile.id, now).await?;
        let hours = views::hourly_series_of_whole_days(&state.pool, profile.id, now).await?;
        let referrals = stats::referrals_per_day(&state.pool, profile.id, now).await?;
        Ok((counts, hours, referrals))
    }
    .await;
    let (counts, hours, referrals) = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            tracing::error!(%error, "cannot read the statistics");
            return (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response();
        }
    };
    let counts = counts.map_or_else(Counts::default, |c| Counts {
        day: c.day,
        week: c.week,
        month: c.month,
        total: c.total,
    });
    // the charts are hidden only on the owner's own page while it has no views yet
    let show_charts = counts.total > 0 || !is_owner;
    let show_referrals = show_charts && (is_owner || referrals.iter().any(|day| day.count > 0));

    // the guide state follows the signed-in user, not the page owner
    let image = format!(
        "{}{}",
        crate::env::site_url(),
        badge_path(&profile.provider_user_id)
    );
    let link = format!("{}/github/{}", crate::env::site_url(), profile.username);
    let alt = format!("{} {}", profile.username, text::PROFILE_BADGE_ALT);
    let guide = guide_view(&state, session.as_ref()).await;
    let days = chart::sum_per_day(&hours);
    let indexable = counts.total > 0;
    let description = if indexable {
        text::PROFILE_DESCRIPTION
            .replace("{total}", &counts.total.to_string())
            .replace("{month}", &counts.month.to_string())
    } else {
        text::PROFILE_DESCRIPTION_EMPTY.to_owned()
    }
    .replace("{username}", &profile.username);
    let mut response = page(ProfilePage {
        example: Example::of(session.as_ref()),
        session,
        referrer: profile.id,
        guide,
        counts,
        is_owner,
        show_charts,
        show_referrals,
        views_chart: chart::area_chart(&days, text::PROFILE_VIEWS_CHART_TITLE),
        views_rows: chart::day_rows(&days),
        referral_chart: chart::bar_chart(&referrals, text::PROFILE_REFERRAL_CHART_TITLE),
        referral_rows: chart::day_rows(&referrals),
        embed_markdown: format!("[![{alt}]({image})]({link})"),
        embed_html: format!("<a href=\"{link}\"><img src=\"{image}\" alt=\"{alt}\"></a>"),
        description,
        indexable,
        profile,
    });
    if !indexable {
        response
            .headers_mut()
            .insert(X_ROBOTS_TAG, HeaderValue::from_static("noindex"));
    }
    response
}

async fn stats_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let now = state.clock.now();
    let insights = match state.stats_cache.get(&state.pool, now).await {
        Ok(insights) => insights,
        Err(error) => {
            tracing::error!(%error, "cannot read the statistics");
            return (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response();
        }
    };
    let (points, totals) = (&insights.registrations, insights.totals);
    let session = current_profile(&state, &headers).await;

    let views_by_month: Vec<TimeCount> = insights
        .months
        .iter()
        .map(|m| TimeCount {
            time: m.month,
            count: m.chart_views,
        })
        .collect();
    let months: Vec<MonthRow> = insights
        .months
        .iter()
        .zip(&insights.signups_per_month)
        .rev()
        .take(MONTH_ROWS)
        .map(|(m, signups)| MonthRow {
            month: month_label(m.month),
            views: m.views,
            active_profiles: m.active_profiles,
            per_profile: m.per_profile(),
            new_profiles: signups.count,
        })
        .collect();
    let database = insights.database;
    let per_profile = match totals.profiles {
        0 => 0,
        profiles => database.views_table_total / profiles,
    };
    page(StatsPage {
        session,
        referrer: 0,
        friends: with_share(totals.joined_through_a_friend, totals.profiles),
        chart: chart::area_chart(points, text::STATS_CHART_TITLE),
        registration_rows: chart::day_rows(points),
        profiles_chart: chart::month_area_chart(
            &insights.profiles_per_month,
            text::STATS_CHART_PROFILES_TITLE,
        ),
        profiles_rows: chart::month_rows(&insights.profiles_per_month),
        months_chart: chart::month_bar_chart(&views_by_month, text::STATS_MONTHS_CHART_TITLE),
        heatmap: chart::heatmap(
            &insights.heatmap,
            text::STATS_HEATMAP_TITLE,
            &text::WEEKDAYS_SHORT,
            text::STATS_HEATMAP_UNIT,
        ),
        heatmap_rows: chart::hour_rows(&insights.heatmap),
        months,
        since: insights
            .since
            .and_then(|since| OffsetDateTime::from_unix_timestamp(since).ok())
            .map(|since| {
                format!(
                    "{} {}",
                    text::MONTHS_SHORT[since.month() as usize - 1],
                    since.year()
                )
            })
            .unwrap_or_default(),
        table_total: stats::pretty_bytes(database.views_table_total),
        table_indexes: stats::pretty_bytes(database.views_table_indexes()),
        table_rows: database.views_table_rows.to_string(),
        table_per_profile: stats::pretty_bytes(per_profile),
        database: stats::pretty_bytes(database.database),
        totals,
        insights,
    })
}

/// The profile photo of a GitHub account (`size` in pixels; the template asks for twice the size it shows, for sharp screens). A
/// GitHub user ID is a number: any other ID belongs to no account (the `demo-*` profiles of `just db-seed`, a fixture) and gets a
/// placeholder from our own files instead of a request to GitHub that can only fail.
pub fn avatar_url(provider_user_id: &str, size: u32) -> String {
    let is_github_id =
        !provider_user_id.is_empty() && provider_user_id.chars().all(|c| c.is_ascii_digit());
    if is_github_id {
        format!("https://avatars.githubusercontent.com/u/{provider_user_id}?v=4&s={size}")
    } else {
        asset_url("img/avatar-placeholder.svg")
    }
}

/// The URL of a page asset with the hash of its content, for the templates (`/static/style.css?v=3f2a...`): the browser keeps
/// the file as long as it is the same and fetches it again the moment it changes. The hashes are computed once, from the
/// bytes compiled into the binary.
pub fn asset_url(path: &str) -> String {
    static VERSIONS: LazyLock<HashMap<&'static str, String>> = LazyLock::new(|| {
        ASSETS
            .iter()
            .map(|asset| {
                let digest = Sha256::digest(asset.body);
                let version: String = digest
                    .iter()
                    .take(6)
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                (asset.path, version)
            })
            .collect()
    });
    match VERSIONS.get(path) {
        Some(version) => format!("/static/{path}?v={version}"),
        None => format!("/static/{path}"),
    }
}

async fn static_file(Path(path): Path<String>) -> Response {
    let Some(asset) = ASSETS.iter().find(|asset| asset.path == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve(asset)
}

fn cache_control(max_age: u32) -> String {
    if max_age == VERSIONED_MAX_AGE {
        format!("public, max-age={max_age}, immutable")
    } else {
        format!("public, max-age={max_age}")
    }
}

fn serve(asset: &'static Asset) -> Response {
    (
        [
            (CONTENT_TYPE, asset.content_type.to_owned()),
            (CACHE_CONTROL, cache_control(asset.max_age)),
        ],
        asset.body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_id_gets_the_photo_from_github_and_any_other_id_the_placeholder() {
        assert_eq!(
            avatar_url("583231", 48),
            "https://avatars.githubusercontent.com/u/583231?v=4&s=48"
        );
        for id in ["demo-3-1", "", "12a", "-1", "1 2"] {
            let url = avatar_url(id, 48);
            assert!(
                url.starts_with("/static/img/avatar-placeholder.svg"),
                "{id}"
            );
            assert!(!url.contains("githubusercontent"), "{id}");
        }
    }
}
