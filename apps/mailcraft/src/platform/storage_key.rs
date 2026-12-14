//! OS credential-store and environment key resolution for MailCraft's at-rest encrypted storage.
//!
//! Keys are stored under `"MailCraft.Storage.v1"` (or `"MailCraft.Storage.v1 (portable)"` for
//! portable copies) indexed by the random 128-bit `keyId` from `<root>/storage.json`, so no user
//! paths or email addresses leak into keychain entry labels.

use std::path::Path;

use mailcraft_engine::store::{StorageKey, StorageManifest};

use super::secrets;

pub const SERVICE: &str = "MailCraft.Storage.v1";
pub const PORTABLE_SERVICE: &str = "MailCraft.Storage.v1 (portable)";

fn service_name(portable: bool) -> &'static str {
    if portable { PORTABLE_SERVICE } else { SERVICE }
}

fn no_keychain() -> bool {
    std::env::var_os("MAILCRAFT_NO_KEYCHAIN").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Resolve the storage master key for `root`, when `<root>/storage.json` says encryption is
/// enabled. Returns `Ok(None)` when storage is unencrypted.
pub fn resolve(root: &Path, portable: bool) -> Result<Option<StorageKey>, String> {
    let Some(manifest) = StorageManifest::read(root).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    if !manifest.enabled {
        return Ok(None);
    }
    if let Ok(raw) = std::env::var("MAILCRAFT_STORAGE_KEY")
        && !raw.trim().is_empty()
    {
        return StorageKey::parse(&raw).map(Some);
    }
    if let Ok(pass) = std::env::var("MAILCRAFT_STORAGE_PASSPHRASE")
        && !pass.is_empty()
        && let Some(kdf) = &manifest.kdf
    {
        return StorageKey::derive_passphrase(&pass, kdf).map(Some);
    }
    if !no_keychain() {
        let services = if portable { [PORTABLE_SERVICE, SERVICE] } else { [SERVICE, PORTABLE_SERVICE] };
        for svc in services {
            if let Some(hex) = secrets::load(svc, &manifest.key_id) {
                return StorageKey::parse(&hex).map(Some);
            }
        }
    }
    Err(format!(
        "storage at {} is encrypted (mode: {:?}, keyId: {}) and no key was found in MAILCRAFT_STORAGE_KEY, MAILCRAFT_STORAGE_PASSPHRASE, or the system keychain",
        root.display(),
        manifest.mode,
        manifest.key_id
    ))
}

/// Save `key` in the OS credential store under `key_id`.
pub fn save_keychain(portable: bool, key_id: &str, key: &StorageKey) -> Result<(), String> {
    if no_keychain() {
        return Err("system keychain is disabled by MAILCRAFT_NO_KEYCHAIN".into());
    }
    let hex = key.to_hex();
    secrets::store(service_name(portable), key_id, &hex)
}

/// Remove `key_id` from the OS credential store (both installed and portable namespaces).
pub fn delete_keychain(portable: bool, key_id: &str) {
    if no_keychain() {
        return;
    }
    secrets::remove(service_name(portable), key_id);
}
