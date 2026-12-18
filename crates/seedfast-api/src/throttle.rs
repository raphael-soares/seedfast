use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Failed logins from one address before it is banned.
const MAX_FAILURES: u32 = 5;
/// How long a ban lasts, and how long a failure is remembered.
const BAN: Duration = Duration::from_secs(3600);

pub(crate) type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

struct Failures {
    count: u32,
    last: Instant,
}

/// Per-address login failure counting, as qBittorrent does it.
pub(crate) struct LoginThrottle {
    clock: Clock,
    failures: Mutex<HashMap<IpAddr, Failures>>,
}

impl LoginThrottle {
    pub(crate) fn new(clock: Clock) -> Self {
        Self {
            clock,
            failures: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn is_banned(&self, ip: IpAddr) -> bool {
        let now = (self.clock)();
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        match failures.get(&ip) {
            Some(entry) if now.saturating_duration_since(entry.last) >= BAN => {
                failures.remove(&ip);
                false
            }
            Some(entry) => entry.count >= MAX_FAILURES,
            None => false,
        }
    }

    pub(crate) fn record_failure(&self, ip: IpAddr) {
        let now = (self.clock)();
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        failures.retain(|_, entry| now.saturating_duration_since(entry.last) < BAN);
        let entry = failures.entry(ip).or_insert(Failures {
            count: 0,
            last: now,
        });
        entry.count = entry.count.saturating_add(1);
        entry.last = now;
    }

    pub(crate) fn record_success(&self, ip: IpAddr) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&ip);
    }
}
