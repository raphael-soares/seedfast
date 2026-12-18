use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ureq::http::Response;
use ureq::{Body, RequestBuilder};

use super::ApiError;
use crate::endpoint::Endpoint;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const LOGIN: &str = "/api/v2/auth/login";
const MIN_MAJOR: u32 = 5;

/// A signed-in connection to one engine. Blocking: run it off the UI thread.
pub struct Session {
    agent: ureq::Agent,
    base: String,
    username: String,
    password: Option<String>,
    cookie: Mutex<Option<String>>,
    version: String,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("base", &self.base)
            .field("username", &self.username)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

enum Payload<'a> {
    None,
    Form(&'a [(&'a str, &'a str)]),
    Multipart {
        content_type: &'a str,
        body: &'a [u8],
    },
}

impl Session {
    /// Signs in (unless `password` is `None`, for an engine that skips
    /// authentication on localhost) and checks the engine is 5.0 or newer.
    ///
    /// # Errors
    /// What failed, in words the connection screen can show.
    pub fn connect(endpoint: &Endpoint, password: Option<&str>) -> Result<Self, ApiError> {
        let mut session = Self {
            agent: agent(),
            base: endpoint.base().to_owned(),
            username: endpoint.username.clone(),
            password: password.map(ToOwned::to_owned),
            cookie: Mutex::new(None),
            version: String::new(),
        };
        if session.password.is_some() {
            session.login()?;
        }
        let version = session.get("/api/v2/app/version", &[])?.trim().to_owned();
        if major(&version).is_none_or(|major| major < MIN_MAJOR) {
            return Err(ApiError::TooOld { version });
        }
        session.version = version;
        Ok(session)
    }

    /// The engine's version as it reports it, such as `v5.2.4`.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// # Errors
    /// See [`ApiError`].
    pub fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<String, ApiError> {
        self.call(path, query, &Payload::None)
    }

    /// # Errors
    /// See [`ApiError`].
    pub fn post_form(&self, path: &str, form: &[(&str, &str)]) -> Result<String, ApiError> {
        self.call(path, &[], &Payload::Form(form))
    }

    /// # Errors
    /// See [`ApiError`].
    pub fn post_multipart(
        &self,
        path: &str,
        content_type: &str,
        body: &[u8],
    ) -> Result<String, ApiError> {
        self.call(path, &[], &Payload::Multipart { content_type, body })
    }

    /// A 403 means the cookie expired (or the engine restarted): sign in again
    /// once and repeat the call once.
    fn call(
        &self,
        path: &str,
        query: &[(&str, &str)],
        payload: &Payload,
    ) -> Result<String, ApiError> {
        let (status, body) = self.send(path, query, payload)?;
        if status != 403 {
            return answer(status, body);
        }
        if self.password.is_none() {
            return Err(ApiError::Auth);
        }
        self.login()?;
        let (status, body) = self.send(path, query, payload)?;
        if status == 403 {
            return Err(ApiError::Auth);
        }
        answer(status, body)
    }

    fn send(
        &self,
        path: &str,
        query: &[(&str, &str)],
        payload: &Payload,
    ) -> Result<(u16, String), ApiError> {
        let url = format!("{}{path}", self.base);
        let cookie = self
            .cookie
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let response = match payload {
            Payload::None => {
                let mut request = self.headers(self.agent.get(&url), cookie.as_deref());
                for (key, value) in query {
                    request = request.query(*key, *value);
                }
                request.call()
            }
            Payload::Form(form) => self
                .headers(self.agent.post(&url), cookie.as_deref())
                .send_form(form.iter().copied()),
            Payload::Multipart { content_type, body } => self
                .headers(self.agent.post(&url), cookie.as_deref())
                .header("Content-Type", *content_type)
                .send(*body),
        };
        let mut response = response.map_err(|err| ApiError::Unreachable(err.to_string()))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|err| ApiError::Decode(err.to_string()))?;
        Ok((status, body))
    }

    fn headers<B>(&self, request: RequestBuilder<B>, cookie: Option<&str>) -> RequestBuilder<B> {
        let request = request
            .header("Referer", &self.base)
            .header("Origin", &self.base);
        match cookie {
            Some(cookie) => request.header("Cookie", cookie),
            None => request,
        }
    }

    fn login(&self) -> Result<(), ApiError> {
        let password = self.password.as_deref().unwrap_or_default();
        let form = [("username", self.username.as_str()), ("password", password)];
        let url = format!("{}{LOGIN}", self.base);
        let response = self
            .headers(self.agent.post(&url), None)
            .send_form(form)
            .map_err(|err| ApiError::Unreachable(err.to_string()))?;
        let status = response.status().as_u16();
        match status {
            200..=299 => {
                let cookie = session_cookie(&response);
                let mut response = response;
                let body = response.body_mut().read_to_string().unwrap_or_default();
                // qBittorrent 4.x answered 200 "Fails." to a wrong password.
                if body.trim() == "Fails." {
                    return Err(ApiError::Auth);
                }
                *self.cookie.lock().unwrap_or_else(PoisonError::into_inner) = cookie;
                Ok(())
            }
            401 => Err(ApiError::Auth),
            403 => Err(ApiError::Banned),
            _ => {
                let mut response = response;
                let body = response.body_mut().read_to_string().unwrap_or_default();
                Err(ApiError::Http { status, body })
            }
        }
    }
}

/// The cookie name changes between versions (`SID`, `QBT_SID_<port>`), so
/// every cookie the login sets is kept.
fn session_cookie(response: &Response<Body>) -> Option<String> {
    let pairs: Vec<&str> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next())
        .map(str::trim)
        .filter(|pair| pair.contains('='))
        .collect();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

fn answer(status: u16, body: String) -> Result<String, ApiError> {
    if (200..300).contains(&status) {
        Ok(body)
    } else {
        Err(ApiError::Http { status, body })
    }
}

fn major(version: &str) -> Option<u32> {
    let digits: String = version
        .trim_start_matches(['v', 'V'])
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

// ring keeps the build free of the aws-lc C toolchain, as in syncfast; its
// deprecation (rustls 0.23.48) is about post-quantum key exchange only.
#[allow(deprecated)]
fn agent() -> ureq::Agent {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(CALL_TIMEOUT))
        .build()
        .into()
}

#[cfg(test)]
mod tests {
    use super::major;

    #[test]
    fn major_reads_the_leading_number() {
        assert_eq!(major("v5.2.4"), Some(5));
        assert_eq!(major("v10.0.0beta1"), Some(10));
        assert_eq!(major("v4.6.7"), Some(4));
        assert_eq!(major("garbage"), None);
    }
}
