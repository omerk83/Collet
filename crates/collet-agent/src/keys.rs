//! Where the API key lives: the operating system's keychain, and nowhere else.
//!
//! The key is never written to a file, a log line or a transcript (CLAUDE.md). [`ApiKey`]
//! prints as `***` however it is formatted, and [`redact`] takes a key out of any text that
//! might have picked it up, such as an error message.

use std::fmt;
use std::sync::{Mutex, PoisonError};

/// A secret that does not print.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// Wraps `key`, without surrounding white space.
    pub fn new(key: &str) -> ApiKey {
        ApiKey(key.trim().to_owned())
    }

    /// The secret itself, for the one place that sends it (the request header).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(***)")
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// `text` with every occurrence of `key` replaced by `***`.
pub fn redact(text: &str, key: &ApiKey) -> String {
    if key.0.is_empty() {
        text.to_owned()
    } else {
        text.replace(&key.0, "***")
    }
}

/// A place that keeps the key.
pub trait KeyStore: Send + Sync {
    /// The key, if there is one.
    fn get(&self) -> Result<Option<ApiKey>, String>;
    /// Keeps `key`, replacing the old one.
    fn set(&self, key: &ApiKey) -> Result<(), String>;
    /// Forgets the key. Fine if there is none.
    fn delete(&self) -> Result<(), String>;
}

/// The operating system's keychain: Credential Manager on Windows, Keychain on macOS, the
/// Secret Service on Linux.
#[derive(Debug, Clone, Copy)]
pub struct Keychain {
    account: &'static str,
}

const SERVICE: &str = "collet";

impl Default for Keychain {
    /// The Anthropic key.
    fn default() -> Keychain {
        Keychain {
            account: "anthropic-api-key",
        }
    }
}

impl Keychain {
    /// The optional key of an Ollama server (one behind a proxy that asks for it).
    pub fn ollama() -> Keychain {
        Keychain {
            account: "ollama-api-key",
        }
    }

    /// The token that uploads bug reports to the private reports repository.
    pub fn reports() -> Keychain {
        Keychain {
            account: "reports-github-token",
        }
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, self.account)
            .map_err(|e| format!("the keychain is not available: {e}"))
    }
}

impl KeyStore for Keychain {
    fn get(&self) -> Result<Option<ApiKey>, String> {
        match self.entry()?.get_password() {
            Ok(key) => Ok(Some(ApiKey::new(&key)).filter(|k| !k.0.is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("the key could not be read from the keychain: {e}")),
        }
    }

    fn set(&self, key: &ApiKey) -> Result<(), String> {
        self.entry()?
            .set_password(key.expose())
            .map_err(|e| format!("the key could not be kept in the keychain: {e}"))
    }

    fn delete(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!(
                "the key could not be removed from the keychain: {e}"
            )),
        }
    }
}

/// A key held in memory only, for tests and for builds without a keychain.
#[derive(Debug, Default)]
pub struct MemoryKeys(Mutex<Option<ApiKey>>);

impl KeyStore for MemoryKeys {
    fn get(&self) -> Result<Option<ApiKey>, String> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }

    fn set(&self, key: &ApiKey) -> Result<(), String> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(key.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}
