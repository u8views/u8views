//! `/styleguide`: the catalog of the design system (docs/design-system.md). It must show every component of the stylesheet,
//! use only components that exist, and keep to the rules of the site (CSP, no inline styles, hidden from search engines).

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sqlx::PgPool;
use tower::ServiceExt;
use u8views::clock::Clock;
use u8views::web::{AppState, router};

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: String,
}

async fn get(pool: PgPool, path: &str) -> Reply {
    let app = router(AppState {
        stats_cache: Default::default(),
        oauth_limit: Default::default(),
        pool,
        clock: Clock::system(),
        github: Arc::new(u8views::github::Unconfigured),
        secure_cookies: true,
        fixtures: false,
        admin_github_ids: Arc::from([]),
        readme_source: Arc::new(u8views::github::NoReadmeSource),
    });
    let response = app
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    Reply {
        status,
        headers,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

fn is_class_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// Every `.c-...` class that the stylesheet defines.
fn css_components(css: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for part in css.split(".c-").skip(1) {
        let name: String = part.chars().take_while(|c| is_class_char(*c)).collect();
        if !name.is_empty() {
            found.insert(format!("c-{name}"));
        }
    }
    found
}

/// Every `c-...` class in a `class="..."` attribute of the page.
fn page_components(html: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for part in html.split("class=\"").skip(1) {
        let value = part.split('"').next().unwrap_or_default();
        for class in value.split_whitespace() {
            if class.starts_with("c-") {
                found.insert(class.to_owned());
            }
        }
    }
    found
}

#[sqlx::test]
async fn the_catalog_is_public_but_hidden_from_search_engines(pool: PgPool) {
    let page = get(pool.clone(), "/styleguide").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.headers.get("x-robots-tag").unwrap(), "noindex");
    assert!(
        page.headers
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("style-src 'self'")
    );
    // CSP: no inline styles and no inline scripts
    assert!(!page.body.contains(" style=\""), "inline style");
    assert!(!page.body.contains("<style"), "style element");
    assert!(!page.body.contains("<script>"), "inline script");

    let robots = get(pool.clone(), "/robots.txt").await;
    assert!(robots.body.contains("Disallow: /styleguide"));
    let sitemap = get(pool, "/sitemap-main.xml").await;
    assert!(!sitemap.body.contains("styleguide"));
}

#[sqlx::test]
async fn the_catalog_shows_every_component_of_the_stylesheet_and_nothing_else(pool: PgPool) {
    let css = get(pool.clone(), "/static/style.css").await.body;
    let page = get(pool, "/styleguide").await.body;
    let defined = css_components(&css);
    let shown = page_components(&page);
    assert!(defined.len() >= 60, "found only {defined:?}");

    let missing: Vec<_> = defined.difference(&shown).collect();
    assert!(
        missing.is_empty(),
        "components that the catalog does not show: {missing:?}"
    );
    let unknown: Vec<_> = shown.difference(&defined).collect();
    assert!(
        unknown.is_empty(),
        "classes of the catalog that the stylesheet does not define: {unknown:?}"
    );
}

#[sqlx::test]
async fn the_catalog_marks_the_current_tab_and_the_alert_roles(pool: PgPool) {
    let page = get(pool, "/styleguide").await.body;
    assert!(page.contains("class=\"c-tab\" aria-current=\"page\""));
    // a danger alert is announced at once, the others politely
    assert!(page.contains("c-alert c-alert--danger\" role=\"alert\""));
    assert!(page.contains("c-alert c-alert--info\" role=\"status\""));
}
