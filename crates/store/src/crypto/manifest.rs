//! The unencrypted metadata manifest (`storage.json`) stored in the data folder root.
//!
//! Holds only the format version, key identifier, key-management mode, optional Argon2id KDF
//! parameters, and an AES-256-GCM verification token (`check`) that lets MailCraft validate a
//! candidate key before opening any data file. Never holds key material or user data.

use std::fs;
use std::io;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::{CHECK_PLAINTEXT, Domain, EncryptionMode, KdfParams, StorageCrypto, StorageKey, hex_16, parse_hex_16, random_key_id};
use crate::{Result, StoreError, io_err, write_atomic};

/// Name of the encryption manifest in the data folder root.
pub const MANIFEST_FILE: &str = "storage.json";

/// Current manifest schema version.
pub const MANIFEST_VERSION: u32 = 1;

/// Metadata describing whether and how a MailCraft data folder is encrypted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageManifest {
    pub version: u32,
    pub enabled: bool,
    pub key_id: String,
    pub mode: EncryptionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
    pub check: String,
}

impl StorageManifest {
    /// Create a fresh manifest and matching [`StorageCrypto`] for `key`.
    pub fn create(key: &StorageKey, mode: EncryptionMode, kdf: Option<KdfParams>) -> std::result::Result<(Self, StorageCrypto), String> {
        let key_id_bytes = random_key_id();
        let key_id = hex_16(&key_id_bytes);
        let kdf_desc = kdf.as_ref().map(KdfParams::describe);
        let crypto = StorageCrypto::new(key, key_id_bytes, mode, kdf_desc)?;
        let token = crypto.encrypt(Domain::Check, CHECK_PLAINTEXT, false).map_err(|e| format!("could not create verification token: {e}"))?;
        let manifest = Self { version: MANIFEST_VERSION, enabled: true, key_id, mode, kdf, check: STANDARD.encode(token) };
        Ok((manifest, crypto))
    }

    /// Read `<root>/storage.json`; returns `Ok(None)` if absent.
    pub fn read(root: &Path) -> Result<Option<Self>> {
        let path = root.join(MANIFEST_FILE);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_err(&path)(e)),
        };
        let manifest: Self = serde_json::from_slice(&bytes).map_err(|source| StoreError::Json { path: path.display().to_string(), source })?;
        if manifest.version != MANIFEST_VERSION {
            return Err(StoreError::Locked {
                path: path.display().to_string(),
                reason: format!("unsupported storage encryption version {}", manifest.version),
            });
        }
        Ok(Some(manifest))
    }

    /// Write `<root>/storage.json` atomically.
    pub fn write(&self, root: &Path) -> Result<()> {
        let path = root.join(MANIFEST_FILE);
        let json = serde_json::to_vec_pretty(self).map_err(|source| StoreError::Json { path: path.display().to_string(), source })?;
        write_atomic(&path, &json)
    }

    /// Remove `<root>/storage.json` (used when disabling encryption).
    pub fn remove(root: &Path) -> Result<()> {
        let path = root.join(MANIFEST_FILE);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    /// Verify `key` against this manifest's check token and return the unlocked [`StorageCrypto`].
    pub fn verify(&self, key: &StorageKey) -> std::result::Result<StorageCrypto, String> {
        if self.version != MANIFEST_VERSION {
            return Err(format!("unsupported storage encryption version {}", self.version));
        }
        let key_id_bytes = parse_hex_16(&self.key_id)?;
        let crypto = StorageCrypto::new(key, key_id_bytes, self.mode, self.kdf.as_ref().map(KdfParams::describe))?;
        let token = STANDARD.decode(self.check.trim()).map_err(|_| "corrupt verification token in storage.json".to_string())?;
        let (plain, _) = crypto.decrypt(Domain::Check, &token).map_err(|_| "wrong encryption key or passphrase".to_string())?;
        if plain != CHECK_PLAINTEXT {
            return Err("storage key verification failed".into());
        }
        Ok(crypto)
    }
}
