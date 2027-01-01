//! `/styleguide`: the catalog of the design system (docs/design-system.md): tokens and every component, in the current theme.
//! It holds no secrets and no data of users, so it is public; search engines are told to stay away (`noindex`, `robots.txt`,
//! not in the sitemap).

use askama::Template;
use axum::Router;
use axum::extract::State;
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::response::Response;
use axum::routing::get;

use crate::chart;
use crate::db::profile::ProfileSummary;
use crate::db::views::TimeCount;
use crate::text;
use crate::web::AppState;
use crate::web::auth::current_profile;
use crate::web::pages::page;

pub fn router() -> Router<AppState> {
    Router::new().route("/styleguide", get(styleguide_page))
}

#[derive(Template)]
#[template(path = "styleguide.html")]
struct StyleguidePage {
    session: Option<ProfileSummary>,
    referrer: i64,
    area_chart: String,
    bar_chart: String,
    heatmap: String,
    rows: Vec<chart::Row>,
    heatmap_rows: Vec<chart::HourRow>,
}

/// A month of invented counts ending today: the samples of the two charts.
fn sample_points(now: time::OffsetDateTime) -> Vec<TimeCount> {
    let today = now.unix_timestamp() - now.unix_timestamp().rem_euclid(86_400);
    (0..30)
        .map(|day| TimeCount {
            time: today - (29 - day) * 86_400,
            count: 20 + (day * 37) % 41,
        })
        .collect()
}

/// Invented views for every weekday and hour: every shade of the heatmap appears.
fn sample_heatmap() -> [[i64; 24]; 7] {
    let mut cells = [[0; 24]; 7];
    for (day, row) in cells.iter_mut().enumerate() {
        for (hour, cell) in row.iter_mut().enumerate() {
            *cell = ((day * 24 + hour) as i64 * 37) % 101;
        }
    }
    cells
}

async fn styleguide_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let points = sample_points(state.clock.now());
    let cells = sample_heatmap();
    let mut response = page(StyleguidePage {
        session: current_profile(&state, &headers).await,
        referrer: 0,
        area_chart: chart::area_chart(&points, "Sample: views per day"),
        bar_chart: chart::bar_chart(&points, "Sample: registrations per day"),
        heatmap: chart::heatmap(
            &cells,
            "Sample: views by weekday and hour",
            &crate::text::WEEKDAYS_SHORT,
            crate::text::STATS_HEATMAP_UNIT,
        ),
        rows: chart::day_rows(&points),
        heatmap_rows: chart::hour_rows(&cells),
    });
    response.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex"),
    );
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}
