//! GitHub OAuth, behind a trait so tests never touch the network. The flow is the web application flow with PKCE (S256):
//! authorize URL with an empty scope (public data only: the account id and login), then the code is exchanged for a token
//! and the token reads `GET /user`. The token is dropped right after; nothing of GitHub is stored but id and login.

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::percent_decode_str;
use serde::Deserialize;

use crate::guard::{ExchangeGate, Refused, is_authorization_code};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Who signed in: the stable numeric account id (as text, like `profiles.provider_user_id`) and the current login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubUser {
    pub id: String,
    pub login: String,
}

#[derive(Debug)]
pub struct GithubError(pub String);

impl std::fmt::Display for GithubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GithubError {}

pub trait GithubClient: Send + Sync {
    /// Where to send the browser; `None` when no OAuth application is configured.
    fn authorize_url(&self, state: &str, code_challenge: &str) -> Option<String>;

    /// Exchanges the callback `code` for a token and reads the account it belongs to.
    fn fetch_user<'a>(
        &'a self,
        code: &'a str,
        code_verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>>;
}

/// Stands in when `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET` are not set (development): sign-in answers 503.
pub struct Unconfigured;

impl GithubClient for Unconfigured {
    fn authorize_url(&self, _state: &str, _code_challenge: &str) -> Option<String> {
        None
    }

    fn fetch_user<'a>(
        &'a self,
        _code: &'a str,
        _code_verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        Box::pin(async { Err(GithubError("GitHub OAuth is not configured".to_string())) })
    }
}

/// Development only (`DEV_GITHUB_USER`, see `env::dev_github_user`): signs in a fixed account without GitHub. The authorize URL is the
/// callback itself, so the rest of the flow is the real one (the `state` and PKCE cookies, the profile, the session, the README
/// check, the referrer, the deletion check). Only the hop to GitHub is replaced; it does not test the code exchange.
pub struct DevGithubClient {
    user: GithubUser,
}

/// The `code` the emulation puts in the callback and accepts back.
const DEV_CODE: &str = "dev";

impl DevGithubClient {
    pub fn new(login: String, id: String) -> Self {
        Self {
            user: GithubUser { id, login },
        }
    }
}

impl GithubClient for DevGithubClient {
    fn authorize_url(&self, state: &str, _code_challenge: &str) -> Option<String> {
        Some(format!(
            "/oauth/callback/github?code={DEV_CODE}&state={state}"
        ))
    }

    fn fetch_user<'a>(
        &'a self,
        code: &'a str,
        _code_verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        Box::pin(async move {
            if code == DEV_CODE {
                Ok(self.user.clone())
            } else {
                Err(GithubError(
                    "not a code of the sign-in emulation".to_string(),
                ))
            }
        })
    }
}

pub struct HttpGithubClient {
    http: reqwest::Client,
    client_id: String,
    client_secret: String,
    /// at most a few exchanges at once, and a pause when GitHub fails (`guard`)
    gate: ExchangeGate,
}

impl HttpGithubClient {
    pub fn new(client_id: String, client_secret: String) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .user_agent("u8views")
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            http,
            client_id,
            client_secret,
            gate: ExchangeGate::default(),
        })
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct UserResponse {
    id: u64,
    login: String,
}

fn err(error: impl std::fmt::Display) -> GithubError {
    GithubError(error.to_string())
}

/// A failed exchange, and whether GitHub is to blame (it did not answer, failed or told us to slow down) rather than the code
/// (GitHub refused it): only the first kind makes the gate pause.
struct Failed {
    error: GithubError,
    github_in_trouble: bool,
}

impl From<reqwest::Error> for Failed {
    fn from(error: reqwest::Error) -> Self {
        // an error with a status is an answer: 4xx other than "too many" and "forbidden" says the request was wrong
        let github_in_trouble = error.status().is_none_or(|status| {
            status.is_server_error()
                || status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::FORBIDDEN
        });
        Self {
            error: err(error),
            github_in_trouble,
        }
    }
}

impl Failed {
    /// GitHub answered and the answer says the code is no good.
    fn refused(message: String) -> Self {
        Self {
            error: GithubError(message),
            github_in_trouble: false,
        }
    }
}

impl GithubClient for HttpGithubClient {
    fn authorize_url(&self, state: &str, code_challenge: &str) -> Option<String> {
        // client id, state and challenge are URL-safe (state and challenge are base64url; the id is [A-Za-z0-9.])
        Some(format!(
            "https://github.com/login/oauth/authorize?client_id={}&state={state}&code_challenge={code_challenge}&code_challenge_method=S256",
            self.client_id
        ))
    }

    fn fetch_user<'a>(
        &'a self,
        code: &'a str,
        code_verifier: &'a str,
    ) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        Box::pin(async move {
            // a code that cannot be GitHub's costs GitHub nothing: no request
            if !is_authorization_code(code) {
                return Err(GithubError("not an authorization code".to_owned()));
            }
            let exchange = self.gate.enter(Instant::now()).map_err(|refused| {
                GithubError(match refused {
                    Refused::Busy => "too many sign-ins in progress".to_owned(),
                    Refused::Paused => "GitHub is not answering: sign-ins are paused".to_owned(),
                })
            })?;
            let result = self.exchange(code, code_verifier).await;
            exchange.finish(
                Instant::now(),
                result.as_ref().err().is_some_and(|f| f.github_in_trouble),
            );
            result.map_err(|failed| failed.error)
        })
    }
}

impl HttpGithubClient {
    /// The two requests of the sign-in: the code for a token, the token for the account.
    async fn exchange(&self, code: &str, code_verifier: &str) -> Result<GithubUser, Failed> {
        let token: TokenResponse = self
            .http
            .post("https://github.com/login/oauth/access_token")
            .header("Accept", "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("code", code),
                ("code_verifier", code_verifier),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let access_token = token.access_token.ok_or_else(|| {
            Failed::refused(format!(
                "no access token: {}",
                token.error.unwrap_or_default()
            ))
        })?;

        let user: UserResponse = self
            .http
            .get("https://api.github.com/user")
            .header("Accept", "application/vnd.github+json")
            .bearer_auth(access_token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(GithubUser {
            id: user.id.to_string(),
            login: user.login,
        })
    }
}

// ─── The profile README (docs/decisions.md, "README checks and the guide") ───────────────────────────────────

/// What GitHub says about `login/login`, the repository whose README is shown on the profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileReadme {
    /// there is no repository named like the account
    RepoMissing,
    /// the repository exists, but has no README; where a new one would go, when GitHub says
    NoReadme(Option<ReadmePlace>),
    Text(Readme),
}

impl ProfileReadme {
    pub fn place(&self) -> Option<&ReadmePlace> {
        match self {
            Self::Text(readme) => readme.place.as_ref(),
            Self::NoReadme(place) => place.as_ref(),
            Self::RepoMissing => None,
        }
    }
}

/// Where the README is, for the link to GitHub's editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadmePlace {
    /// the default branch of the repository
    pub branch: String,
    /// the file (`README.md`, `readme.md`, `.github/README.md`); `None`: there is no README
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readme {
    pub text: String,
    pub place: Option<ReadmePlace>,
}

/// A text from an unknown place.
impl From<&str> for Readme {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            place: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// the API limit is used up: stop asking; `retry_after` is how long GitHub says to wait, when it says
    RateLimited { retry_after: Option<Duration> },
    /// GitHub does not accept `GITHUB_API_TOKEN` (expired or revoked) and then answers nothing, not even about public data: stop
    /// asking, no profile is to blame
    TokenRefused,
    /// anything else (network, 5xx, an unexpected status): this profile is retried later
    Other(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RateLimited { .. } => f.write_str("GitHub API rate limit"),
            Self::TokenRefused => f.write_str("GitHub refused GITHUB_API_TOKEN (HTTP 401)"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ProbeError {}

/// Reads the public README of a profile, behind a trait so tests never touch the network.
pub trait ReadmeSource: Send + Sync {
    fn fetch<'a>(&'a self, login: &'a str) -> BoxFuture<'a, Result<ProfileReadme, ProbeError>>;
}

/// Stands in where no GitHub client is wanted (tests, a deployment that must not call GitHub): every look fails, so the
/// profile keeps its state and nothing is stored.
pub struct NoReadmeSource;

impl ReadmeSource for NoReadmeSource {
    fn fetch<'a>(&'a self, _login: &'a str) -> BoxFuture<'a, Result<ProfileReadme, ProbeError>> {
        Box::pin(async { Err(ProbeError::Other("README checks are off".to_owned())) })
    }
}

/// How much of an answer is read: a hostile one must not fill the memory. GitHub sends the text of files up to 1 MB, in
/// base64, which makes it a third longer.
const ANSWER_MAX_BYTES: usize = 2 << 20;

/// `GET /repos/{owner}/{repo}/readme`, what we need of it.
#[derive(Deserialize)]
struct ReadmeFile {
    /// the file in the repository
    path: String,
    /// the address of the file in the API; it ends with `?ref=` and the branch
    url: String,
    /// `base64`, or `none` for a file over 1 MB, which comes without its text
    encoding: String,
    /// base64 in lines
    content: String,
}

/// The README in an answer of the API. An error is not "no counter": the profile keeps its state and is looked at again later.
fn parse_readme(body: &[u8]) -> Result<Readme, ProbeError> {
    let bad = |what: &str| ProbeError::Other(format!("readme: {what}"));
    let file: ReadmeFile =
        serde_json::from_slice(body).map_err(|_| bad("not the expected JSON"))?;
    if file.encoding != "base64" {
        return Err(bad("too big, GitHub did not send the text"));
    }
    let base64: String = file.content.split_ascii_whitespace().collect();
    let text = STANDARD
        .decode(base64)
        .map_err(|_| bad("the text is not base64"))?;
    let branch = file
        .url
        .rsplit_once("?ref=")
        .map(|(_, branch)| percent_decode_str(branch).decode_utf8_lossy().into_owned())
        .filter(|branch| is_storable(branch));
    let place = branch
        .filter(|_| is_storable(&file.path))
        .map(|branch| ReadmePlace {
            branch,
            path: Some(file.path),
        });
    Ok(Readme {
        text: String::from_utf8_lossy(&text).into_owned(),
        place,
    })
}

/// PostgreSQL has no text with a NUL in it.
fn is_storable(name: &str) -> bool {
    !name.is_empty() && !name.contains('\0')
}

/// `GET /repos/{owner}/{repo}`, what we need of it.
#[derive(Deserialize)]
struct Repository {
    default_branch: String,
}

/// Where a README would go in a repository without one. It is only for a link, so an unexpected answer is no error.
fn parse_repository(body: &[u8]) -> Option<ReadmePlace> {
    let repository: Repository = serde_json::from_slice(body).ok()?;
    is_storable(&repository.default_branch).then_some(ReadmePlace {
        branch: repository.default_branch,
        path: None,
    })
}

async fn read_body(mut response: reqwest::Response) -> Result<Vec<u8>, ProbeError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| ProbeError::Other(error.to_string()))?
    {
        body.extend_from_slice(&chunk);
        if body.len() > ANSWER_MAX_BYTES {
            return Err(ProbeError::Other("the answer is too big".to_owned()));
        }
    }
    Ok(body)
}

/// A GitHub login is letters, digits and hyphens; anything else never reaches a URL.
pub(crate) fn is_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 255
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub struct HttpReadmeSource {
    http: reqwest::Client,
    /// `GITHUB_API_TOKEN`: a token without any scope, only to raise the rate limit from 60 to 5000 requests an hour
    token: Option<String>,
}

impl HttpReadmeSource {
    pub fn new(token: Option<String>) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .user_agent("u8views")
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self { http, token })
    }

    fn get(&self, url: &str, accept: &str) -> reqwest::RequestBuilder {
        let request = self.http.get(url).header("Accept", accept);
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }
}

/// `Err` for a response that says "stop" (the limit), otherwise the status for the caller to interpret.
pub(crate) fn rate_limited(response: &reqwest::Response) -> Option<ProbeError> {
    let status = response.status();
    if status != reqwest::StatusCode::FORBIDDEN && status != reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return None;
    }
    let header = |name: &str| response.headers().get(name)?.to_str().ok();
    let exhausted = status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || header("x-ratelimit-remaining") == Some("0")
        || header("retry-after").is_some();
    exhausted.then(|| ProbeError::RateLimited {
        retry_after: header("retry-after")
            .and_then(|seconds| seconds.parse().ok())
            .map(Duration::from_secs),
    })
}

/// `Err` for a response after which no other profile is worth asking about: the limit, or a token GitHub does not accept.
fn refused(response: &reqwest::Response) -> Option<ProbeError> {
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Some(ProbeError::TokenRefused);
    }
    rate_limited(response)
}

impl ReadmeSource for HttpReadmeSource {
    fn fetch<'a>(&'a self, login: &'a str) -> BoxFuture<'a, Result<ProfileReadme, ProbeError>> {
        Box::pin(async move {
            if !is_login(login) {
                return Err(ProbeError::Other(format!("not a login: {login:?}")));
            }
            let other = |error: reqwest::Error| ProbeError::Other(error.to_string());

            let readme_url = format!("https://api.github.com/repos/{login}/{login}/readme");
            let response = self
                .get(&readme_url, "application/vnd.github+json")
                .send()
                .await
                .map_err(other)?;
            if let Some(error) = refused(&response) {
                return Err(error);
            }
            match response.status() {
                status if status.is_success() => {
                    parse_readme(&read_body(response).await?).map(ProfileReadme::Text)
                }
                reqwest::StatusCode::NOT_FOUND => {
                    // no README, or no repository: ask the repository itself
                    let repo_url = format!("https://api.github.com/repos/{login}/{login}");
                    let repo = self
                        .get(&repo_url, "application/vnd.github+json")
                        .send()
                        .await
                        .map_err(other)?;
                    if let Some(error) = refused(&repo) {
                        return Err(error);
                    }
                    match repo.status() {
                        status if status.is_success() => Ok(ProfileReadme::NoReadme(
                            parse_repository(&read_body(repo).await?),
                        )),
                        reqwest::StatusCode::NOT_FOUND => Ok(ProfileReadme::RepoMissing),
                        status => Err(ProbeError::Other(format!("repository: HTTP {status}"))),
                    }
                }
                status => Err(ProbeError::Other(format!("readme: HTTP {status}"))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_made_up_code_is_refused_before_any_request_is_made() {
        let client = HttpGithubClient::new("id".to_owned(), "secret".to_owned()).unwrap();
        for code in ["", "dev", "a b", "x=1&code=2", "../../x", &"a".repeat(100)] {
            let refused = client.fetch_user(code, "verifier").await.unwrap_err();
            // not a network error: the request was never built
            assert_eq!(refused.to_string(), "not an authorization code", "{code:?}");
        }
    }

    #[test]
    fn a_refused_token_and_the_limit_stop_the_checks_and_other_failures_do_not() {
        let refusal = |status: u16, header: Option<(&str, &str)>| {
            let mut response = axum::http::Response::builder().status(status);
            if let Some((name, value)) = header {
                response = response.header(name, value);
            }
            refused(&reqwest::Response::from(response.body("").unwrap()))
        };
        assert_eq!(refusal(401, None), Some(ProbeError::TokenRefused));
        assert_eq!(
            refusal(403, Some(("x-ratelimit-remaining", "0"))),
            Some(ProbeError::RateLimited { retry_after: None })
        );
        assert_eq!(
            refusal(429, Some(("retry-after", "30"))),
            Some(ProbeError::RateLimited {
                retry_after: Some(Duration::from_secs(30))
            })
        );
        // one blocked repository, a missing one, a failure of GitHub: only that profile
        for status in [200, 403, 404, 451, 500] {
            assert_eq!(refusal(status, None), None, "{status}");
        }
    }

    #[test]
    fn the_readme_comes_with_its_branch_and_its_file() {
        let answer = |url: &str, encoding: &str, content: &str| {
            let json = serde_json::json!({
                "path": "docs/readme.md", "url": url, "encoding": encoding, "content": content,
            });
            parse_readme(json.to_string().as_bytes())
        };
        let url = |branch: &str| {
            format!("https://api.github.com/repos/a/a/contents/README.md?ref={branch}")
        };
        // base64 comes in lines
        let readme = answer(&url("master"), "base64", "IyBo\naQ==\n").unwrap();
        assert_eq!(readme.text, "# hi");
        let place = |branch: &str| {
            Some(ReadmePlace {
                branch: branch.to_owned(),
                path: Some("docs/readme.md".to_owned()),
            })
        };
        assert_eq!(readme.place, place("master"));
        for (encoded, branch) in [
            ("my%2Fmain", "my/main"),
            ("my/main", "my/main"),
            ("a%23b", "a#b"),
        ] {
            let readme = answer(&url(encoded), "base64", "").unwrap();
            assert_eq!(readme.place, place(branch));
        }
        // the place is only for a link: without it the README still counts
        for unknown in [url(""), url("a%00"), "https://api.github.com/x".to_owned()] {
            assert_eq!(answer(&unknown, "base64", "aGk=").unwrap(), "hi".into());
        }
        // no text is an error, not a README without the counter
        assert!(answer(&url("main"), "none", "").is_err());
        assert!(answer(&url("main"), "base64", "%%%").is_err());
        assert!(parse_readme(b"# hi").is_err());
    }

    #[test]
    fn a_repository_without_a_readme_says_where_a_new_one_goes() {
        assert_eq!(
            parse_repository(br#"{"name": "a", "default_branch": "master"}"#),
            Some(ReadmePlace {
                branch: "master".to_owned(),
                path: None
            })
        );
        for odd in [
            &b"{}"[..],
            b"# hi",
            br#"{"default_branch": ""}"#,
            br#"{"default_branch": "a\u0000"}"#,
        ] {
            assert_eq!(parse_repository(odd), None);
        }
    }

    #[test]
    fn logins_are_checked_before_they_reach_a_url() {
        assert!(is_login("octocat"));
        assert!(is_login("a-b-c9"));
        assert!(!is_login(".."));
        assert!(!is_login("a.b"));
        assert!(!is_login(""));
        assert!(!is_login("a/b"));
        assert!(!is_login("a b"));
        assert!(!is_login("a?x=1"));
        assert!(!is_login("../x"));
    }
}
