//! Where the OpenAI key for Dingus's voice is kept: the macOS Keychain. The
//! key goes in through an action and is only ever read back by the core; the
//! interface only learns whether one is saved.

use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use crate::error::CoreError;

/// One secret, kept outside the database.
pub trait SecretStore: Debug + Send + Sync {
    /// The secret, if one is saved.
    fn read(&self) -> Result<Option<String>, CoreError>;
    fn write(&self, secret: &str) -> Result<(), CoreError>;
    /// Forgets the secret. Nothing saved is fine.
    fn delete(&self) -> Result<(), CoreError>;
}

/// Keeps the secret in memory, for tests and builds without a Keychain.
#[derive(Debug, Default)]
pub struct MemorySecretStore(Mutex<Option<String>>);

impl MemorySecretStore {
    fn slot(&self) -> Result<std::sync::MutexGuard<'_, Option<String>>, CoreError> {
        self.0.lock().map_err(|_poisoned| CoreError::LockPoisoned)
    }
}

impl SecretStore for MemorySecretStore {
    fn read(&self) -> Result<Option<String>, CoreError> {
        Ok(self.slot()?.clone())
    }

    fn write(&self, secret: &str) -> Result<(), CoreError> {
        *self.slot()? = Some(secret.to_owned());
        Ok(())
    }

    fn delete(&self) -> Result<(), CoreError> {
        *self.slot()? = None;
        Ok(())
    }
}

/// What the cache knows about the secret.
#[derive(Debug, Clone, Default)]
enum Cached {
    #[default]
    Unread,
    Read(Option<String>),
}

/// Reads the store behind it once, then answers from memory. The Keychain
/// can ask the person before each read, so the key is read at most once per
/// run. An error isn't remembered, so the next read asks again.
#[derive(Debug)]
pub struct CachedSecretStore {
    store: Arc<dyn SecretStore>,
    cached: Mutex<Cached>,
}

impl CachedSecretStore {
    #[must_use]
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self {
            store,
            cached: Mutex::new(Cached::Unread),
        }
    }

    fn cache(&self) -> Result<std::sync::MutexGuard<'_, Cached>, CoreError> {
        self.cached
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)
    }
}

impl SecretStore for CachedSecretStore {
    fn read(&self) -> Result<Option<String>, CoreError> {
        let mut cached = self.cache()?;
        if let Cached::Read(secret) = &*cached {
            return Ok(secret.clone());
        }
        let secret = self.store.read()?;
        *cached = Cached::Read(secret.clone());
        Ok(secret)
    }

    fn write(&self, secret: &str) -> Result<(), CoreError> {
        let mut cached = self.cache()?;
        self.store.write(secret)?;
        *cached = Cached::Read(Some(secret.to_owned()));
        Ok(())
    }

    fn delete(&self) -> Result<(), CoreError> {
        let mut cached = self.cache()?;
        self.store.delete()?;
        *cached = Cached::Read(None);
        Ok(())
    }
}

/// A generic password in the login Keychain.
#[derive(Debug, Clone)]
#[cfg_attr(
    not(target_os = "macos"),
    expect(dead_code, reason = "only the macOS Keychain reads them")
)]
pub struct KeychainStore {
    service: String,
    account: String,
}

impl KeychainStore {
    /// The OpenAI key for Dingus's voice. Debug builds keep their own, like
    /// their own database.
    #[must_use]
    pub fn openai() -> Self {
        let service = if cfg!(debug_assertions) {
            "com.mergetray.app.dev.openai"
        } else {
            "com.mergetray.app.openai"
        };
        Self {
            service: service.to_owned(),
            account: "dingus-voice".to_owned(),
        }
    }
}

#[cfg(target_os = "macos")]
mod keychain {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    use super::{CoreError, KeychainStore, SecretStore};

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    fn keychain_error(error: security_framework::base::Error) -> CoreError {
        CoreError::invalid(format!("The Keychain refused: {error}"))
    }

    impl SecretStore for KeychainStore {
        fn read(&self) -> Result<Option<String>, CoreError> {
            match get_generic_password(&self.service, &self.account) {
                Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_not_utf8| {
                    CoreError::invalid("The saved OpenAI key isn't readable.")
                }),
                Err(error) if error.code() == NOT_FOUND => Ok(None),
                Err(error) => Err(keychain_error(error)),
            }
        }

        fn write(&self, secret: &str) -> Result<(), CoreError> {
            set_generic_password(&self.service, &self.account, secret.as_bytes())
                .map_err(keychain_error)
        }

        fn delete(&self) -> Result<(), CoreError> {
            match delete_generic_password(&self.service, &self.account) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == NOT_FOUND => Ok(()),
                Err(error) => Err(keychain_error(error)),
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl SecretStore for KeychainStore {
    fn read(&self) -> Result<Option<String>, CoreError> {
        Ok(None)
    }

    fn write(&self, _secret: &str) -> Result<(), CoreError> {
        Err(CoreError::invalid(
            "The Keychain is only available on macOS.",
        ))
    }

    fn delete(&self) -> Result<(), CoreError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Counts how often the store behind the cache is asked.
    #[derive(Debug, Default)]
    struct Counting {
        inner: MemorySecretStore,
        reads: AtomicUsize,
    }

    impl SecretStore for Counting {
        fn read(&self) -> Result<Option<String>, CoreError> {
            let _before = self.reads.fetch_add(1, Ordering::SeqCst);
            self.inner.read()
        }

        fn write(&self, secret: &str) -> Result<(), CoreError> {
            self.inner.write(secret)
        }

        fn delete(&self) -> Result<(), CoreError> {
            self.inner.delete()
        }
    }

    #[test]
    fn the_keychain_is_read_once_however_often_the_key_is_needed() {
        let keychain = Arc::new(Counting::default());
        keychain.inner.write("sk-saved").unwrap();
        let cached = CachedSecretStore::new(keychain.clone());
        for _ in 0..5 {
            assert_eq!(cached.read().unwrap().as_deref(), Some("sk-saved"));
        }
        assert_eq!(keychain.reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_missing_key_is_remembered_too() {
        let keychain = Arc::new(Counting::default());
        let cached = CachedSecretStore::new(keychain.clone());
        assert_eq!(cached.read().unwrap(), None);
        assert_eq!(cached.read().unwrap(), None);
        assert_eq!(keychain.reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn saving_and_removing_update_the_cache_without_reading_again() {
        let keychain = Arc::new(Counting::default());
        let cached = CachedSecretStore::new(keychain.clone());
        cached.write("sk-new").unwrap();
        assert_eq!(cached.read().unwrap().as_deref(), Some("sk-new"));
        assert_eq!(keychain.inner.read().unwrap().as_deref(), Some("sk-new"));
        cached.delete().unwrap();
        assert_eq!(cached.read().unwrap(), None);
        assert_eq!(keychain.inner.read().unwrap(), None);
        assert_eq!(keychain.reads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_keychain_error_is_not_remembered() {
        #[derive(Debug, Default)]
        struct Refusing(AtomicUsize);
        impl SecretStore for Refusing {
            fn read(&self) -> Result<Option<String>, CoreError> {
                let _before = self.0.fetch_add(1, Ordering::SeqCst);
                Err(CoreError::invalid("The Keychain refused: denied"))
            }
            fn write(&self, _secret: &str) -> Result<(), CoreError> {
                Ok(())
            }
            fn delete(&self) -> Result<(), CoreError> {
                Ok(())
            }
        }
        let keychain = Arc::new(Refusing::default());
        let cached = CachedSecretStore::new(keychain.clone());
        assert!(cached.read().is_err());
        assert!(cached.read().is_err());
        assert_eq!(keychain.0.load(Ordering::SeqCst), 2);
    }
}
