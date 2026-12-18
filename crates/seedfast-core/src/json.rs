use jiff::Timestamp;
use serde_json::{Map, Value};

/// qBittorrent's "no estimate" ETA (100 days).
const ETA_INFINITE: u64 = 8_640_000;

/// Reads the loosely typed objects the engine sends, where a missing or
/// odd field means "unknown" rather than an error.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fields<'a>(pub &'a Map<String, Value>);

impl Fields<'_> {
    pub fn text(self, key: &str) -> String {
        self.0
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    pub fn count(self, key: &str) -> u64 {
        self.0.get(key).and_then(Value::as_u64).unwrap_or_default()
    }

    pub fn real(self, key: &str) -> f64 {
        self.0.get(key).and_then(Value::as_f64).unwrap_or_default()
    }

    pub fn flag(self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or_default()
    }

    /// `None` for the engine's "unknown" (a negative number).
    pub fn known(self, key: &str) -> Option<u64> {
        self.0.get(key).and_then(Value::as_u64)
    }

    pub fn known_real(self, key: &str) -> Option<f64> {
        self.0
            .get(key)
            .and_then(Value::as_f64)
            .filter(|value| *value >= 0.0)
    }

    /// A Unix time; `None` for 0 or -1, which the engine sends for "never".
    pub fn time(self, key: &str) -> Option<Timestamp> {
        self.0
            .get(key)
            .and_then(Value::as_i64)
            .filter(|secs| *secs > 0)
            .and_then(|secs| Timestamp::from_second(secs).ok())
    }

    /// Seconds left; `None` when the engine has no estimate.
    pub fn eta(self, key: &str) -> Option<u64> {
        self.known(key).filter(|eta| *eta < ETA_INFINITE)
    }

    /// A speed limit in bytes per second; `None` for unlimited (0 or -1).
    pub fn limit(self, key: &str) -> Option<u64> {
        self.known(key).filter(|limit| *limit > 0)
    }
}
