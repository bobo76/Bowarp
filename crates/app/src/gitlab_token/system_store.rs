//! [`CredentialStore`] on the OS credential store, through keyring-core: Windows Credential
//! Manager, the Secret Service over D-Bus on Linux (zbus: no libdbus needed), the macOS
//! Keychain.

use std::sync::{Arc, Mutex, PoisonError};

use keyring_core::{Entry, Error};

use super::CredentialStore;

/// The credential store's service name; each instance URL is a user under it (on Windows the
/// entry reads `<url>.agent-workspace-gitlab`).
const SERVICE: &str = "agent-workspace-gitlab";

type Store = Arc<keyring_core::CredentialStore>;

/// The platform's store, opened on first use, off the UI thread (the Secret Service connects to
/// D-Bus then). Only an open store is kept: a failed open is tried again on the next call, so a
/// Secret Service that starts later, or an unlock prompt dismissed once, doesn't last the run.
#[derive(Default)]
pub struct SystemStore {
    store: Mutex<Option<Store>>,
}

impl SystemStore {
    fn entry(&self, url: &str) -> Result<Entry, String> {
        let store = self.open()?;
        Entry::new_in_store(&store, SERVICE, url).map_err(|error| error.to_string())
    }

    /// A concurrent first call waits for the one opening the store.
    fn open(&self) -> Result<Store, String> {
        let mut slot = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = slot.as_ref() {
            return Ok(store.clone());
        }
        let store = open_store()?;
        *slot = Some(store.clone());
        Ok(store)
    }
}

impl CredentialStore for SystemStore {
    fn read(&self, url: &str) -> Result<Option<String>, String> {
        match self.entry(url)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn write(&self, url: &str, token: &str) -> Result<(), String> {
        self.entry(url)?
            .set_password(token)
            .map_err(|error| error.to_string())
    }

    fn remove(&self, url: &str) -> Result<(), String> {
        match self.entry(url)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

fn open_store() -> Result<Store, String> {
    platform_store().map_err(|error| error.to_string())
}

#[cfg(windows)]
fn platform_store() -> keyring_core::Result<Store> {
    let store: Store = windows_native_keyring_store::Store::new()?;
    Ok(store)
}

#[cfg(target_os = "macos")]
fn platform_store() -> keyring_core::Result<Store> {
    let store: Store = apple_native_keyring_store::keychain::Store::new()?;
    Ok(store)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_store() -> keyring_core::Result<Store> {
    let store: Store = zbus_secret_service_keyring_store::Store::new()?;
    Ok(store)
}

#[cfg(not(any(windows, unix)))]
fn platform_store() -> keyring_core::Result<Store> {
    Err(Error::NotSupportedByStore(
        "no credential store on this platform".to_owned(),
    ))
}
