//! Sitemaps for search engines (`robots.txt` points at `/sitemap.xml`). Search engines know these URLs: keep them. Only visible
//! profiles are listed: a profile hidden by "forget me" is not published.

use std::fmt::Write;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CONTENT_TYPE, LOCATION};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::db::profile;
use crate::provider::GitProvider;
use crate::text;
use crate::web::AppState;

/// Profiles per sitemap file of the index (the protocol allows 50 000 URLs; the original uses 1024).
const PROFILES_PER_FILE: i64 = 1024;
const PROFILES_MAX_LIMIT: i64 = 8096;

const XML: &str = "application/xml";
const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sitemap.xml", get(root_index))
        .route("/sitemap-main.xml", get(main_pages))
        .route("/sitemap/github/profiles.xml", get(profiles_index))
        .route("/sitemap-github-profiles.xml", get(old_profiles_index))
        .route(
            "/sitemap/github/{offset}/{limit}/profiles.xml",
            get(profiles),
        )
}

fn xml(body: String) -> Response {
    ([(CONTENT_TYPE, XML)], body).into_response()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn sitemap_index(locations: &[String]) -> String {
    let mut body =
        format!("{HEADER}<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for location in locations {
        let _ = writeln!(
            body,
            "    <sitemap>\n        <loc>{}</loc>\n    </sitemap>",
            escape(location)
        );
    }
    body.push_str("</sitemapindex>\n");
    body
}

fn url_set(locations: &[String]) -> String {
    let mut body =
        format!("{HEADER}<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for location in locations {
        let _ = writeln!(
            body,
            "    <url>\n        <loc>{}</loc>\n    </url>",
            escape(location)
        );
    }
    body.push_str("</urlset>\n");
    body
}

async fn root_index() -> Response {
    xml(sitemap_index(&[
        format!("{}/sitemap-main.xml", crate::env::site_url()),
        format!("{}/sitemap/github/profiles.xml", crate::env::site_url()),
    ]))
}

async fn main_pages() -> Response {
    xml(url_set(&[
        format!("{}/", crate::env::site_url()),
        format!("{}/stats", crate::env::site_url()),
        format!("{}/guide", crate::env::site_url()),
        format!("{}/badges", crate::env::site_url()),
        format!("{}/api", crate::env::site_url()),
        format!("{}/faq", crate::env::site_url()),
        format!("{}/privacy", crate::env::site_url()),
    ]))
}

/// An earlier address of the index that search engines may still ask for.
async fn old_profiles_index() -> Response {
    let headers = [(LOCATION, "/sitemap/github/profiles.xml")];
    (StatusCode::MOVED_PERMANENTLY, headers).into_response()
}

async fn profiles_index(State(state): State<AppState>) -> Response {
    match profile::count_visible(&state.pool, GitProvider::Github).await {
        Ok(total) => {
            let mut locations = Vec::new();
            let mut offset = 0;
            while offset < total {
                locations.push(format!(
                    "{}/sitemap/github/{offset}/{PROFILES_PER_FILE}/profiles.xml",
                    crate::env::site_url()
                ));
                offset += PROFILES_PER_FILE;
            }
            xml(sitemap_index(&locations))
        }
        Err(error) => {
            tracing::error!(%error, "cannot count the profiles for the sitemap");
            (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response()
        }
    }
}

async fn profiles(
    State(state): State<AppState>,
    Path((offset, limit)): Path<(i64, i64)>,
) -> Response {
    if offset < 0 || !(1..=PROFILES_MAX_LIMIT).contains(&limit) {
        return (StatusCode::BAD_REQUEST, text::SITEMAP_LIMIT_INVALID).into_response();
    }
    match profile::usernames(&state.pool, GitProvider::Github, offset, limit).await {
        Ok(usernames) => {
            let locations: Vec<String> = usernames
                .iter()
                .map(|name| format!("{}/github/{name}", crate::env::site_url()))
                .collect();
            xml(url_set(&locations))
        }
        Err(error) => {
            tracing::error!(%error, "cannot read the usernames for the sitemap");
            (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_are_escaped() {
        let body = url_set(&["https://u8views.com/github/a&b<c>".to_owned()]);
        assert!(body.contains("a&amp;b&lt;c&gt;"));
        assert!(!body.contains("a&b"));
    }

    #[test]
    fn an_empty_index_is_still_valid_xml() {
        let body = sitemap_index(&[]);
        assert!(body.starts_with("<?xml") && body.trim_end().ends_with("</sitemapindex>"));
    }
}
