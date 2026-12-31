//! Sign in with GitHub and the session cookie. The cookie holds a
//! random session id (only its SHA-256 is stored), the login is protected by `state` and PKCE, and both cookies are
//! HttpOnly + SameSite=Lax (+ Secure outside development).

use std::collections::HashMap;

use axum::Form;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::header::{COOKIE, LOCATION, RETRY_AFTER, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use time::Duration;

use crate::db::profile::{self, ProfileSummary};
use crate::db::readme_check;
use crate::db::session;
use crate::env;
use crate::guard::client_key;
use crate::provider::GitProvider;
use crate::readme;
use crate::text;
use crate::web::AppState;
use crate::web::pages::notice;

pub const SESSION_COOKIE: &str = "u8views_session";
/// `state.verifier.referrer.purpose` between the redirect to GitHub and the callback (`purpose`: `login`, or `delete` when a signed-in
/// user proves who they are before deleting the profile).
pub const OAUTH_COOKIE: &str = "u8views_oauth";

const PURPOSE_LOGIN: &str = "login";
pub const PURPOSE_DELETE: &str = "delete";

const SESSION_LIFETIME: Duration = Duration::days(365);
const OAUTH_LIFETIME_SECONDS: i64 = 600;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/login/github", get(login))
        .route("/oauth/callback/github", get(callback))
        .route("/logout", post(logout))
}

/// `len` random bytes as URL-safe text.
pub fn random_token(len: usize) -> Result<String, getrandom::Error> {
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// PKCE S256: base64url(SHA-256(verifier)).
pub fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The CSRF token of a session: a hash of the session id, which only this browser knows (the cookie is HttpOnly). A form
/// carries it as a hidden field; a page of another site can neither read it nor guess it.
pub fn csrf_token(sid: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(format!("u8views-csrf:{sid}").as_bytes()))
}

pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, value)| *key == name && !value.is_empty())
        .map(|(_, value)| value)
}

fn set_cookie(name: &str, value: &str, max_age_seconds: i64, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}={value}; Path=/; Max-Age={max_age_seconds}; HttpOnly; SameSite=Lax{secure}")
}

fn clear_cookie(name: &str, secure: bool) -> String {
    set_cookie(name, "", 0, secure)
}

fn redirect(location: &str, cookies: Vec<String>) -> Response {
    redirect_with(StatusCode::TEMPORARY_REDIRECT, location, cookies)
}

/// 303 for the answer to a POST: the browser follows it with a GET (a 307 would repeat the POST on the target page: 405).
fn see_other(location: &str, cookies: Vec<String>) -> Response {
    redirect_with(StatusCode::SEE_OTHER, location, cookies)
}

fn redirect_with(status: StatusCode, location: &str, cookies: Vec<String>) -> Response {
    let mut response = status.into_response();
    let location = HeaderValue::from_str(location).unwrap_or(HeaderValue::from_static("/"));
    response.headers_mut().insert(LOCATION, location);
    for cookie in cookies {
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            response.headers_mut().append(SET_COOKIE, value);
        }
    }
    response
}

/// A page that says what went wrong and offers the way on; `session` is who the header shows as logged in.
fn failure(
    status: StatusCode,
    what: &'static text::Notice,
    session: Option<ProfileSummary>,
    cookies: Vec<String>,
) -> Response {
    let mut response = notice(status, what, session);
    for cookie in cookies {
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            response.headers_mut().append(SET_COOKIE, value);
        }
    }
    response
}

/// The answer to a client that walks the sign-in routes too often (`guard::RateLimiter`).
fn too_many_requests(state: &AppState) -> Response {
    let mut response = failure(
        StatusCode::TOO_MANY_REQUESTS,
        &text::NOTICE_TOO_MANY_REQUESTS,
        None,
        vec![],
    );
    if let Ok(seconds) = HeaderValue::from_str(&state.oauth_limit.window_seconds().to_string()) {
        response.headers_mut().insert(RETRY_AFTER, seconds);
    }
    response
}

/// The profile signed in in this browser, if any. A database error counts as signed out: the pages still render.
pub async fn current_profile(state: &AppState, headers: &HeaderMap) -> Option<ProfileSummary> {
    let sid = cookie_value(headers, SESSION_COOKIE)?;
    match session::find_profile(&state.pool, sid, state.clock.now()).await {
        Ok(found) => found.map(|profile| ProfileSummary {
            csrf: csrf_token(sid),
            ..profile
        }),
        Err(error) => {
            tracing::error!(%error, "cannot read the session");
            None
        }
    }
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !state
        .oauth_limit
        .allow(&client_key(&headers), state.clock.now())
    {
        return too_many_requests(&state);
    }
    let (Ok(oauth_state), Ok(verifier)) = (random_token(16), random_token(32)) else {
        return failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            &text::NOTICE_SERVER_ERROR,
            None,
            vec![],
        );
    };
    let Some(url) = state
        .github
        .authorize_url(&oauth_state, &code_challenge(&verifier))
    else {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            &text::NOTICE_SIGN_IN_UNAVAILABLE,
            current_profile(&state, &headers).await,
            vec![],
        );
    };
    // the same flow, run again by a signed-in user to confirm the deletion of their profile
    let purpose = if query.get("purpose").map(String::as_str) == Some(PURPOSE_DELETE) {
        if current_profile(&state, &headers).await.is_none() {
            return redirect("/", vec![]);
        }
        PURPOSE_DELETE
    } else {
        PURPOSE_LOGIN
    };
    // the profile the visitor came from (`/login/github?referrer=<profile id>`); anything but a positive number is ignored
    let referrer = query
        .get("referrer")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|id| *id > 0)
        .unwrap_or(0);
    let cookie = set_cookie(
        OAUTH_COOKIE,
        &format!("{oauth_state}.{verifier}.{referrer}.{purpose}"),
        OAUTH_LIFETIME_SECONDS,
        state.secure_cookies,
    );
    redirect(&url, vec![cookie])
}

async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    // before anything that can reach GitHub: every code that gets this far costs a request
    if !state
        .oauth_limit
        .allow(&client_key(&headers), state.clock.now())
    {
        return too_many_requests(&state);
    }
    let clear = vec![clear_cookie(OAUTH_COOKIE, state.secure_cookies)];

    let flow = cookie_value(&headers, OAUTH_COOKIE).and_then(|value| {
        let mut parts = value.splitn(4, '.');
        // a cookie set before `purpose` existed has three parts: it is a sign-in
        Some((
            parts.next()?,
            parts.next()?,
            parts.next()?,
            parts.next().unwrap_or(PURPOSE_LOGIN),
        ))
    });
    let deleting = flow.is_some_and(|(_, _, _, purpose)| purpose == PURPOSE_DELETE);
    // somebody who confirms a deletion is logged in: the pages below say so
    let me = if deleting {
        current_profile(&state, &headers).await
    } else {
        None
    };
    // "Cancel" on the page of GitHub: a choice, not a failure
    if query.get("error").map(String::as_str) == Some("access_denied") {
        let what = if deleting {
            &text::NOTICE_DELETE_CANCELLED
        } else {
            &text::NOTICE_SIGN_IN_CANCELLED
        };
        return failure(StatusCode::OK, what, me, clear);
    }
    let failed = if deleting {
        &text::NOTICE_DELETE_NOT_CONFIRMED
    } else {
        &text::NOTICE_SIGN_IN_FAILED
    };
    let (Some((expected_state, verifier, referrer, _)), Some(code), Some(returned_state)) =
        (flow, query.get("code"), query.get("state"))
    else {
        return failure(StatusCode::BAD_REQUEST, failed, me, clear);
    };
    if returned_state != expected_state {
        return failure(StatusCode::BAD_REQUEST, failed, me, clear);
    }

    let user = match state.github.fetch_user(code, verifier).await {
        Ok(user) => user,
        Err(error) => {
            tracing::warn!(%error, "GitHub sign-in failed");
            return failure(StatusCode::BAD_GATEWAY, failed, me, clear);
        }
    };

    let now = state.clock.now();
    if deleting {
        return confirm_deletion(&state, &headers, me, &user.id, now, clear).await;
    }
    let referrer = referrer.parse::<i64>().ok().filter(|id| *id > 0);
    let sid = match random_token(32) {
        Ok(sid) => sid,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                &text::NOTICE_SERVER_ERROR,
                None,
                clear,
            );
        }
    };
    let signed_in = async {
        let profile_id = profile::upsert_login(
            &state.pool,
            GitProvider::Github,
            &user.id,
            &user.login,
            referrer,
            now,
        )
        .await?;
        session::create(&state.pool, &sid, profile_id, now, now + SESSION_LIFETIME).await?;
        Ok::<i64, sqlx::Error>(profile_id)
    }
    .await;
    let profile_id = match signed_in {
        Ok(profile_id) => profile_id,
        Err(error) => {
            tracing::error!(%error, "cannot save the sign-in");
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                &text::NOTICE_SERVER_ERROR,
                None,
                clear,
            );
        }
    };
    // look at the profile README now, so that the first page already knows where the user is; no answer (limit, network) is
    // fine, the worker looks later
    if let Ok(Some(known)) = readme_check::status(&state.pool, profile_id).await
        && let Err(error) = readme::check_profile(
            &state.pool,
            &state.clock,
            state.readme_source.as_ref(),
            &readme::markers(env::site_host()),
            profile_id,
            &user.login,
            known.counter,
        )
        .await
    {
        tracing::error!(%error, "cannot store the README check");
    }

    let mut cookies = clear;
    cookies.push(set_cookie(
        SESSION_COOKIE,
        &sid,
        SESSION_LIFETIME.whole_seconds(),
        state.secure_cookies,
    ));
    redirect(&format!("/github/{}", user.login), cookies)
}

/// The callback of the flow run to confirm a deletion: the account that signed in must be the one of the current session, then
/// the session counts as freshly authenticated for a few minutes. Nobody is signed in or out here.
async fn confirm_deletion(
    state: &AppState,
    headers: &HeaderMap,
    me: Option<ProfileSummary>,
    github_id: &str,
    now: time::OffsetDateTime,
    clear: Vec<String>,
) -> Response {
    let (Some(me), Some(sid)) = (me, cookie_value(headers, SESSION_COOKIE)) else {
        // the session ended meanwhile: there is nobody to delete, only a login to offer
        return failure(
            StatusCode::BAD_REQUEST,
            &text::NOTICE_SIGN_IN_FAILED,
            None,
            clear,
        );
    };
    if me.provider_user_id != github_id {
        return failure(
            StatusCode::FORBIDDEN,
            &text::NOTICE_DELETE_WRONG_ACCOUNT,
            Some(me),
            clear,
        );
    }
    if let Err(error) = session::mark_reauthed(&state.pool, sid, now).await {
        tracing::error!(%error, "cannot save the confirmation");
        return failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            &text::NOTICE_SERVER_ERROR,
            Some(me),
            clear,
        );
    }
    redirect("/delete", clear)
}

#[derive(Deserialize)]
struct LogoutForm {
    csrf: String,
}

/// Ends the session. A POST with the CSRF token of the session, like every other action that changes something: a link on another
/// site cannot log anybody out. Without a session there is nothing to end (and nothing to clear).
async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LogoutForm>,
) -> Response {
    let Some(sid) = cookie_value(&headers, SESSION_COOKIE) else {
        return see_other("/", vec![]);
    };
    if form.csrf != csrf_token(sid) {
        return failure(
            StatusCode::FORBIDDEN,
            &text::NOTICE_LOGOUT_OUTDATED,
            current_profile(&state, &headers).await,
            vec![],
        );
    }
    if let Err(error) = session::delete(&state.pool, sid).await {
        tracing::error!(%error, "cannot delete the session");
    }
    see_other(
        "/",
        vec![clear_cookie(SESSION_COOKIE, state.secure_cookies)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc_7636_example() {
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn cookies_are_found_by_exact_name() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("a=1; u8views_session_x=bad; u8views_session=good; b="),
        );
        assert_eq!(cookie_value(&headers, "u8views_session"), Some("good"));
        assert_eq!(cookie_value(&headers, "b"), None);
        assert_eq!(cookie_value(&headers, "missing"), None);
    }

    #[test]
    fn csrf_tokens_belong_to_one_session() {
        assert_eq!(csrf_token("a"), csrf_token("a"));
        assert_ne!(csrf_token("a"), csrf_token("b"));
        assert_ne!(csrf_token("a"), "a");
    }

    #[test]
    fn tokens_are_url_safe_and_distinct() {
        let a = random_token(32).unwrap();
        let b = random_token(32).unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
