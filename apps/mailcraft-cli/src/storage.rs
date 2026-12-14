//! At-rest encrypted storage key resolution and `mailcraft-cli storage` subcommands.
//!
//! Shares the exact keychain service names and environment variables (`MAILCRAFT_STORAGE_KEY`,
//! `MAILCRAFT_STORAGE_PASSPHRASE`, `MAILCRAFT_NO_KEYCHAIN`) used by the desktop app so CLI
//! commands and `mailcraft-cli mcp` unlock encrypted data folders seamlessly.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use mailcraft_engine::store::{EncryptionMode, KdfParams, StorageKey, StorageManifest, Store};
use serde_json::json;

use crate::Args;

const SERVICE: &str = "MailCraft.Storage.v1";
const PORTABLE_SERVICE: &str = "MailCraft.Storage.v1 (portable)";

fn no_keychain() -> bool {
    std::env::var_os("MAILCRAFT_NO_KEYCHAIN").is_some_and(|v| !v.is_empty() && v != "0")
}

fn load_keychain(key_id: &str, portable: bool) -> Option<String> {
    if no_keychain() {
        return None;
    }
    let services = if portable { [PORTABLE_SERVICE, SERVICE] } else { [SERVICE, PORTABLE_SERVICE] };
    for svc in services {
        if let Ok(entry) = keyring::Entry::new(svc, key_id)
            && let Ok(val) = entry.get_password()
        {
            return Some(val);
        }
    }
    None
}

fn save_keychain(key_id: &str, key: &StorageKey, portable: bool) -> Result<(), String> {
    if no_keychain() {
        return Err("system keychain is disabled by MAILCRAFT_NO_KEYCHAIN".into());
    }
    let svc = if portable { PORTABLE_SERVICE } else { SERVICE };
    let hex = key.to_hex();
    keyring::Entry::new(svc, key_id).and_then(|e| e.set_password(&hex)).map_err(|e| format!("could not save storage key to system keychain: {e}"))
}

fn delete_keychain(key_id: &str, portable: bool) {
    if no_keychain() {
        return;
    }
    let svc = if portable { PORTABLE_SERVICE } else { SERVICE };
    if let Ok(entry) = keyring::Entry::new(svc, key_id) {
        let _ = entry.delete_credential();
    }
}

fn prompt_passphrase(prompt: &str) -> Result<String, String> {
    let _ = write!(std::io::stderr(), "{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    let p = line.trim_end_matches(['\r', '\n']).to_string();
    if p.is_empty() { Err("passphrase must not be empty".into()) } else { Ok(p) }
}

/// Resolve the storage encryption key for `root`, when `storage.json` says encryption is enabled.
/// Returns `Ok(None)` when storage is unencrypted.
pub(crate) fn resolve_key(root: &Path, portable: bool, interactive: bool) -> Result<Option<StorageKey>, String> {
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
    if let Some(hex) = load_keychain(&manifest.key_id, portable) {
        return StorageKey::parse(&hex).map(Some);
    }
    if interactive
        && manifest.mode == EncryptionMode::Passphrase
        && let Some(kdf) = &manifest.kdf
        && std::io::stdin().is_terminal()
    {
        let pass = prompt_passphrase("Storage passphrase: ")?;
        return StorageKey::derive_passphrase(&pass, kdf).map(Some);
    }
    Err(format!(
        "encrypted storage at {} is locked (mode: {:?}, keyId: {}): set MAILCRAFT_STORAGE_KEY or MAILCRAFT_STORAGE_PASSPHRASE, or unlock the system keychain",
        root.display(),
        manifest.mode,
        manifest.key_id
    ))
}

/// Open a packed store at `root` / `files`, automatically unlocking encrypted storage if enabled.
pub(crate) fn open_packed(root: &Path, files: &Path, portable: bool, interactive: bool) -> Result<Store, String> {
    let key = resolve_key(root, portable, interactive)?;
    Store::open_packed_with_key(root, files, key.as_ref())
        .map_err(|e| if e.is_open_elsewhere() { format!("{e}: close MailCraft first") } else { e.to_string() })
}

fn parse_mode(raw: Option<&str>) -> Result<EncryptionMode, String> {
    match raw.unwrap_or("keychain").trim().to_ascii_lowercase().as_str() {
        "keychain" => Ok(EncryptionMode::Keychain),
        "passphrase" => Ok(EncryptionMode::Passphrase),
        "env" | "environment" => Ok(EncryptionMode::Env),
        other => Err(format!("unknown encryption mode `{other}` (use keychain, passphrase, or env)")),
    }
}

fn key_for_mode(mode: EncryptionMode) -> Result<(StorageKey, Option<KdfParams>, bool), String> {
    match mode {
        EncryptionMode::Keychain => Ok((StorageKey::generate(), None, false)),
        EncryptionMode::Passphrase => {
            let pass = if let Ok(p) = std::env::var("MAILCRAFT_STORAGE_PASSPHRASE")
                && !p.is_empty()
            {
                p
            } else {
                let first = prompt_passphrase("New storage passphrase: ")?;
                let second = prompt_passphrase("Confirm storage passphrase: ")?;
                if first != second {
                    return Err("passphrases did not match".into());
                }
                first
            };
            let kdf = StorageKey::new_passphrase_kdf();
            let key = StorageKey::derive_passphrase(&pass, &kdf)?;
            Ok((key, Some(kdf), false))
        }
        EncryptionMode::Env => {
            if let Ok(raw) = std::env::var("MAILCRAFT_STORAGE_KEY")
                && !raw.trim().is_empty()
            {
                return Ok((StorageKey::parse(&raw)?, None, false));
            }
            Ok((StorageKey::generate(), None, true))
        }
    }
}

/// Handle `mailcraft-cli storage <status|encrypt|rekey|decrypt>`.
pub(crate) fn run(root: &Path, files: &Path, portable: bool, args: &Args) -> Result<(), String> {
    let sub = args.positional(1).unwrap_or_else(|| "status".into());
    match sub.as_str() {
        "status" => {
            let key = resolve_key(root, portable, false).ok().flatten();
            let store = Store::packed_with_key(root, files, key.as_ref()).map_err(|e| e.to_string())?;
            let status = store.encryption_status();
            crate::print(&json!({
                "root": root.display().to_string(),
                "dataFilesDir": files.display().to_string(),
                "encryption": status,
            }));
            Ok(())
        }
        "encrypt" => {
            let mode = parse_mode(args.opt("--mode").as_deref())?;
            let store = open_packed(root, files, portable, true)?;
            let _sealed = crate::SealOnExit(store.clone());
            let (key, kdf, generated_env) = key_for_mode(mode)?;
            let (status, report) = store
                .enable_encryption_with(&key, mode, kdf, |key_id| {
                    if mode == EncryptionMode::Keychain {
                        save_keychain(key_id, &key, portable)?;
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            let mut out = json!({
                "status": "encrypted",
                "encryption": status,
                "migration": report,
            });
            if generated_env {
                out["generatedKey"] = json!(key.to_hex().as_str());
                out["warning"] =
                    json!("Save this 256-bit key securely and set MAILCRAFT_STORAGE_KEY when opening MailCraft. It will not be shown again.");
            }
            crate::print(&out);
            Ok(())
        }
        "rekey" => {
            let mode = parse_mode(args.opt("--mode").as_deref())?;
            let store = open_packed(root, files, portable, true)?;
            let _sealed = crate::SealOnExit(store.clone());
            let old_key_id = store.encryption_status().key_id;
            let old_mode = store.encryption_status().mode;
            let (new_key, kdf, generated_env) = key_for_mode(mode)?;
            let (status, report) = store
                .rekey_encryption_with(&new_key, mode, kdf, |key_id| {
                    if mode == EncryptionMode::Keychain {
                        save_keychain(key_id, &new_key, portable)?;
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            if old_mode == Some(EncryptionMode::Keychain)
                && let Some(old_id) = old_key_id
            {
                delete_keychain(&old_id, portable);
            }
            let mut out = json!({
                "status": "rekeyed",
                "encryption": status,
                "migration": report,
            });
            if generated_env {
                out["generatedKey"] = json!(new_key.to_hex().as_str());
                out["warning"] =
                    json!("Save this 256-bit key securely and set MAILCRAFT_STORAGE_KEY when opening MailCraft. It will not be shown again.");
            }
            crate::print(&out);
            Ok(())
        }
        "decrypt" => {
            let store = open_packed(root, files, portable, true)?;
            let _sealed = crate::SealOnExit(store.clone());
            let old_key_id = store.encryption_status().key_id;
            let old_mode = store.encryption_status().mode;
            let (status, report) = store.disable_encryption().map_err(|e| e.to_string())?;
            if old_mode == Some(EncryptionMode::Keychain)
                && let Some(old_id) = old_key_id
            {
                delete_keychain(&old_id, portable);
            }
            crate::print(&json!({
                "status": "decrypted",
                "encryption": status,
                "migration": report,
            }));
            Ok(())
        }
        other => Err(format!("unknown storage subcommand `{other}` (use status, encrypt, rekey, or decrypt)")),
    }
}
