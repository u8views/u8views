//! Keeps the sign-in from being used to hammer GitHub. The callback of the OAuth flow sends a request to GitHub for every
//! `code` it is given, and anybody can walk the flow (the cookie with `state` is handed to everybody), so an attacker can make
//! this server send thousands of doomed code exchanges with our client id and secret, until GitHub limits the application and
//! nobody can log in. Three layers, from the outside in:
//!
//! 1. `RateLimiter`: a few requests a minute for one client address (the sign-in routes only).
//! 2. `is_authorization_code`: a `code` that cannot be GitHub's is refused without a request.
//! 3. `ExchangeGate`: a cap on the exchanges in flight, and a pause when GitHub itself is in trouble. An answer that says "this
//!    code is not good" is not trouble (an attacker could cause it at will), a timeout, a 5xx or a limit is.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};

use axum::http::HeaderMap;
use time::{Duration, OffsetDateTime};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

// ─── 1. per client ────────────────────────────────────────────────────────────

/// Requests of the sign-in routes allowed to one client address in one window.
pub const OAUTH_REQUESTS_PER_WINDOW: u32 = 20;
/// The window of `OAUTH_REQUESTS_PER_WINDOW`; also what `Retry-After` tells.
pub const OAUTH_WINDOW: Duration = Duration::minutes(1);

/// How many clients the limiter remembers. Past it, old windows are dropped first and, when that is not enough, a new client is
/// let through unrecorded: the memory of the server matters more than the limit of a flood from that many addresses (the gate
/// below still protects GitHub).
const MAX_CLIENTS: usize = 100_000;

/// A fixed-window counter per key (a client address), the time passed in so a test needs no sleep. Clones share the counters.
#[derive(Clone)]
pub struct RateLimiter {
    limit: u32,
    window: Duration,
    hits: Arc<Mutex<HashMap<String, (OffsetDateTime, u32)>>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new(OAUTH_REQUESTS_PER_WINDOW, OAUTH_WINDOW)
    }
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            hits: Arc::default(),
        }
    }

    pub fn window_seconds(&self) -> i64 {
        self.window.whole_seconds()
    }

    /// Counts a request of `key` at `now`; `false`: that is over the limit (the request is not served).
    pub fn allow(&self, key: &str, now: OffsetDateTime) -> bool {
        let Ok(mut hits) = self.hits.lock() else {
            return true;
        };
        if hits.len() >= MAX_CLIENTS && !hits.contains_key(key) {
            hits.retain(|_, (start, _)| now - *start < self.window);
            if hits.len() >= MAX_CLIENTS {
                return true;
            }
        }
        let entry = hits.entry(key.to_owned()).or_insert((now, 0));
        // a window that has run out (or a clock that went back) starts again
        if now < entry.0 || now - entry.0 >= self.window {
            *entry = (now, 0);
        }
        entry.1 = entry.1.saturating_add(1);
        entry.1 <= self.limit
    }
}

/// The client of a request as the limiter knows it: the address that our reverse proxy (Caddy) appended to `X-Forwarded-For`,
/// the last one (the ones before it are whatever the client wrote). An IPv6 address counts as its /64, the smallest network an
/// ISP gives out, or one machine would be a million clients. No usable header (a request that did not come through the proxy):
/// one shared key.
pub fn client_key(headers: &HeaderMap) -> String {
    let forwarded = headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit(',').next())
        .and_then(|value| value.trim().parse::<IpAddr>().ok());
    match forwarded {
        Some(IpAddr::V4(address)) => address.to_string(),
        Some(IpAddr::V6(address)) => {
            let segments = address.segments();
            format!(
                "{:x}:{:x}:{:x}:{:x}::/64",
                segments[0], segments[1], segments[2], segments[3]
            )
        }
        None => "unknown".to_owned(),
    }
}

// ─── 2. the shape of a code ───────────────────────────────────────────────────

/// Whether `code` can be an authorization code of GitHub (a short string of letters and digits). A cheap filter, not a proof: it
/// only spares GitHub the requests that are obviously made up.
pub fn is_authorization_code(code: &str) -> bool {
    (8..=64).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ─── 3. the exchanges in flight ───────────────────────────────────────────────

/// Why an exchange was not started.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// the cap on the exchanges in flight is reached
    Busy,
    /// GitHub has just failed several times in a row: wait
    Paused,
}

struct Trouble {
    /// failures in a row that were not our visitors' fault
    streak: u32,
    paused_until: Option<Instant>,
}

/// At most `max_in_flight` exchanges with GitHub at once (an excess is refused at once, not queued: a queue is what an attacker
/// wants), and after `trip_after` failures of GitHub in a row no exchange for `pause`. Clones share the state.
#[derive(Clone)]
pub struct ExchangeGate {
    permits: Arc<Semaphore>,
    trouble: Arc<Mutex<Trouble>>,
    trip_after: u32,
    pause: StdDuration,
}

impl Default for ExchangeGate {
    fn default() -> Self {
        Self::new(10, 5, StdDuration::from_secs(30))
    }
}

/// An exchange that was let in; report how it went with `finish`. Dropped without it, the exchange counts as neither.
pub struct Exchange {
    gate: ExchangeGate,
    _permit: OwnedSemaphorePermit,
}

impl ExchangeGate {
    pub fn new(max_in_flight: usize, trip_after: u32, pause: StdDuration) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(max_in_flight)),
            trouble: Arc::new(Mutex::new(Trouble {
                streak: 0,
                paused_until: None,
            })),
            trip_after,
            pause,
        }
    }

    pub fn enter(&self, now: Instant) -> Result<Exchange, Refused> {
        if let Ok(trouble) = self.trouble.lock()
            && trouble.paused_until.is_some_and(|until| now < until)
        {
            return Err(Refused::Paused);
        }
        let permit = self
            .permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| Refused::Busy)?;
        Ok(Exchange {
            gate: self.clone(),
            _permit: permit,
        })
    }
}

impl Exchange {
    /// `github_in_trouble`: GitHub did not answer, answered with a server error or said we are asking too much. A code that GitHub
    /// refuses is not that.
    pub fn finish(self, now: Instant, github_in_trouble: bool) {
        let Ok(mut trouble) = self.gate.trouble.lock() else {
            return;
        };
        if !github_in_trouble {
            trouble.streak = 0;
            return;
        }
        trouble.streak += 1;
        if trouble.streak >= self.gate.trip_after {
            trouble.streak = 0;
            trouble.paused_until = Some(now + self.gate.pause);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn at(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::seconds(seconds)
    }

    #[test]
    fn a_client_gets_its_share_per_window_and_not_one_request_more() {
        let limiter = RateLimiter::new(3, Duration::seconds(60));
        for _ in 0..3 {
            assert!(limiter.allow("1.2.3.4", at(0)));
        }
        assert!(!limiter.allow("1.2.3.4", at(1)));
        assert!(!limiter.allow("1.2.3.4", at(59)));
        // another client is not affected, and the first one starts again with the next window
        assert!(limiter.allow("5.6.7.8", at(1)));
        assert!(limiter.allow("1.2.3.4", at(60)));
        // a clock that went back opens a new window instead of locking the client out
        assert!(limiter.allow("5.6.7.8", at(-500)));
        assert_eq!(limiter.window_seconds(), 60);
    }

    #[test]
    fn the_limiter_does_not_grow_without_bound() {
        let limiter = RateLimiter::new(1, Duration::seconds(60));
        for client in 0..MAX_CLIENTS {
            assert!(limiter.allow(&format!("c{client}"), at(0)));
        }
        // full of live windows: a newcomer is let through unrecorded, nothing is added
        assert!(limiter.allow("newcomer", at(1)));
        assert!(limiter.allow("newcomer", at(1)));
        assert_eq!(limiter.hits.lock().unwrap().len(), MAX_CLIENTS);
        // once the windows have run out they are dropped to make room
        assert!(limiter.allow("newcomer", at(120)));
        assert!(limiter.hits.lock().unwrap().len() <= 2);
    }

    #[test]
    fn the_client_is_the_address_our_proxy_appended() {
        let key = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("x-forwarded-for", HeaderValue::from_str(value).unwrap());
            client_key(&headers)
        };
        assert_eq!(key("203.0.113.9"), "203.0.113.9");
        // what the client wrote before is not trusted: the proxy's entry is the last
        assert_eq!(key("10.0.0.1, 198.51.100.7, 203.0.113.9"), "203.0.113.9");
        // an IPv6 client is its /64
        assert_eq!(
            key("2001:db8:1:2:aaaa:bbbb:cccc:dddd"),
            key("2001:db8:1:2::1")
        );
        assert_ne!(key("2001:db8:1:2::1"), key("2001:db8:1:3::1"));
        assert_eq!(key("2001:db8:1:2::1"), "2001:db8:1:2::/64");
        // garbage and a missing header are one shared key
        assert_eq!(key("not an address"), "unknown");
        assert_eq!(client_key(&HeaderMap::new()), "unknown");
    }

    #[test]
    fn only_a_short_string_of_letters_and_digits_can_be_a_code() {
        assert!(is_authorization_code("a1b2c3d4e5f6a7b8c9d0"));
        assert!(is_authorization_code("Ab-_9Z0123"));
        for bad in [
            "",
            "dev",
            "short",
            "has space in it",
            "semi;colon&x=1",
            "../../etc/passwd",
            &"a".repeat(65),
            "кирилиця1234",
        ] {
            assert!(!is_authorization_code(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_gate_caps_the_exchanges_in_flight_and_does_not_queue() {
        let gate = ExchangeGate::new(2, 5, StdDuration::from_secs(30));
        let now = Instant::now();
        let first = gate.enter(now).unwrap();
        let _second = gate.enter(now).unwrap();
        assert_eq!(gate.enter(now).err(), Some(Refused::Busy));
        first.finish(now, false);
        assert!(
            gate.enter(now).is_ok(),
            "a finished exchange frees its place"
        );
    }

    #[test]
    fn github_failing_in_a_row_pauses_the_exchanges_and_a_refused_code_does_not() {
        let gate = ExchangeGate::new(10, 3, StdDuration::from_secs(30));
        let start = Instant::now();
        // codes that GitHub refuses, any number of them: not trouble
        for _ in 0..50 {
            gate.enter(start).unwrap().finish(start, false);
        }
        // two failures of GitHub, a good answer, two more: the streak was broken, no pause
        for outage in [true, true, false, true, true] {
            gate.enter(start).unwrap().finish(start, outage);
        }
        // (the last two failures are still a streak of two: one good answer clears it)
        gate.enter(start).unwrap().finish(start, false);
        // three in a row: paused for 30 seconds, then open again
        for _ in 0..3 {
            gate.enter(start).unwrap().finish(start, true);
        }
        assert_eq!(gate.enter(start).err(), Some(Refused::Paused));
        assert_eq!(
            gate.enter(start + StdDuration::from_secs(29)).err(),
            Some(Refused::Paused)
        );
        assert!(gate.enter(start + StdDuration::from_secs(31)).is_ok());
    }
}
