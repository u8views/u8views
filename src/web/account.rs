//! "Delete profile" (docs/decisions.md, "Deleting a profile"): `/delete` explains and asks the user to confirm with GitHub (the sign-in flow run again for
//! the same account, `auth::confirm_deletion`); once the session is freshly confirmed, the page offers the final POST.

use axum::Form;
use axum::Router;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::Deserialize;

use askama::Template;

use crate::db::profile::{self, ProfileSummary};
use crate::db::session;
use crate::text;
use crate::web::AppState;
use crate::web::auth::{PURPOSE_DELETE, SESSION_COOKIE, cookie_value, csrf_token, current_profile};
use crate::web::pages::{notice, page};

/// How long a confirmation with GitHub lets the user delete the profile.
pub const CONFIRMATION_LIFETIME: time::Duration = time::Duration::minutes(10);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/delete", get(delete_page).post(delete_profile))
        .route("/deleted", get(deleted_page))
}

#[derive(Template)]
#[template(path = "delete.html")]
struct DeletePage {
    session: Option<ProfileSummary>,
    referrer: i64,
    /// the user confirmed with GitHub a moment ago: the final button is shown
    confirmed: bool,
    csrf: String,
    auth_url: String,
}

#[derive(Template)]
#[template(path = "deleted.html")]
struct DeletedPage {
    session: Option<ProfileSummary>,
    referrer: i64,
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn confirmed(state: &AppState, sid: &str) -> bool {
    let since = state.clock.now() - CONFIRMATION_LIFETIME;
    session::reauthed_since(&state.pool, sid, since)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "cannot read the confirmation");
            false
        })
}

async fn delete_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (Some(me), Some(sid)) = (
        current_profile(&state, &headers).await,
        cookie_value(&headers, SESSION_COOKIE),
    ) else {
        return Redirect::to("/").into_response();
    };
    let confirmed = confirmed(&state, sid).await;
    no_store(page(DeletePage {
        session: Some(me),
        referrer: 0,
        confirmed,
        csrf: csrf_token(sid),
        auth_url: format!("/login/github?purpose={PURPOSE_DELETE}"),
    }))
}

#[derive(Deserialize)]
struct DeleteForm {
    csrf: String,
}

async fn delete_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<DeleteForm>,
) -> Response {
    let (Some(me), Some(sid)) = (
        current_profile(&state, &headers).await,
        cookie_value(&headers, SESSION_COOKIE),
    ) else {
        return Redirect::to("/").into_response();
    };
    if form.csrf != csrf_token(sid) || !confirmed(&state, sid).await {
        return notice(
            StatusCode::FORBIDDEN,
            &text::NOTICE_DELETE_EXPIRED,
            Some(me),
        );
    }
    if let Err(error) = profile::request_deletion(&state.pool, me.id, state.clock.now()).await {
        tracing::error!(%error, "cannot delete the profile");
        return notice(
            StatusCode::INTERNAL_SERVER_ERROR,
            &text::NOTICE_SERVER_ERROR,
            Some(me),
        );
    }
    // the sessions are gone from the database; the cookie goes too
    let mut response = Redirect::to("/deleted").into_response();
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    if let Ok(value) = HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}"
    )) {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

async fn deleted_page() -> Response {
    no_store(page(DeletedPage {
        session: None,
        referrer: 0,
    }))
}
