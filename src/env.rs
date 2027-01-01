//! Process environment: the variables every binary reads (names: `env.example`), the environment kind, and the refusal to
//! start with development secrets outside development. Statics are read once, on first use; a binary calls
//! `ensure_safe_secrets()` first, so a missing or weak value stops it before anything else happens.

use std::env;
use std::net::SocketAddr;
use std::sync::LazyLock;

use percent_encoding::percent_decode_str;

const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:8080";

/// Where `mainserver` listens (`LISTEN_ADDR`, default 127.0.0.1:8080; Caddy proxies to it in production).
pub static LISTEN_ADDR: LazyLock<SocketAddr> = LazyLock::new(|| {
    env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| DEFAULT_LISTEN_ADDR.to_string())
        .parse()
        .expect("LISTEN_ADDR must be host:port")
});

/// What the services connect with: `DATABASE_APP_URL` (the DML-only role, `scripts/db/app_role.sql`) when set and not
/// empty, else `DATABASE_URL` (the owner of the schema, which also runs the migrations: `just migrate-up`).
pub static DATABASE_URL: LazyLock<String> =
    LazyLock::new(|| database_url(|name| env::var(name).ok()).expect("DATABASE_URL must be set"));

/// `ENVIRONMENT=development`: a laptop. Placeholder secrets are allowed, no Secure-only checks, local defaults.
pub static IS_DEVELOPMENT: LazyLock<bool> =
    LazyLock::new(|| is_development(env::var("ENVIRONMENT").ok().as_deref()));

/// The public host of this deployment (`SITE_HOST`; default `u8views.com`, staging: `staging.u8views.com`): the links and the code
/// to embed on the pages, the sitemaps. Caddy's address is in the Caddyfile of the target (`Caddyfile`, `Caddyfile.staging`).
pub fn site_host() -> &'static str {
    static HOST: LazyLock<String> = LazyLock::new(|| {
        parse_site_host(env::var("SITE_HOST").ok().as_deref())
            .expect("SITE_HOST must be a host name such as u8views.com")
    });
    &HOST
}

/// `https://` + `site_host()`, no trailing slash.
pub fn site_url() -> &'static str {
    static URL: LazyLock<String> = LazyLock::new(|| format!("https://{}", site_host()));
    &URL
}

const DEFAULT_SITE_HOST: &str = "u8views.com";

/// An unset or empty value means the default; anything but lower-case letters, digits, dots and hyphens is refused (the host ends up
/// in links and in the code the users paste into their READMEs).
pub fn parse_site_host(value: Option<&str>) -> Result<String, String> {
    let host = value.map(str::trim).filter(|host| !host.is_empty());
    let Some(host) = host else {
        return Ok(DEFAULT_SITE_HOST.to_owned());
    };
    let valid = host.contains('.')
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if valid {
        Ok(host.to_owned())
    } else {
        Err(format!("not a host name: {host:?}"))
    }
}

/// The GitHub OAuth application (`GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`), when both are set and not empty. Without it
/// sign-in answers 503 (development without an OAuth app); production refuses to start, see `weak_secrets`.
pub fn github_credentials(get: impl Fn(&str) -> Option<String>) -> Option<(String, String)> {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    Some((
        non_empty("GITHUB_CLIENT_ID")?,
        non_empty("GITHUB_CLIENT_SECRET")?,
    ))
}

/// The account that the development sign-in emulation signs in (`DEV_GITHUB_USER=login:id`, for example `octocat:583231`), only when
/// `environment` is development; anywhere else the variable is ignored (and `weak_secrets` refuses to start with it set). The id is
/// the numeric GitHub account id, the login a valid GitHub login. A malformed value gives `None`, never a guess.
pub fn dev_github_user(
    environment: Option<&str>,
    get: impl Fn(&str) -> Option<String>,
) -> Option<(String, String)> {
    if !is_development(environment) {
        return None;
    }
    let value = get("DEV_GITHUB_USER")?;
    let (login, id) = value.trim().split_once(':')?;
    let login_ok = (1..=39).contains(&login.len())
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !login.starts_with('-')
        && !login.ends_with('-');
    let id_ok = !id.is_empty() && id.len() <= 18 && id.chars().all(|c| c.is_ascii_digit());
    (login_ok && id_ok).then(|| (login.to_owned(), id.to_owned()))
}

/// Who may open `/admin`: the numeric GitHub ids in `ADMIN_GITHUB_IDS`, comma-separated. Anything but digits is dropped (an id,
/// not a login: a login can be released and taken by someone else). Empty or unset: nobody.
pub fn admin_github_ids(get: impl Fn(&str) -> Option<String>) -> Vec<String> {
    get("ADMIN_GITHUB_IDS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

/// `GITHUB_API_TOKEN`: an optional token without scopes: raises the rate limit of the README checks.
pub fn github_api_token(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    get("GITHUB_API_TOKEN").filter(|token| !token.trim().is_empty())
}

pub fn is_development(environment: Option<&str>) -> bool {
    environment == Some("development")
}

/// The connection URL for the services: `DATABASE_APP_URL` first, then `DATABASE_URL`.
pub fn database_url(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    get("DATABASE_APP_URL")
        .filter(|url| !url.trim().is_empty())
        .or_else(|| get("DATABASE_URL"))
}

// ─── Secrets: no development values outside development ───────────────────────

/// Fragments by which the values of `env.example` (and similar placeholders) are recognised and refused in production.
const PLACEHOLDER_MARKS: [&str; 5] = [
    "your_random",
    "change_me",
    "changeme",
    "local_password",
    "placeholder",
];
/// The minimum length of a secret (a random `openssl rand -hex 32` has 64).
const SECRET_MIN_CHARS: usize = 32;

/// What is wrong with the secrets of `environment`: variable names and reasons (never the values, they are not for logs).
/// `development` is not checked; any other value, an empty one or a typo included, is treated as production: refusing is the default.
pub fn weak_secrets(
    environment: Option<&str>,
    get: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    if is_development(environment) {
        return Vec::new();
    }
    let mut problems = Vec::new();

    // the sign-in emulation signs anybody in without GitHub: it must never be on outside development
    if get("DEV_GITHUB_USER").is_some_and(|value| !value.trim().is_empty()) {
        problems.push("DEV_GITHUB_USER: the sign-in emulation is for development only".to_string());
    }

    // the password of the URL the service connects with
    let (name, url) = match get("DATABASE_APP_URL").filter(|url| !url.trim().is_empty()) {
        Some(url) => ("DATABASE_APP_URL", url),
        None => ("DATABASE_URL", get("DATABASE_URL").unwrap_or_default()),
    };
    match url_password(&url) {
        None => problems.push(format!("{name}: empty, or no password in the URL")),
        Some(password) => {
            let lower = password.to_lowercase();
            if PLACEHOLDER_MARKS.iter().any(|mark| lower.contains(mark)) {
                problems.push(format!(
                    "{name}: a development value (placeholder password)"
                ));
            } else if password.chars().count() < SECRET_MIN_CHARS {
                problems.push(format!(
                    "{name}: password shorter than {SECRET_MIN_CHARS} characters"
                ));
            }
        }
    }

    // the GitHub OAuth application: its secret is a credential like the database password
    match get("GITHUB_CLIENT_SECRET").filter(|secret| !secret.trim().is_empty()) {
        None => problems.push("GITHUB_CLIENT_SECRET: empty or not set".to_string()),
        Some(secret) => {
            let lower = secret.to_lowercase();
            if PLACEHOLDER_MARKS.iter().any(|mark| lower.contains(mark)) {
                problems
                    .push("GITHUB_CLIENT_SECRET: a development value (placeholder)".to_string());
            } else if secret.chars().count() < SECRET_MIN_CHARS {
                problems.push(format!(
                    "GITHUB_CLIENT_SECRET: shorter than {SECRET_MIN_CHARS} characters"
                ));
            }
        }
    }
    if get("GITHUB_CLIENT_ID").is_none_or(|id| id.trim().is_empty()) {
        problems.push("GITHUB_CLIENT_ID: empty or not set".to_string());
    }
    problems
}

/// The password of `scheme://user:password@host/db`, if there is one, percent-decoded as sqlx does it: `%61` is one character.
fn url_password(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?']).next()?;
    let userinfo = authority.rsplit_once('@')?.0;
    let (_, password) = userinfo.split_once(':')?;
    Some(
        percent_decode_str(password)
            .decode_utf8_lossy()
            .into_owned(),
    )
}

/// Called first in every binary: outside development the service does not start with placeholders or short secrets
/// (CLAUDE.md, "Secrets"). Names the variables, never the values. Exit code 78 is EX_CONFIG.
pub fn ensure_safe_secrets() {
    let environment = env::var("ENVIRONMENT").ok();
    let problems = weak_secrets(environment.as_deref(), |name| env::var(name).ok());
    if problems.is_empty() {
        return;
    }
    eprintln!(
        "ENVIRONMENT={:?}: unsafe secrets, the service does not start:",
        environment.unwrap_or_default()
    );
    for problem in problems {
        eprintln!("  - {problem}");
    }
    eprintln!("  Generate values with: openssl rand -hex 32");
    std::process::exit(78);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const STRONG_URL: &str =
        "postgresql://u8views:0123456789abcdef0123456789abcdef@postgres:5432/u8views";
    const PLACEHOLDER_URL: &str =
        "postgresql://u8views:u8views_local_password@127.0.0.1:5432/u8views";

    const GITHUB_ID: (&str, &str) = ("GITHUB_CLIENT_ID", "Iv1.0123456789abcdef");
    const GITHUB_SECRET: (&str, &str) = (
        "GITHUB_CLIENT_SECRET",
        "0123456789abcdef0123456789abcdef01234567",
    );

    fn problems(environment: Option<&str>, vars: &[(&'static str, &str)]) -> Vec<String> {
        let vars: HashMap<_, _> = vars.iter().copied().collect();
        weak_secrets(environment, |name| vars.get(name).map(|v| v.to_string()))
    }

    #[test]
    fn only_development_is_development() {
        assert!(is_development(Some("development")));
        for other in [
            Some("production"),
            Some("staging"),
            Some("Development"),
            Some(""),
            None,
        ] {
            assert!(!is_development(other), "{other:?}");
        }
    }

    #[test]
    fn a_random_production_secret_passes() {
        assert!(
            problems(
                Some("production"),
                &[("DATABASE_URL", STRONG_URL), GITHUB_ID, GITHUB_SECRET]
            )
            .is_empty()
        );
    }

    #[test]
    fn development_is_not_checked_even_with_the_placeholder() {
        assert!(problems(Some("development"), &[("DATABASE_URL", PLACEHOLDER_URL)]).is_empty());
    }

    #[test]
    fn the_placeholder_is_refused_by_name_without_showing_the_value() {
        let found = problems(
            Some("production"),
            &[("DATABASE_URL", PLACEHOLDER_URL), GITHUB_ID, GITHUB_SECRET],
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("DATABASE_URL"));
        assert!(!found[0].contains("u8views_local_password"));
    }

    #[test]
    fn short_missing_and_passwordless_values_are_refused() {
        for url in [
            "postgresql://app:short@db/u8views",
            "postgresql://app@db/u8views",
            "",
        ] {
            assert_eq!(
                problems(
                    Some("production"),
                    &[("DATABASE_URL", url), GITHUB_ID, GITHUB_SECRET]
                )
                .len(),
                1,
                "{url:?}"
            );
        }
        // nothing set: the database URL, the GitHub secret and the GitHub id
        assert_eq!(problems(Some("production"), &[]).len(), 3);
    }

    #[test]
    fn the_password_is_checked_as_the_database_gets_it() {
        let check = |password: &str| {
            let url = format!("postgresql://app:{password}@db/u8views");
            problems(
                Some("production"),
                &[("DATABASE_URL", &url), GITHUB_ID, GITHUB_SECRET],
            )
        };
        // 11 characters written as 33
        assert!(check(&"%61".repeat(11))[0].contains("shorter than"));
        assert!(check("change%5Fme_0123456789abcdef0123456789abcdef")[0].contains("placeholder"));
        assert!(check(&"%61".repeat(32)).is_empty());
    }

    #[test]
    fn unset_or_mistyped_environment_counts_as_production() {
        for environment in [None, Some("prod"), Some("")] {
            assert_eq!(
                problems(
                    environment,
                    &[("DATABASE_URL", PLACEHOLDER_URL), GITHUB_ID, GITHUB_SECRET]
                )
                .len(),
                1,
                "{environment:?}"
            );
        }
    }

    #[test]
    fn the_app_role_url_wins_and_is_the_one_checked() {
        let strong_app = "postgresql://u8views_app:0123456789abcdef0123456789abcdef@db/u8views";
        let get = |vars: &'static [(&'static str, &'static str)]| {
            let vars: HashMap<_, _> = vars.iter().copied().collect();
            move |name: &str| vars.get(name).map(|v| v.to_string())
        };
        assert_eq!(
            database_url(get(&[
                ("DATABASE_URL", STRONG_URL),
                ("DATABASE_APP_URL", "postgresql://u8views_app:x@db/u8views")
            ]))
            .as_deref(),
            Some("postgresql://u8views_app:x@db/u8views")
        );
        // an empty value (as in env.example) means "not set"
        assert_eq!(
            database_url(get(&[
                ("DATABASE_URL", STRONG_URL),
                ("DATABASE_APP_URL", "")
            ]))
            .as_deref(),
            Some(STRONG_URL)
        );
        assert_eq!(database_url(get(&[])), None);
        // the weak app password is refused even when the owner URL is strong, and the strong app URL is enough
        assert_eq!(
            problems(
                Some("production"),
                &[
                    ("DATABASE_URL", STRONG_URL),
                    ("DATABASE_APP_URL", PLACEHOLDER_URL),
                    GITHUB_ID,
                    GITHUB_SECRET
                ]
            )[0]
            .split(':')
            .next(),
            Some("DATABASE_APP_URL")
        );
        assert!(
            problems(
                Some("production"),
                &[
                    ("DATABASE_URL", PLACEHOLDER_URL),
                    ("DATABASE_APP_URL", strong_app),
                    GITHUB_ID,
                    GITHUB_SECRET
                ]
            )
            .is_empty()
        );
    }

    #[test]
    fn the_github_secret_is_checked_outside_development_only() {
        let weak = |secret: &'static str| {
            problems(
                Some("production"),
                &[
                    ("DATABASE_URL", STRONG_URL),
                    GITHUB_ID,
                    ("GITHUB_CLIENT_SECRET", secret),
                ],
            )
        };
        assert_eq!(weak("short").len(), 1);
        assert_eq!(
            weak("your_random_secret_0123456789abcdef0123456789").len(),
            1
        );
        assert!(!weak("short")[0].contains("short\""));
        assert!(problems(Some("development"), &[]).is_empty());
    }

    #[test]
    fn admin_ids_are_numbers_only() {
        let get = |value: &'static str| move |_: &str| Some(value.to_owned());
        assert_eq!(
            admin_github_ids(get(" 583231, 42 ,,octocat,12x,7")),
            vec!["583231", "42", "7"]
        );
        assert!(admin_github_ids(get("")).is_empty());
        assert!(admin_github_ids(|_| None).is_empty());
    }

    #[test]
    fn api_token_must_not_be_blank() {
        assert_eq!(github_api_token(|_| Some("  ".to_owned())), None);
        assert_eq!(github_api_token(|_| None), None);
        assert_eq!(
            github_api_token(|_| Some("t".to_owned())),
            Some("t".to_owned())
        );
    }

    #[test]
    fn github_credentials_need_both_values() {
        let get = |id: &'static str, secret: &'static str| {
            move |name: &str| match name {
                "GITHUB_CLIENT_ID" => Some(id.to_string()),
                "GITHUB_CLIENT_SECRET" => Some(secret.to_string()),
                _ => None,
            }
        };
        assert_eq!(
            github_credentials(get("a", "b")),
            Some(("a".to_string(), "b".to_string()))
        );
        assert_eq!(github_credentials(get("a", "")), None);
        assert_eq!(github_credentials(get(" ", "b")), None);
    }

    #[test]
    fn the_emulated_user_is_read_in_development_only() {
        let get = |value: &'static str| {
            move |name: &str| (name == "DEV_GITHUB_USER").then(|| value.to_owned())
        };
        assert_eq!(
            dev_github_user(Some("development"), get(" octocat:583231 ")),
            Some(("octocat".to_owned(), "583231".to_owned()))
        );
        for environment in [None, Some(""), Some("production"), Some("staging")] {
            assert_eq!(
                dev_github_user(environment, get("octocat:583231")),
                None,
                "{environment:?}"
            );
        }
        assert_eq!(dev_github_user(Some("development"), |_| None), None);
    }

    #[test]
    fn a_malformed_emulated_user_is_ignored() {
        for value in [
            "",
            "octocat",
            "octocat:",
            ":583231",
            "octocat:58a",
            "octo cat:1",
            "-octocat:1",
            "octocat-:1",
            "octo/cat:1",
            "octocat:1:2",
            "a123456789a123456789a123456789a1234567890:1",
        ] {
            assert_eq!(
                dev_github_user(Some("development"), |_| Some(value.to_owned())),
                None,
                "{value:?}"
            );
        }
    }

    #[test]
    fn the_emulation_makes_production_refuse_to_start() {
        let problems = problems(
            Some("production"),
            &[
                ("DATABASE_URL", STRONG_URL),
                GITHUB_ID,
                GITHUB_SECRET,
                ("DEV_GITHUB_USER", "octocat:583231"),
            ],
        );
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].starts_with("DEV_GITHUB_USER"));
        assert!(!problems[0].contains("583231"));
    }

    #[test]
    fn password_is_taken_from_the_userinfo_only() {
        assert_eq!(
            url_password("postgresql://u:p@h:1/db").as_deref(),
            Some("p")
        );
        assert_eq!(
            url_password("postgresql://u:p@h/db?x=a:b@c").as_deref(),
            Some("p")
        );
        assert_eq!(url_password("postgresql://h/db"), None);
    }

    #[test]
    fn site_host_defaults_and_refuses_what_is_not_a_host() {
        assert_eq!(parse_site_host(None).unwrap(), "u8views.com");
        assert_eq!(parse_site_host(Some("  ")).unwrap(), "u8views.com");
        assert_eq!(
            parse_site_host(Some(" staging.u8views.com ")).unwrap(),
            "staging.u8views.com"
        );
        for bad in [
            "localhost",
            "https://u8views.com",
            "u8views.com/",
            "U8views.com",
            "a b.com",
            ".u8views.com",
            "u8views.com-",
            "x.com\"><script>",
        ] {
            assert!(parse_site_host(Some(bad)).is_err(), "{bad}");
        }
    }
}
