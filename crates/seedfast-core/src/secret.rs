use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

const SCHEMA: &str = "io.github.raphael_soares.seedfast.Password";
/// How long a locked keyring may keep a call waiting for its password.
const LOCKED_WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("The keyring is not available: {0}")]
    Unavailable(String),
}

/// Blocking: call it off the UI thread, and outside any async runtime.
pub trait Secrets: Send + Sync {
    /// # Errors
    /// The keyring cannot be reached.
    fn get(&self, profile: &str) -> Result<Option<String>, SecretError>;

    /// Saves the password, replacing the one the profile had.
    ///
    /// # Errors
    /// The keyring cannot be reached or refuses the item.
    fn put(&self, profile: &str, url: &str, password: &str) -> Result<(), SecretError>;

    /// # Errors
    /// The keyring cannot be reached.
    fn delete(&self, profile: &str) -> Result<(), SecretError>;
}

fn attributes(profile: &str) -> [(&'static str, String); 2] {
    [
        ("xdg:schema", SCHEMA.to_owned()),
        ("profile", profile.to_owned()),
    ]
}

fn label(url: &str) -> String {
    format!("seedfast: {url}")
}

/// The system keyring, opened on each call.
#[derive(Debug, Default, Clone, Copy)]
pub struct Keyring;

// The portal connection is opened once per process and its reader task lives
// on the runtime of the first call. A runtime per call ends that task with the
// call, and every later one waits for an answer nobody reads.
static RUNTIME: LazyLock<Result<tokio::runtime::Runtime, String>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("seedfast-keyring")
        .enable_all()
        .build()
        .map_err(|err| err.to_string())
});

impl Keyring {
    fn run<T>(call: impl AsyncFnOnce(oo7::Keyring) -> oo7::Result<T>) -> Result<T, SecretError> {
        let runtime = RUNTIME
            .as_ref()
            .map_err(|err| SecretError::Unavailable(err.clone()))?;
        runtime.block_on(async {
            let work = async { call(oo7::Keyring::new().await?).await };
            match tokio::time::timeout(LOCKED_WAIT, work).await {
                Ok(done) => done.map_err(|err| SecretError::Unavailable(err.to_string())),
                Err(_) => Err(SecretError::Unavailable(
                    "it is locked or does not answer".to_owned(),
                )),
            }
        })
    }
}

impl Secrets for Keyring {
    fn get(&self, profile: &str) -> Result<Option<String>, SecretError> {
        let secret = Self::run(async |keyring| {
            let items = keyring.search_items(&attributes(profile)).await?;
            match items.first() {
                Some(item) => item.secret().await.map(Some),
                None => Ok(None),
            }
        })?;
        secret
            .map(|secret| {
                String::from_utf8(secret.as_bytes().to_vec())
                    .map_err(|_| SecretError::Unavailable("the saved password is not text".into()))
            })
            .transpose()
    }

    fn put(&self, profile: &str, url: &str, password: &str) -> Result<(), SecretError> {
        Self::run(async |keyring| {
            keyring
                .create_item(
                    &label(url),
                    &attributes(profile),
                    oo7::Secret::text(password),
                    true,
                )
                .await
        })
    }

    fn delete(&self, profile: &str) -> Result<(), SecretError> {
        Self::run(async |keyring| keyring.delete(&attributes(profile)).await)
    }
}

/// Passwords in the process, for tests and `SEEDFAST_KEYSTORE=memory`.
#[derive(Debug, Default)]
pub struct Memory {
    passwords: Mutex<HashMap<String, String>>,
}

impl Memory {
    fn passwords(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.passwords
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Secrets for Memory {
    fn get(&self, profile: &str) -> Result<Option<String>, SecretError> {
        Ok(self.passwords().get(profile).cloned())
    }

    fn put(&self, profile: &str, _url: &str, password: &str) -> Result<(), SecretError> {
        self.passwords()
            .insert(profile.to_owned(), password.to_owned());
        Ok(())
    }

    fn delete(&self, profile: &str) -> Result<(), SecretError> {
        self.passwords().remove(profile);
        Ok(())
    }
}

/// [`Memory`] when `SEEDFAST_KEYSTORE=memory`, the keyring otherwise.
#[must_use]
pub fn secrets_from_env() -> Box<dyn Secrets> {
    if std::env::var_os("SEEDFAST_KEYSTORE").is_some_and(|value| value == "memory") {
        Box::new(Memory::default())
    } else {
        Box::new(Keyring)
    }
}

#[cfg(test)]
mod tests {
    use super::{attributes, label};

    #[test]
    fn the_item_attributes_and_label() {
        assert_eq!(
            attributes("default"),
            [
                (
                    "xdg:schema",
                    "io.github.raphael_soares.seedfast.Password".to_owned()
                ),
                ("profile", "default".to_owned()),
            ]
        );
        assert_eq!(
            label("http://127.0.0.1:8080"),
            "seedfast: http://127.0.0.1:8080"
        );
    }
}
