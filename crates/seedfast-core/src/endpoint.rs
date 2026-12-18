//! Where the engine's Web API answers.

use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Endpoint {
    pub url: String,
    pub username: String,
}

impl Default for Endpoint {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:8080".into(),
            username: "admin".into(),
        }
    }
}

impl Endpoint {
    /// The URL without a trailing slash.
    #[must_use]
    pub fn base(&self) -> &str {
        self.url.trim().trim_end_matches('/')
    }

    /// Whether the engine runs on this machine, so it shares its filesystem.
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        let rest = self
            .base()
            .split_once("://")
            .map_or(self.base(), |(_, rest)| rest);
        let authority = rest.split('/').next().unwrap_or_default();
        let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        let host = if let Some(bracketed) = authority.strip_prefix('[') {
            bracketed.split(']').next().unwrap_or_default()
        } else {
            authority.split(':').next().unwrap_or_default()
        };
        host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str) -> Endpoint {
        Endpoint {
            url: url.into(),
            username: String::new(),
        }
    }

    #[test]
    fn loopback_hosts() {
        for url in [
            "http://127.0.0.1:8080",
            "http://127.4.5.6",
            "http://localhost:8080/",
            "https://LOCALHOST",
            "http://[::1]:8080",
        ] {
            assert!(at(url).is_loopback(), "{url}");
        }
    }

    #[test]
    fn remote_hosts() {
        for url in [
            "http://192.168.1.10:8080",
            "https://seedbox.example.com",
            "http://[fe80::1]:8080",
            "http://localhost.example.com",
        ] {
            assert!(!at(url).is_loopback(), "{url}");
        }
    }
}
