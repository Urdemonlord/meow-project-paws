//! Per-IP failed-auth rate limiting (A8, strategi 3 reel, temuan 012).
//!
//! The login endpoint had no application rate limit: fail2ban banned
//! Arya's own IP (114.10.4.235) on 1 Dec 2026 after 5x `POST
//! /api/login` 401 in 10 minutes. This limiter stops brute force in
//! the app itself, without banning the owner: 5 failed attempts per
//! 60 seconds per IP, the 6th is rejected with 429 and a `Retry-After`
//! delay, and a successful login clears the IP's failures.
//!
//! Only failures count. A successful login never locks anyone out,
//! and a different IP is never affected by another IP's failures.
//!
//! The client IP comes from `X-Real-IP` first: nginx overwrites that
//! header with `$remote_addr`, so it cannot be spoofed through the
//! proxy. Fallback is the last `X-Forwarded-For` entry (nginx appends
//! the real client IP there with `$proxy_add_x_forwarded_for`; any
//! client-supplied entries sit in front of it), then the socket peer.
//!
//! Headers are only trusted when the peer is loopback. The app binds
//! 127.0.0.1 only (main.rs), so live the only peer is nginx on
//! 127.0.0.1, and the headers it sets are its own `$remote_addr`.
//! If the bind ever changes so a remote peer can connect, the headers
//! are ignored and the peer IP is used instead, so a spoofed header
//! can never pick the bucket. A local process other than nginx can
//! still send a spoofed header over loopback; that is the local trust
//! boundary (single-tenant VPS), not something this function can tell
//! apart from nginx.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

/// Failed attempts allowed per IP inside one window (OWASP
/// Authentication Cheat Sheet starting point: 5 per minute per IP).
pub const MAX_FAILED_ATTEMPTS: usize = 5;
/// The window those attempts are counted in.
pub const WINDOW_SECS: u64 = 60;

/// In-memory failed-attempt buckets, one queue of timestamps per IP.
/// Timestamps older than the window are pruned on every use, so an
/// idle IP's bucket disappears instead of growing forever.
#[derive(Default)]
pub struct RateLimiter {
    attempts: HashMap<IpAddr, VecDeque<Instant>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop timestamps older than the window for one IP, and drop the
    /// IP's bucket entirely once nothing is left in it, so an idle IP
    /// does not keep an entry in the map forever.
    fn prune(&mut self, ip: IpAddr, now: Instant) {
        let cutoff = now - Duration::from_secs(WINDOW_SECS);
        let empty = match self.attempts.get_mut(&ip) {
            Some(queue) => {
                while queue.front().is_some_and(|t| *t <= cutoff) {
                    queue.pop_front();
                }
                queue.is_empty()
            }
            None => false,
        };
        if empty {
            self.attempts.remove(&ip);
        }
    }

    /// Check before auth. `Ok` means the attempt may proceed;
    /// `Err(retry_after_secs)` means the IP is over the limit, and
    /// the caller must answer 429. Checking never records anything.
    pub fn check(&mut self, ip: IpAddr, now: Instant) -> Result<(), u64> {
        self.prune(ip, now);
        let Some(queue) = self.attempts.get(&ip) else {
            return Ok(());
        };
        if queue.len() >= MAX_FAILED_ATTEMPTS {
            let oldest = queue.front().copied().unwrap_or(now);
            let retry_after = WINDOW_SECS
                .saturating_sub(now.duration_since(oldest).as_secs())
                .max(1);
            Err(retry_after)
        } else {
            Ok(())
        }
    }

    /// Record one failed login (unknown user or wrong password).
    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) {
        self.prune(ip, now);
        self.attempts.entry(ip).or_default().push_back(now);
    }

    /// A successful login clears the IP's failures.
    pub fn record_success(&mut self, ip: IpAddr) {
        self.attempts.remove(&ip);
    }
}

/// Phase 31: the same 5-failures-per-60s shape as `RateLimiter`,
/// but keyed by an opaque string instead of an IP. The runner
/// endpoints key it by the external agent's token hash (the hash,
/// never the raw token: the raw token must not sit in a map that
/// could be dumped), so one guessing client cannot burn another
/// agent's budget, and a stolen-token guesser gets 5 tries a
/// minute per hash. Same window, same semantics: only failures
/// count, a successful auth clears the key, an idle key's bucket
/// is pruned away.
#[derive(Default)]
pub struct KeyRateLimiter {
    attempts: HashMap<String, VecDeque<Instant>>,
}

impl KeyRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    fn prune(&mut self, key: &str, now: Instant) {
        let cutoff = now - Duration::from_secs(WINDOW_SECS);
        let empty = match self.attempts.get_mut(key) {
            Some(queue) => {
                while queue.front().is_some_and(|t| *t <= cutoff) {
                    queue.pop_front();
                }
                queue.is_empty()
            }
            None => false,
        };
        if empty {
            self.attempts.remove(key);
        }
    }

    /// Check before auth. `Ok` means the attempt may proceed;
    /// `Err(retry_after_secs)` means the key is over the limit.
    /// Checking never records anything.
    pub fn check(&mut self, key: &str, now: Instant) -> Result<(), u64> {
        self.prune(key, now);
        let Some(queue) = self.attempts.get(key) else {
            return Ok(());
        };
        if queue.len() >= MAX_FAILED_ATTEMPTS {
            let oldest = queue.front().copied().unwrap_or(now);
            let retry_after = WINDOW_SECS
                .saturating_sub(now.duration_since(oldest).as_secs())
                .max(1);
            Err(retry_after)
        } else {
            Ok(())
        }
    }

    /// Record one failed auth for this key.
    pub fn record_failure(&mut self, key: &str, now: Instant) {
        self.prune(key, now);
        self.attempts
            .entry(key.to_string())
            .or_default()
            .push_back(now);
    }

    /// A successful auth clears the key's failures.
    pub fn record_success(&mut self, key: &str) {
        self.attempts.remove(key);
    }
}

/// The IP to rate-limit a request by: `X-Real-IP` when present
/// (nginx sets it to the real client IP), else the last
/// `X-Forwarded-For` entry, else the socket peer. An unparsable
/// header value falls through to the next source. Headers are only
/// read when the peer is loopback (the local nginx); a remote peer's
/// headers are ignored and the peer IP is used, so a spoofed header
/// from outside can never choose the bucket.
pub fn client_ip(headers: &HeaderMap, peer: SocketAddr) -> IpAddr {
    if peer.ip().is_loopback() {
        if let Some(real) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return real;
        }
        if let Some(forwarded) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit(',').next())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return forwarded;
        }
    }
    peer.ip()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn ip(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, n))
    }

    fn peer(n: u8) -> SocketAddr {
        SocketAddr::new(ip(n), 52341)
    }

    /// The peer as the app sees it live: nginx on loopback.
    fn loopback_peer() -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 52341)
    }

    #[test]
    fn sixth_failure_in_a_minute_is_rejected() {
        let mut limiter = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            assert!(limiter.check(ip(1), now).is_ok());
            limiter.record_failure(ip(1), now);
        }
        let retry_after = limiter.check(ip(1), now).unwrap_err();
        assert!((1..=WINDOW_SECS).contains(&retry_after), "{retry_after}");
    }

    #[test]
    fn checking_alone_never_fills_the_bucket() {
        let mut limiter = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS + 2 {
            assert!(limiter.check(ip(1), now).is_ok());
        }
    }

    #[test]
    fn success_clears_the_bucket() {
        let mut limiter = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            limiter.record_failure(ip(1), now);
        }
        assert!(limiter.check(ip(1), now).is_err());
        limiter.record_success(ip(1));
        assert!(limiter.check(ip(1), now).is_ok());
    }

    #[test]
    fn another_ip_is_not_affected() {
        let mut limiter = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            limiter.record_failure(ip(1), now);
        }
        assert!(limiter.check(ip(1), now).is_err());
        assert!(limiter.check(ip(2), now).is_ok());
    }

    #[test]
    fn window_slides_after_sixty_seconds() {
        let mut limiter = RateLimiter::new();
        let start = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            limiter.record_failure(ip(1), start);
        }
        assert!(limiter.check(ip(1), start).is_err());
        let later = start + Duration::from_secs(WINDOW_SECS + 1);
        assert!(limiter.check(ip(1), later).is_ok());
    }

    #[test]
    fn idle_bucket_is_removed_after_window_slides() {
        let mut limiter = RateLimiter::new();
        let start = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            limiter.record_failure(ip(1), start);
        }
        assert_eq!(limiter.attempts.len(), 1);
        let later = start + Duration::from_secs(WINDOW_SECS + 1);
        assert!(limiter.check(ip(1), later).is_ok());
        assert!(
            limiter.attempts.is_empty(),
            "idle bucket must be removed, still has {} entries",
            limiter.attempts.len()
        );
    }

    #[test]
    fn check_alone_leaves_no_bucket_behind() {
        let mut limiter = RateLimiter::new();
        let now = Instant::now();
        assert!(limiter.check(ip(1), now).is_ok());
        assert!(
            limiter.attempts.is_empty(),
            "a read-only check must not create a bucket entry"
        );
    }

    #[test]
    fn client_ip_prefers_x_real_ip() {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", "198.51.100.7".parse().unwrap());
        headers.insert(
            "x-forwarded-for",
            "203.0.113.9, 198.51.100.7".parse().unwrap(),
        );
        assert_eq!(
            client_ip(&headers, loopback_peer()),
            "198.51.100.7".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn client_ip_takes_last_forwarded_entry_not_spoofed_first() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            "203.0.113.99, 198.51.100.7".parse().unwrap(),
        );
        assert_eq!(
            client_ip(&headers, loopback_peer()),
            "198.51.100.7".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn client_ip_ignores_spoofed_headers_from_non_loopback_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", "198.51.100.7".parse().unwrap());
        headers.insert(
            "x-forwarded-for",
            "203.0.113.99, 198.51.100.7".parse().unwrap(),
        );
        assert_eq!(client_ip(&headers, peer(50)), ip(50));
    }

    #[test]
    fn client_ip_trusts_headers_from_ipv6_loopback_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", "198.51.100.7".parse().unwrap());
        let peer = SocketAddr::new("::1".parse().unwrap(), 52341);
        assert_eq!(
            client_ip(&headers, peer),
            "198.51.100.7".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn client_ip_falls_back_to_peer() {
        assert_eq!(client_ip(&HeaderMap::new(), peer(5)), ip(5));
    }

    #[test]
    fn key_limiter_sixth_failure_is_rejected_and_other_key_unaffected() {
        let mut limiter = KeyRateLimiter::new();
        let now = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            assert!(limiter.check("hash-a", now).is_ok());
            limiter.record_failure("hash-a", now);
        }
        let retry_after = limiter.check("hash-a", now).unwrap_err();
        assert!((1..=WINDOW_SECS).contains(&retry_after), "{retry_after}");
        assert!(limiter.check("hash-b", now).is_ok());
    }

    #[test]
    fn key_limiter_success_clears_and_window_slides() {
        let mut limiter = KeyRateLimiter::new();
        let start = Instant::now();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            limiter.record_failure("hash-a", start);
        }
        assert!(limiter.check("hash-a", start).is_err());
        limiter.record_success("hash-a");
        assert!(limiter.check("hash-a", start).is_ok());
        for _ in 0..MAX_FAILED_ATTEMPTS {
            limiter.record_failure("hash-a", start);
        }
        assert!(limiter.check("hash-a", start).is_err());
        let later = start + Duration::from_secs(WINDOW_SECS + 1);
        assert!(limiter.check("hash-a", later).is_ok());
        assert!(
            limiter.attempts.is_empty(),
            "idle bucket must be removed, still has {} entries",
            limiter.attempts.len()
        );
    }
}
