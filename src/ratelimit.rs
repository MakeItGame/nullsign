//! Per-address rate limits, kept in memory only.
//!
//! Addresses are never stored as they are: each one is turned into a keyed
//! hash with a random key that is made at start-up and never leaves memory,
//! so the table can't be turned back into addresses, not even from a memory
//! dump after a restart. IPv6 addresses are grouped by their /64 network,
//! which is what one home or school usually gets. Nothing here is logged.
//!
//! Each address gets a bucket of tokens that refills at a steady rate. The
//! limits are generous enough for a whole school class behind one address.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::{
    extract::{ConnectInfo, Request},
    http::{HeaderMap, HeaderName, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use sha2::Sha256;

/// Most addresses tracked by one limiter. Buckets that are full again are
/// dropped first; past that, new addresses are let through untracked rather
/// than locking everyone out.
const MAX_TRACKED: usize = 100_000;

/// How many requests an address may make at once, and how fast it earns
/// them back.
#[derive(Debug, Clone, Copy)]
pub struct Rate {
    pub burst: u32,
    pub every: Duration,
}

impl Rate {
    /// Every request to the JSON API.
    pub const API: Rate = Rate {
        burst: 300,
        every: Duration::from_millis(100),
    };
    /// Starting a sign-in. Each one holds a slot for two minutes.
    pub const SIGN_IN_START: Rate = Rate {
        burst: 60,
        every: Duration::from_secs(1),
    };
    /// Starting an account or a new passkey: one class at once, then six a
    /// minute.
    pub const SIGN_UP_START: Rate = Rate {
        burst: 40,
        every: Duration::from_secs(10),
    };
}

struct Bucket {
    tokens: f64,
    updated: Instant,
}

pub struct Limiter {
    rate: Rate,
    key: [u8; 32],
    table: Mutex<Table>,
}

struct Table {
    buckets: HashMap<[u8; 32], Bucket>,
    swept: Instant,
}

/// How often buckets that are full again are forgotten.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

impl Limiter {
    pub fn new(rate: Rate) -> Self {
        let key: [u8; 32] = crate::random_bytes();
        Self {
            rate,
            key,
            table: Mutex::new(Table {
                buckets: HashMap::new(),
                swept: Instant::now(),
            }),
        }
    }

    fn per_second(&self) -> f64 {
        1.0 / self.rate.every.as_secs_f64()
    }

    fn hash(&self, addr: IpAddr) -> [u8; 32] {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.key).expect("any key length");
        match addr {
            IpAddr::V4(v4) => mac.update(&v4.octets()),
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => mac.update(&v4.octets()),
                None => mac.update(&v6.octets()[..8]),
            },
        }
        mac.finalize().into_bytes().into()
    }

    /// Takes one token for `addr`. Returns how long to wait when there is none.
    pub fn check(&self, addr: IpAddr) -> Result<(), Duration> {
        self.check_at(addr, Instant::now())
    }

    pub fn check_at(&self, addr: IpAddr, now: Instant) -> Result<(), Duration> {
        let key = self.hash(addr);
        let burst = f64::from(self.rate.burst);
        let per_second = self.per_second();
        let mut table = self.table.lock().unwrap();
        let full_again = |b: &Bucket| {
            b.tokens + now.saturating_duration_since(b.updated).as_secs_f64() * per_second >= burst
        };
        if now.saturating_duration_since(table.swept) >= SWEEP_EVERY {
            table.buckets.retain(|_, b| !full_again(b));
            table.swept = now;
        }
        let buckets = &mut table.buckets;
        if !buckets.contains_key(&key) && buckets.len() >= MAX_TRACKED {
            buckets.retain(|_, b| !full_again(b));
            if buckets.len() >= MAX_TRACKED {
                return Ok(());
            }
        }
        let bucket = buckets.entry(key).or_insert(Bucket {
            tokens: burst,
            updated: now,
        });
        let earned = now.saturating_duration_since(bucket.updated).as_secs_f64() * per_second;
        bucket.tokens = (bucket.tokens + earned).min(burst);
        bucket.updated = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((1.0 - bucket.tokens) / per_second))
        }
    }
}

/// Where the visitor's address comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressSource {
    /// The connection's own address. Right when nothing sits in front.
    Connection,
    /// A header set by the reverse proxy or CDN in front. For a list such as
    /// `X-Forwarded-For`, `depth` picks the entry counted from the right: 1
    /// is the one the nearest proxy added, 2 the one before it.
    Header { name: HeaderName, depth: usize },
}

impl AddressSource {
    /// Reads `NULLSIGN_ADDRESS_HEADER` and `NULLSIGN_XFF_DEPTH` style values.
    /// An empty header name means the connection's address.
    pub fn parse(header: &str, depth: &str) -> Result<Self, String> {
        let header = header.trim();
        if header.is_empty() {
            return Ok(AddressSource::Connection);
        }
        let name = HeaderName::try_from(header)
            .map_err(|_| "NULLSIGN_ADDRESS_HEADER must be a header name".to_string())?;
        let depth = match depth.trim() {
            "" => 1,
            d => d
                .parse::<usize>()
                .ok()
                .filter(|d| (1..=10).contains(d))
                .ok_or("NULLSIGN_XFF_DEPTH must be a number from 1 to 10")?,
        };
        Ok(AddressSource::Header { name, depth })
    }

    pub fn describe(&self) -> String {
        match self {
            AddressSource::Connection => "the connection".to_string(),
            AddressSource::Header { name, depth } => {
                format!("{name} (entry {depth} from the right)")
            }
        }
    }
}

/// Finds the visitor's address, or `None` when it isn't known.
pub fn client_addr(
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    source: &AddressSource,
) -> Option<IpAddr> {
    match source {
        AddressSource::Connection => peer.map(|p| p.ip()),
        AddressSource::Header { name, depth } => {
            let entries: Vec<&str> = headers
                .get_all(name)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|v| v.split(','))
                .map(str::trim)
                .collect();
            let found = entries
                .len()
                .checked_sub(*depth)
                .and_then(|i| entries[i].parse::<IpAddr>().ok());
            if found.is_none() {
                warn_missing_once(name);
            }
            found.or(peer.map(|p| p.ip()))
        }
    }
}

/// Says once, without any address, that the configured header was missing,
/// because then everyone behind the proxy shares one limit.
fn warn_missing_once(name: &HeaderName) {
    static WARNED: AtomicBool = AtomicBool::new(false);
    if !WARNED.swap(true, Ordering::Relaxed) {
        crate::log_event(
            "ratelimit",
            &format!("warning header={name} missing or short, using the connection address"),
        );
    }
}

/// The response for a refused request. It never says anything about the
/// address.
fn too_many(wait: Duration) -> Response {
    let seconds = wait.as_secs().max(1);
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        axum::Json(json!({ "error": "slow_down" })),
    )
        .into_response();
    if let Ok(value) = seconds.to_string().parse() {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

/// Middleware that applies `limiter` to every request it wraps.
pub async fn limit(
    limiter: &Limiter,
    source: &AddressSource,
    request: Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    // Without any address (only in tests), everyone shares one bucket.
    let addr = client_addr(request.headers(), peer, source).unwrap_or(IpAddr::from([0, 0, 0, 0]));
    match limiter.check(addr) {
        Ok(()) => next.run(request).await,
        Err(wait) => too_many(wait),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn allows_a_burst_then_refills() {
        let limiter = Limiter::new(Rate {
            burst: 3,
            every: Duration::from_secs(1),
        });
        let now = Instant::now();
        let a = ip("192.0.2.1");
        for _ in 0..3 {
            assert!(limiter.check_at(a, now).is_ok());
        }
        assert!(limiter.check_at(a, now).is_err());
        // Another address has its own bucket.
        assert!(limiter.check_at(ip("192.0.2.2"), now).is_ok());
        // One token back after a second.
        assert!(limiter.check_at(a, now + Duration::from_secs(1)).is_ok());
        assert!(limiter.check_at(a, now + Duration::from_secs(1)).is_err());
    }

    #[test]
    fn forgets_addresses_once_their_bucket_is_full_again() {
        let limiter = Limiter::new(Rate {
            burst: 2,
            every: Duration::from_secs(1),
        });
        let now = Instant::now();
        assert!(limiter.check_at(ip("192.0.2.1"), now).is_ok());
        assert_eq!(limiter.table.lock().unwrap().buckets.len(), 1);
        // A later request from someone else triggers the sweep.
        let later = now + SWEEP_EVERY + Duration::from_secs(1);
        assert!(limiter.check_at(ip("192.0.2.2"), later).is_ok());
        assert_eq!(limiter.table.lock().unwrap().buckets.len(), 1);
    }

    #[test]
    fn groups_ipv6_by_network() {
        let limiter = Limiter::new(Rate {
            burst: 1,
            every: Duration::from_secs(60),
        });
        let now = Instant::now();
        assert!(limiter.check_at(ip("2001:db8:1:2::1"), now).is_ok());
        assert!(limiter.check_at(ip("2001:db8:1:2::99"), now).is_err());
        assert!(limiter.check_at(ip("2001:db8:1:3::1"), now).is_ok());
    }

    #[test]
    fn takes_the_address_from_the_configured_place() {
        let xff = |depth: &str| AddressSource::parse("X-Forwarded-For", depth).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            "203.0.113.9, 198.51.100.7".parse().unwrap(),
        );
        headers.insert("cf-connecting-ip", "192.0.2.44".parse().unwrap());
        let peer: SocketAddr = "172.17.0.1:5000".parse().unwrap();
        let peer = Some(peer);
        assert_eq!(
            client_addr(&headers, peer, &xff("1")),
            Some(ip("198.51.100.7"))
        );
        assert_eq!(
            client_addr(&headers, peer, &xff("2")),
            Some(ip("203.0.113.9"))
        );
        // Fewer entries than the depth: fall back to the connection.
        assert_eq!(
            client_addr(&headers, peer, &xff("3")),
            Some(ip("172.17.0.1"))
        );
        let cf = AddressSource::parse("CF-Connecting-IP", "").unwrap();
        assert_eq!(client_addr(&headers, peer, &cf), Some(ip("192.0.2.44")));
        let conn = AddressSource::parse("", "").unwrap();
        assert_eq!(client_addr(&headers, peer, &conn), Some(ip("172.17.0.1")));
        let mut junk = HeaderMap::new();
        junk.insert("x-forwarded-for", "not-an-address".parse().unwrap());
        assert_eq!(client_addr(&junk, peer, &xff("1")), Some(ip("172.17.0.1")));
        assert!(AddressSource::parse("X-Forwarded-For", "0").is_err());
        assert!(AddressSource::parse("bad header", "1").is_err());
    }
}
