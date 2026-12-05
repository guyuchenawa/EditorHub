//! Secure OS credential storage via `keyring` and strict log redaction.
//!
//! Guardrail: API keys MUST NEVER appear in `.proj` files, debug formatting, or log outputs.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::RwLock;

use thiserror::Error;

const KEYRING_SERVICE_NAME: &str = "nle-editor";

#[derive(Debug, Error)]
pub enum CredentialError {
    #[error("OS credential store error: {0}")]
    Keyring(String),
    #[error("credential store lock poisoned")]
    LockPoisoned,
}

/// Secret wrapper whose `Debug` and `Display` strictly emit `[REDACTED]`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretKey(String);

impl SecretKey {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// Explicit opt-in accessor for constructing HTTP authentication headers only.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

pub trait CredentialStore: Send + Sync {
    fn get_api_key(&self, plugin_id: &str) -> Result<Option<SecretKey>, CredentialError>;
    fn set_api_key(&self, plugin_id: &str, key: &str) -> Result<(), CredentialError>;
    fn delete_api_key(&self, plugin_id: &str) -> Result<(), CredentialError>;

    fn has_api_key(&self, plugin_id: &str) -> bool {
        self.get_api_key(plugin_id)
            .ok()
            .flatten()
            .is_some_and(|k| !k.expose_secret().trim().is_empty())
    }
}

/// Production OS credential store (Windows Credential Manager / macOS Keychain / Linux Secret Service).
#[derive(Debug, Default)]
pub struct OsKeyringStore;

impl OsKeyringStore {
    fn entry(plugin_id: &str) -> Result<keyring::Entry, CredentialError> {
        let account = format!("plugin:{plugin_id}");
        keyring::Entry::new(KEYRING_SERVICE_NAME, &account)
            .map_err(|e| CredentialError::Keyring(e.to_string()))
    }
}

impl CredentialStore for OsKeyringStore {
    fn get_api_key(&self, plugin_id: &str) -> Result<Option<SecretKey>, CredentialError> {
        let entry = Self::entry(plugin_id)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(SecretKey::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(CredentialError::Keyring(e.to_string())),
        }
    }

    fn set_api_key(&self, plugin_id: &str, key: &str) -> Result<(), CredentialError> {
        let entry = Self::entry(plugin_id)?;
        entry
            .set_password(key)
            .map_err(|e| CredentialError::Keyring(e.to_string()))
    }

    fn delete_api_key(&self, plugin_id: &str) -> Result<(), CredentialError> {
        let entry = Self::entry(plugin_id)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(CredentialError::Keyring(e.to_string())),
        }
    }
}

/// Ephemeral in-memory credential store for automated unit tests and sandboxed sessions.
#[derive(Default)]
pub struct InMemoryCredentialStore {
    keys: RwLock<HashMap<String, String>>,
}

impl std::fmt::Debug for InMemoryCredentialStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.keys.read().map(|g| g.len()).unwrap_or(0);
        f.debug_struct("InMemoryCredentialStore")
            .field("stored_plugins", &count)
            .field("keys", &"[REDACTED]")
            .finish()
    }
}

impl InMemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CredentialStore for InMemoryCredentialStore {
    fn get_api_key(&self, plugin_id: &str) -> Result<Option<SecretKey>, CredentialError> {
        let guard = self.keys.read().map_err(|_| CredentialError::LockPoisoned)?;
        Ok(guard.get(plugin_id).cloned().map(SecretKey::new))
    }

    fn set_api_key(&self, plugin_id: &str, key: &str) -> Result<(), CredentialError> {
        let mut guard = self.keys.write().map_err(|_| CredentialError::LockPoisoned)?;
        guard.insert(plugin_id.to_string(), key.to_string());
        Ok(())
    }

    fn delete_api_key(&self, plugin_id: &str) -> Result<(), CredentialError> {
        let mut guard = self.keys.write().map_err(|_| CredentialError::LockPoisoned)?;
        guard.remove(plugin_id);
        Ok(())
    }
}

/// Produces a sanitized copy of HTTP headers safe for `tracing` / diagnostics logs.
pub fn redact_headers_for_log(
    headers: &BTreeMap<String, String>,
    extra_secret_header: Option<&str>,
) -> BTreeMap<String, String> {
    headers
        .iter()
        .map(|(k, v)| {
            let lower = k.to_ascii_lowercase();
            let is_secret = lower == "authorization"
                || lower == "x-api-key"
                || lower == "api-key"
                || lower.contains("token")
                || extra_secret_header.is_some_and(|h| h.eq_ignore_ascii_case(k));
            let safe_val = if is_secret {
                "[REDACTED]".to_string()
            } else {
                v.clone()
            };
            (k.clone(), safe_val)
        })
        .collect()
}
