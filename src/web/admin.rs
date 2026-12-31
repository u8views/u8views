//! `/admin`: finds one profile and deletes it when its owner asked by email (docs/decisions.md, "Deleting a profile"). What it does is what
//! the button "Delete profile" does: hidden at once, erased after the grace period, restored by signing in before that. Whether the letter
//! comes from the owner of the account is checked by a person first (docs/decisions.md, "Admin"). Every deletion is written to `admin_actions`.
//! Open only to the GitHub accounts listed in `ADMIN_GITHUB_IDS` (in development: to every signed-in user); everyone else, signed in or
//! not, gets a plain 404.

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use serde::Deserialize;
use time::OffsetDateTime;

use crate::db::admin::{self, Account, Match};
use crate::db::profile::ProfileSummary;
use crate::erasure::GRACE;
use crate::text;
use crate::web::AppState;
use crate::web::auth::{SESSION_COOKIE, cookie_value, csrf_token, current_profile};
use crate::web::pages::page;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/admin", get(search_page))
        .route("/admin/profile/{id}", get(profile_page))
        .route("/admin/profile/{id}/delete", post(delete_profile))
}

#[derive(Template)]
#[template(path = "admin_profiles.html")]
struct SearchPage {
    session: Option<ProfileSummary>,
    needle: String,
    found: Vec<Match>,
}

#[derive(Template)]
#[template(path = "admin_profile.html")]
struct ProfilePage {
    session: Option<ProfileSummary>,
    id: i64,
    username: String,
    provider_user_id: String,
    former_usernames: String,
    registered: String,
    last_login: String,
    views: i64,
    /// the profile is hidden: since when, and when its data is erased
    hidden: Option<(String, String)>,
    /// the profile of the admin who is looking: it is deleted on `/delete`, with a confirmation from GitHub
    own: bool,
    csrf: String,
    /// shown above the form after a refused deletion
    error: Option<&'static str>,
}

/// `2026-03-10 12:30` (UTC), or a dash.
fn moment(time: Option<OffsetDateTime>) -> String {
    match time {
        Some(time) => {
            let time = time.to_offset(time::UtcOffset::UTC);
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                time.year(),
                time.month() as u8,
                time.day(),
                time.hour(),
                time.minute()
            )
        }
        None => text::ADMIN_NEVER.to_owned(),
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, text::ADMIN_NOT_FOUND).into_response()
}

fn server_error() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, text::PAGE_SERVER_ERROR).into_response()
}

/// `None`: not an admin (the caller answers 404).
struct Admin {
    me: ProfileSummary,
    sid: String,
}

async fn require_admin(state: &AppState, headers: &HeaderMap) -> Option<Admin> {
    let me = current_profile(state, headers).await?;
    // On a development laptop the only user is the emulated one, so every signed-in user is an admin there (`fixtures` is
    // development-only). Never true in production.
    if !state.fixtures && !state.admin_github_ids.contains(&me.provider_user_id) {
        return None;
    }
    let sid = cookie_value(headers, SESSION_COOKIE)?.to_owned();
    Some(Admin { me, sid })
}

/// Pages that show who is who must not be cached or indexed.
fn private(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex"),
    );
    response
}

/// What the admin typed or pasted, as a name: without spaces around it and without the `@` people write before a username.
fn needle(query: &HashMap<String, String>) -> &str {
    let text = query.get("q").map_or("", |q| q.trim());
    text.strip_prefix('@').unwrap_or(text)
}

async fn search_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some(admin) = require_admin(&state, &headers).await else {
        return not_found();
    };
    let needle = needle(&query);
    let found = match admin::find(&state.pool, needle).await {
        Ok(found) => found,
        Err(error) => {
            tracing::error!(%error, "cannot look for the profile");
            return server_error();
        }
    };
    if let [only] = found.as_slice() {
        return private(Redirect::to(&format!("/admin/profile/{}", only.id)).into_response());
    }
    private(page(SearchPage {
        session: Some(admin.me),
        needle: needle.to_owned(),
        found,
    }))
}

fn render(admin: Admin, account: Account, error: Option<&'static str>) -> Response {
    let hidden = account
        .deletion_requested_at
        .map(|since| (moment(Some(since)), moment(Some(since + GRACE))));
    private(page(ProfilePage {
        own: admin.me.id == account.id,
        csrf: csrf_token(&admin.sid),
        session: Some(admin.me),
        id: account.id,
        hidden,
        former_usernames: account.former_usernames.join(", "),
        registered: moment(Some(account.registered_at)),
        last_login: moment(Some(account.last_login_at)),
        views: account.total_views,
        username: account.username,
        provider_user_id: account.provider_user_id,
        error,
    }))
}

/// The profile of the address, or the answer when there is none.
async fn load(state: &AppState, id: &str) -> Result<Account, Response> {
    let Ok(id) = id.parse::<i64>() else {
        return Err(not_found());
    };
    match admin::account(&state.pool, id).await {
        Ok(Some(account)) => Ok(account),
        Ok(None) => Err(not_found()),
        Err(error) => {
            tracing::error!(%error, "cannot read the profile");
            Err(server_error())
        }
    }
}

async fn profile_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(admin) = require_admin(&state, &headers).await else {
        return not_found();
    };
    match load(&state, &id).await {
        Ok(account) => render(admin, account, None),
        Err(response) => response,
    }
}

#[derive(Deserialize)]
struct DeleteForm {
    csrf: String,
    /// the username, typed by the admin to confirm
    username: String,
}

async fn delete_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<DeleteForm>,
) -> Response {
    let Some(admin) = require_admin(&state, &headers).await else {
        return not_found();
    };
    if form.csrf != csrf_token(&admin.sid) {
        return (StatusCode::FORBIDDEN, text::ADMIN_FORBIDDEN).into_response();
    }
    let account = match load(&state, &id).await {
        Ok(account) => account,
        Err(response) => return response,
    };
    let refused = if admin.me.id == account.id {
        Some(text::ADMIN_PROFILE_OWN)
    } else if !form.username.trim().eq_ignore_ascii_case(&account.username) {
        Some(text::ADMIN_PROFILE_WRONG_NAME)
    } else {
        None
    };
    if refused.is_some() {
        let mut response = render(admin, account, refused);
        *response.status_mut() = StatusCode::BAD_REQUEST;
        return response;
    }
    // `false` (hidden already: the form was sent twice) leads to the same page, which says since when
    if let Err(error) = admin::request_deletion(
        &state.pool,
        account.id,
        &admin.me.provider_user_id,
        state.clock.now(),
    )
    .await
    {
        tracing::error!(%error, "cannot delete the profile");
        return server_error();
    }
    Redirect::to(&format!("/admin/profile/{}", account.id)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_needle_is_a_bare_name() {
        let of =
            |text: &str| needle(&HashMap::from([("q".to_owned(), text.to_owned())])).to_owned();
        assert_eq!(of("  @octocat "), "octocat");
        assert_eq!(of("583231"), "583231");
        assert_eq!(of("   "), "");
        assert_eq!(needle(&HashMap::new()), "");
    }

    #[test]
    fn missing_moments_are_dashes() {
        assert_eq!(moment(None), text::ADMIN_NEVER);
    }
}
