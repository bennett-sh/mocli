//! Protecting a secret with the person's login, through the Secret Service
//! (KWallet on Plasma): a random key kept there encrypts it. There is no TPM
//! support on Linux yet, so [`TpmKey`] is never available.

#[cfg(not(test))]
use std::collections::HashMap;

use anyhow::{Context as _, Result};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead as _, KeyInit as _},
};
#[cfg(not(test))]
use secret_service::{EncryptionType, blocking::SecretService};

const NONCE_LENGTH: usize = 24;

pub struct TpmKey(());

impl TpmKey {
    pub fn open_or_create(_name: &str) -> Result<Self> {
        anyhow::bail!("the TPM is not used on Linux")
    }

    pub fn wrap(&self, _secret: &[u8]) -> Result<Vec<u8>> {
        anyhow::bail!("the TPM is not used on Linux")
    }

    pub fn unwrap(&self, _wrapped: &[u8]) -> Result<Vec<u8>> {
        anyhow::bail!("the TPM is not used on Linux")
    }

    #[cfg(test)]
    pub fn delete(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(not(test))]
fn attributes() -> HashMap<&'static str, &'static str> {
    HashMap::from([("application", "mocli"), ("purpose", "history key")])
}

/// Tests run without a keyring.
#[cfg(test)]
fn keyring_key(_create: bool) -> Result<[u8; 32]> {
    Ok([3; 32])
}

/// The key in the keyring, made first if asked and there is none.
#[cfg(not(test))]
fn keyring_key(create: bool) -> Result<[u8; 32]> {
    let service = SecretService::connect(EncryptionType::Dh).context("no keyring is running")?;
    let collection = service.get_default_collection()?;
    collection
        .ensure_unlocked()
        .or_else(|_| collection.unlock())?;
    let found = collection.search_items(attributes())?;
    let secret = match found.first() {
        Some(item) => {
            item.ensure_unlocked().or_else(|_| item.unlock())?;
            item.get_secret()?
        }
        None => {
            anyhow::ensure!(create, "the key is not in the keyring");
            let mut key = [0; 32];
            getrandom::fill(&mut key).context("no random numbers")?;
            collection.create_item(
                "mocli history key",
                attributes(),
                &key,
                false,
                "application/octet-stream",
            )?;
            key.to_vec()
        }
    };
    secret
        .try_into()
        .ok()
        .context("the key in the keyring is damaged")
}

fn seal(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LENGTH];
    getrandom::fill(&mut nonce).context("no random numbers")?;
    let sealed = XChaCha20Poly1305::new(key.into())
        .encrypt(&XNonce::from(nonce), data)
        .ok()
        .context("could not protect the key")?;
    Ok([&nonce[..], &sealed].concat())
}

fn unseal(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>> {
    let (nonce, sealed) = data
        .split_first_chunk::<NONCE_LENGTH>()
        .context("not a protected key")?;
    XChaCha20Poly1305::new(key.into())
        .decrypt(&XNonce::from(*nonce), sealed)
        .ok()
        .context("could not unprotect the key")
}

/// Encrypts data so that only this person's keyring can open it.
pub fn seal_for_user(data: &[u8]) -> Result<Vec<u8>> {
    seal(&keyring_key(true)?, data)
}

/// Reverses `seal_for_user`.
pub fn unseal_for_user(data: &[u8]) -> Result<Vec<u8>> {
    unseal(&keyring_key(false)?, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_seals_and_unseals() {
        let sealed = seal(&[1; 32], b"secret").unwrap();
        assert_ne!(sealed, b"secret");
        assert_eq!(unseal(&[1; 32], &sealed).unwrap(), b"secret");
        assert!(unseal(&[2; 32], &sealed).is_err());
        assert!(unseal(&[1; 32], b"not sealed").is_err());
    }
}
