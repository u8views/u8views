//! The pages that explain the service: `/guide`, `/badges`, `/faq`, `/privacy` and the sample badges.
//! They are public, indexable, in the sitemap and linked from the footer, and they keep to the rules of the site (CSP).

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

async fn get(pool: &PgPool, path: &str) -> Reply {
    get_as(pool, path, None).await
}

async fn get_as(pool: &PgPool, path: &str, session: Option<&str>) -> Reply {
    let app = router(AppState {
        stats_cache: Default::default(),
        oauth_limit: Default::default(),
        pool: pool.clone(),
        clock: Clock::system(),
        github: Arc::new(u8views::github::Unconfigured),
        secure_cookies: true,
        fixtures: false,
        admin_github_ids: Arc::from([]),
        readme_source: Arc::new(u8views::github::NoReadmeSource),
    });
    let mut request = Request::get(path);
    if let Some(sid) = session {
        request = request.header(header::COOKIE, format!("u8views_session={sid}"));
    }
    let response = app
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    Reply {
        status,
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

const PAGES: [(&str, &str); 5] = [
    ("/api", "API"),
    (
        "/guide",
        "How to add a views counter to your GitHub profile",
    ),
    ("/badges", "Badge styles"),
    ("/faq", "Questions and answers"),
    ("/privacy", "Privacy"),
];

#[sqlx::test]
async fn every_content_page_is_public_indexable_and_follows_the_rules_of_the_site(pool: PgPool) {
    for (path, heading) in PAGES {
        let page = get(&pool, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(
            page.body.contains(&format!(
                "<h1 class=\"c-page-header__title\">{heading}</h1>"
            )),
            "{path}"
        );
        assert!(!page.body.contains("<meta name=\"robots\""), "{path}");
        assert!(page.headers.get("x-robots-tag").is_none(), "{path}");
        assert!(
            page.body.contains(&format!(
                "<link rel=\"canonical\" href=\"https://u8views.com{path}\">"
            )),
            "{path}"
        );
        assert!(
            page.body.contains("<meta name=\"description\" content=\""),
            "{path}"
        );
        assert!(
            page.headers.get(header::CONTENT_SECURITY_POLICY).is_some(),
            "{path}"
        );
        // CSP: no inline styles, every <script> loads a file
        assert!(!page.body.contains("style=\""), "{path}");
        assert_eq!(
            page.body.matches("<script").count(),
            page.body.matches("<script src=").count()
                + page
                    .body
                    .matches("<script type=\"application/ld+json\">")
                    .count(),
            "{path}"
        );
        // one h1, and the footer leads to the others
        assert_eq!(page.body.matches("<h1").count(), 1, "{path}");
        for (other, _) in PAGES {
            assert!(
                page.body.contains(&format!("href=\"{other}\"")),
                "{path} -> {other}"
            );
        }
    }
}

#[sqlx::test]
async fn the_sitemap_lists_the_content_pages(pool: PgPool) {
    let sitemap = get(&pool, "/sitemap-main.xml").await;
    for (path, _) in PAGES {
        assert!(
            sitemap
                .body
                .contains(&format!("<loc>https://u8views.com{path}</loc>")),
            "{path}"
        );
    }
}

#[sqlx::test]
async fn the_old_address_of_the_profile_sitemap_leads_to_the_new_one(pool: PgPool) {
    let old = get(&pool, "/sitemap-github-profiles.xml").await;
    assert_eq!(old.status, StatusCode::MOVED_PERMANENTLY);
    let location = old.headers[header::LOCATION].to_str().unwrap();
    let current = get(&pool, location).await;
    assert_eq!(current.status, StatusCode::OK);
    assert!(current.body.contains("<sitemapindex"));
}

#[sqlx::test]
async fn the_badges_page_shows_sample_badges_and_the_code_of_every_style(pool: PgPool) {
    let page = get(&pool, "/badges").await;
    // a visitor gets the code for the sample profile and a way to log in for their own
    assert!(page.body.contains("/login/github"));
    for file in [
        "day-week-month-total-count.svg",
        "day-count.svg",
        "week-count.svg",
        "month-count.svg",
        "total-count.svg",
        "pixel.svg",
    ] {
        assert!(
            page.body.contains(&format!(
                "https://u8views.com/api/v1/github/profiles/583231/views/{file})"
            )),
            "{file}"
        );
    }
    // the code of the sample profile is a blurred placeholder for a visitor: it cannot be copied by mistake
    assert_eq!(page.body.matches("c-copy c-copy--locked").count(), 6);
    assert!(!page.body.contains("js-copy-code-button"));
    for sample in ["all", "day", "week", "month", "total"] {
        let path = format!("/badges/examples/{sample}.svg");
        assert!(page.body.contains(&path), "{path}");
        let svg = get(&pool, &path).await;
        assert_eq!(svg.status, StatusCode::OK, "{path}");
        assert_eq!(
            svg.headers.get(header::CONTENT_TYPE).unwrap(),
            "image/svg+xml"
        );
        assert!(svg.body.starts_with("<svg"), "{path}");
    }
    // the sample says what the real badge says, with the made-up numbers
    assert!(
        get(&pool, "/badges/examples/total.svg")
            .await
            .body
            .contains("48656")
    );
    assert_eq!(
        get(&pool, "/badges/examples/other.svg").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn a_signed_in_visitor_sees_the_real_badges_instead_of_the_samples(pool: PgPool) {
    let now = time::OffsetDateTime::now_utc();
    let id = u8views::db::profile::upsert_login(
        &pool,
        u8views::provider::GitProvider::Github,
        "4242",
        "octocat",
        None,
        now,
    )
    .await
    .unwrap();
    u8views::db::session::create(&pool, "sid", id, now, now + time::Duration::days(1))
        .await
        .unwrap();
    let page = get_as(&pool, "/badges", Some("sid")).await;
    assert_eq!(page.status, StatusCode::OK);
    for file in [
        "day-week-month-total-count.svg",
        "day-count.svg",
        "week-count.svg",
        "month-count.svg",
        "total-count.svg",
    ] {
        assert!(
            page.body.contains(&format!(
                "src=\"/api/v1/github/profiles/4242/views/{file}\""
            )),
            "{file}"
        );
    }
    assert!(!page.body.contains("/badges/examples/"));
}

#[sqlx::test]
async fn a_demo_profile_shows_the_placeholder_and_never_asks_github_for_a_photo(pool: PgPool) {
    let now = time::OffsetDateTime::now_utc();
    let id = u8views::db::profile::upsert_login(
        &pool,
        u8views::provider::GitProvider::Github,
        "demo-3-1",
        "demo-3-1",
        None,
        now,
    )
    .await
    .unwrap();
    u8views::db::views::record(&pool, id, now).await.unwrap();
    for path in ["/github/demo-3-1", "/"] {
        let page = get(&pool, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.body.contains("demo-3-1"), "{path}");
        assert!(
            page.body.contains("/static/img/avatar-placeholder.svg"),
            "{path}"
        );
        assert!(
            !page.body.contains("avatars.githubusercontent.com"),
            "{path}"
        );
    }
    // the placeholder is served by us
    let image = get(&pool, "/static/img/avatar-placeholder.svg").await;
    assert_eq!(image.status, StatusCode::OK);
    assert_eq!(
        image.headers.get(header::CONTENT_TYPE).unwrap(),
        "image/svg+xml"
    );
}

#[sqlx::test]
async fn the_guide_page_and_the_home_page_show_no_guest_help_panels(pool: PgPool) {
    let guide = get(&pool, "/guide").await;
    assert!(!guide.body.contains("c-guide__more"));
    assert!(!guide.body.contains("Read the full guide"));
    let home = get(&pool, "/").await;
    assert!(!home.body.contains("c-guide__more"));
    assert!(!home.body.contains("Read the full guide"));
    // the first questions of the FAQ and the way to the rest
    assert!(home.body.contains("How does u8views count profile views?"));
    assert!(
        home.body
            .contains("href=\"/faq\" class=\"c-link\">All questions")
    );
    assert!(
        home.body
            .contains("href=\"/badges\" class=\"c-link\">All badge styles")
    );
}

#[sqlx::test]
async fn the_faq_and_the_privacy_page_say_what_the_service_does(pool: PgPool) {
    let faq = get(&pool, "/faq").await;
    for question in [
        "Does it count unique visitors?",
        "How do I delete my data?",
        "Why did I get a pull request from u8views?",
    ] {
        assert!(faq.body.contains(question), "{question}");
    }
    // the limit in the answer is the limit in the code
    assert!(faq.body.contains(&format!(
        "more than {} views within one hour",
        u8views::badge::HOUR_VIEWS_PIXEL_LIMIT
    )));
    assert!(faq.body.contains("href=\"mailto:support@u8views.com\""));
    let privacy = get(&pool, "/privacy").await;
    assert!(privacy.body.contains("href=\"mailto:privacy@u8views.com\""));
    for text in [
        "What we store about you",
        "Deleting your data",
        "u8views_session",
        "30 days",
        // what is less obvious: the copy made by `just ship-up`, the error log of Caddy, the list of the home page
        "Before an update we copy the database",
        "the error message in the server log can contain the IP address",
        "the time you joined",
        "If you cannot log in, write to privacy@u8views.com",
    ] {
        assert!(privacy.body.contains(text), "{text}");
    }
}

#[sqlx::test]
async fn the_api_page_documents_every_json_endpoint_and_is_in_the_sitemap(pool: PgPool) {
    let api = get(&pool, "/api").await;
    assert_eq!(api.status, StatusCode::OK);
    for path in [
        "/api/v1/github/profiles/583231/views/count.json",
        "/api/v1/github/profiles/583231/views/stats.json",
        "/api/v1/github/profiles/583231/referrals/stats.json",
        "/api/v1/users/stats.json",
    ] {
        assert!(api.body.contains(path), "{path}");
    }
    assert!(api.body.contains("day_count"));
    assert!(api.body.contains("href=\"/api\" class=\"c-footer__link\""));
    // the source code link is this repository
    assert!(
        api.body
            .contains("href=\"https://github.com/u8views/u8views\" class=\"c-footer__link\"")
    );
    let sitemap = get(&pool, "/sitemap-main.xml").await;
    assert!(sitemap.body.contains("/api</loc>"));
}

#[sqlx::test]
async fn an_unknown_address_is_a_page_with_a_way_home(pool: PgPool) {
    for path in ["/nothing", "/stats/", "/guide/", "/github/"] {
        let page = get(&pool, path).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{path}");
        assert!(page.body.contains(">Page not found</h1>"), "{path}");
        assert!(page.body.contains("<a href=\"/\" class=\"c-button"));
        assert!(
            page.body
                .contains("<meta name=\"robots\" content=\"noindex\">"),
            "{path}"
        );
        assert!(page.headers.contains_key(header::CONTENT_SECURITY_POLICY));
    }
    // programs read the API: no page for them
    let api = get(&pool, "/api/v1/nothing").await;
    assert_eq!(api.status, StatusCode::NOT_FOUND);
    assert!(api.body.is_empty());
}

#[sqlx::test]
async fn a_shared_link_has_the_title_and_the_description_of_the_page(pool: PgPool) {
    // between two marks, for the text of a tag
    let between = |body: &str, open: &str, close: &str| -> String {
        assert_eq!(body.matches(open).count(), 1, "{open}");
        let start = body.find(open).unwrap() + open.len();
        body[start..start + body[start..].find(close).unwrap()].to_owned()
    };
    let mut titles = std::collections::HashSet::new();
    for path in [
        "/", "/stats", "/guide", "/badges", "/api", "/faq", "/privacy",
    ] {
        let page = get(&pool, path).await;
        // the head only: the points of an SVG chart have a <title> too
        let body = between(&page.body, "<head>", "</head>");
        let title = between(&body, "<title>", "</title>");
        let description = between(&body, "<meta name=\"description\" content=\"", "\">");
        assert_eq!(
            between(&body, "<meta property=\"og:title\" content=\"", "\">"),
            title
        );
        assert_eq!(
            between(&body, "<meta property=\"og:description\" content=\"", "\">"),
            description
        );
        assert!(!title.is_empty() && !description.is_empty(), "{path}");
        // escaped once, not twice
        assert!(
            !body.contains("&#38;#") && !body.contains("&amp;amp;"),
            "{path}"
        );
        assert!(titles.insert(title), "{path} has a title of its own");
    }
}

/// The JSON of the one `<script type="application/ld+json">` block of a page.
fn json_ld(body: &str) -> serde_json::Value {
    let open = "<script type=\"application/ld+json\">";
    let start = body.find(open).expect("a JSON-LD block") + open.len();
    let end = start + body[start..].find("</script>").unwrap();
    serde_json::from_str(&body[start..end]).expect("valid JSON")
}

#[sqlx::test]
async fn pages_carry_structured_data_and_a_preview_image(pool: PgPool) {
    let home = get(&pool, "/").await;
    let data = json_ld(&home.body);
    assert_eq!(data["@type"], "WebApplication");
    assert_eq!(data["isAccessibleForFree"], true);
    assert_eq!(home.body.matches("application/ld+json").count(), 1);

    let faq = get(&pool, "/faq").await;
    let data = json_ld(&faq.body);
    assert_eq!(data["@type"], "FAQPage");
    assert_eq!(
        data["mainEntity"].as_array().unwrap().len(),
        u8views::text::FAQ.len()
    );

    // every page names the preview image, and the image is served
    assert!(
        home.body
            .contains("<meta name=\"twitter:card\" content=\"summary_large_image\">")
    );
    let marker = "<meta property=\"og:image\" content=\"https://";
    let start = home.body.find(marker).expect("og:image") + marker.len();
    let url = &home.body[start..start + home.body[start..].find('"').unwrap()];
    let path = &url[url.find('/').unwrap()..];
    let image = get(&pool, path).await;
    assert_eq!(image.status, StatusCode::OK);
    assert_eq!(image.headers[header::CONTENT_TYPE], "image/png");
}
