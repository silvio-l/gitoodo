//! The pairing in the system's secure store (#1894): the iOS keychain (data protection keychain,
//! this app's access group, never synced) and the Android Keystore (an AES key there encrypts the
//! entry in the app's private preferences). Never in the webview's storage. One entry holds the
//! desktop's address, the device id, the desktop's name and the device key
//! (`Paired::to_secret`). The desktop build of this crate, which exists for lints and checks
//! only, keeps it in memory.

use gitoodo_mobile_protocol::phone::Refusal;
use zeroize::Zeroizing;

#[cfg(any(target_os = "ios", target_os = "android"))]
mod store {
    use super::{Refusal, Zeroizing};
    use keyring_core::{Entry, Error};
    use std::sync::OnceLock;

    const SERVICE: &str = "gitoodo-mobile";
    const ACCOUNT: &str = "paired-desktop";

    /// What the page shows when the store refuses (`failKeychain`).
    fn refused() -> Refusal {
        Refusal::new("keychain")
    }

    fn platform_store() -> keyring_core::Result<std::sync::Arc<keyring_core::CredentialStore>> {
        #[cfg(target_os = "ios")]
        let store = apple_native_keyring_store::protected::Store::new()?;
        #[cfg(target_os = "android")]
        let store = android_native_keyring_store::Store::new()?;
        Ok(store)
    }

    fn entry() -> Result<Entry, Refusal> {
        static READY: OnceLock<bool> = OnceLock::new();
        let ready = *READY.get_or_init(|| match platform_store() {
            Ok(store) => {
                keyring_core::set_default_store(store);
                true
            }
            Err(_) => false,
        });
        if !ready {
            return Err(refused());
        }
        Entry::new(SERVICE, ACCOUNT).map_err(|_| refused())
    }

    pub(crate) fn load() -> Result<Option<Zeroizing<String>>, Refusal> {
        match entry()?.get_password() {
            Ok(text) => Ok(Some(Zeroizing::new(text))),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(refused()),
        }
    }

    pub(crate) fn save(text: &str) -> Result<(), Refusal> {
        entry()?.set_password(text).map_err(|_| refused())
    }

    pub(crate) fn delete() -> Result<(), Refusal> {
        match entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(_) => Err(refused()),
        }
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod store {
    use super::{Refusal, Zeroizing};
    use std::sync::{Mutex, PoisonError};

    static KEPT: Mutex<Option<Zeroizing<String>>> = Mutex::new(None);

    fn kept() -> std::sync::MutexGuard<'static, Option<Zeroizing<String>>> {
        KEPT.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as the phone's stores"
    )]
    pub(crate) fn load() -> Result<Option<Zeroizing<String>>, Refusal> {
        Ok(kept().clone())
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as the phone's stores"
    )]
    pub(crate) fn save(text: &str) -> Result<(), Refusal> {
        *kept() = Some(Zeroizing::new(text.to_owned()));
        Ok(())
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as the phone's stores"
    )]
    pub(crate) fn delete() -> Result<(), Refusal> {
        *kept() = None;
        Ok(())
    }
}

pub(crate) use store::{delete, load, save};
