//! Store-level at-rest encryption lifecycle: status inspection, unlocking, enabling, disabling,
//! and key rotation across root documents, plain-file accounts, and `.mailcraft` data files.

use crate::*;

impl Store {
    /// Current at-rest encryption status of this store (safe to display in UI, CLI, and MCP).
    pub fn encryption_status(&self) -> EncryptionStatus {
        self.crypto.status()
    }

    /// Whether this store is encrypted and currently locked (missing a valid key).
    pub fn is_locked(&self) -> bool {
        let s = self.encryption_status();
        s.enabled && !s.unlocked
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fs;
    use std::io;
    use std::path::Path;

    use crate::crypto::{
        CryptoState, Domain, ENCRYPTED, EncryptionMode, EncryptionStatus, KdfParams, MANIFEST_FILE, MigrationReport, StorageCrypto, StorageKey,
        StorageManifest,
    };
    use crate::files::read_settled;
    use crate::{Files, Result, Store, StoreError, io_err, io_err_str, write_atomic};

    /// Root JSON files that must remain plaintext (needed before store unlock or by runtime IPC).
    const PLAIN_ROOT_FILES: [&str; 8] = [
        MANIFEST_FILE,
        "datafiles.json",
        "datafolder.json",
        "location.json",
        "move-pending.json",
        "ui.json",
        "policies.json",
        "agent-connection.json",
    ];

    /// Top-level directories inside `<root>` that are runtime/auxiliary rather than account dirs.
    const SKIP_ROOT_DIRS: [&str; 4] = ["MailCraft Files", "semantic", "models", "logs"];

    fn is_root_data_file(name: &str) -> bool {
        if name.starts_with('.') || PLAIN_ROOT_FILES.iter().any(|p| p.eq_ignore_ascii_case(name)) {
            return false;
        }
        name.ends_with(".json")
    }

    fn is_account_disk_dir(name: &str) -> bool {
        !name.starts_with('.') && !name.contains('.') && !SKIP_ROOT_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name))
    }

    fn collect_disk_files(dir: &Path, depth: usize, out: &mut Vec<std::path::PathBuf>) -> io::Result<()> {
        if depth > 8 {
            return Ok(());
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            if name.starts_with('.') || name.ends_with(".tmp") || name.ends_with(".new") || name.ends_with(".bad") || name.ends_with(".damaged") {
                continue;
            }
            let ft = entry.file_type()?;
            if ft.is_dir() {
                collect_disk_files(&entry.path(), depth.saturating_add(1), out)?;
            } else if ft.is_file() {
                out.push(entry.path());
            }
        }
        Ok(())
    }

    fn migrate_disk_file(path: &Path, domain: Domain, read_crypto: Option<&StorageCrypto>, write_crypto: Option<&StorageCrypto>) -> Result<u64> {
        let raw = read_settled(path).map_err(io_err(path))?;
        let plain = if raw.starts_with(ENCRYPTED) {
            let rc = read_crypto.ok_or_else(|| StoreError::Locked {
                path: path.display().to_string(),
                reason: "missing current storage key to decrypt file".into(),
            })?;
            let (payload, compressed) = rc.decrypt(domain, &raw).map_err(io_err(path))?;
            if compressed { crate::crypto::inflate_payload(&payload).map_err(io_err(path))? } else { payload }
        } else {
            raw
        };
        let len = plain.len() as u64;
        if let Some(wc) = write_crypto {
            let enc = wc.encrypt(domain, &plain, false).map_err(io_err(path))?;
            write_atomic(path, &enc)?;
        } else {
            write_atomic(path, &plain)?;
        }
        Ok(len)
    }

    impl Store {
        /// The active unlocked [`StorageCrypto`], if at-rest encryption is enabled and unlocked.
        pub fn storage_crypto(&self) -> Option<StorageCrypto> {
            match self.crypto.state() {
                CryptoState::Unlocked(c) => Some(c),
                _ => None,
            }
        }

        /// Unlock an encrypted store with `key`, verifying it against `storage.json`.
        pub fn unlock(&self, key: &StorageKey) -> Result<EncryptionStatus> {
            let manifest = match self.crypto.state() {
                CryptoState::Locked { manifest } => manifest,
                CryptoState::Unlocked(_) => return Ok(self.encryption_status()),
                CryptoState::Plain => match StorageManifest::read(&self.root)? {
                    Some(m) if m.enabled => m,
                    _ => return Ok(self.encryption_status()),
                },
            };
            let crypto =
                manifest.verify(key).map_err(|reason| StoreError::Locked { path: self.root.join(MANIFEST_FILE).display().to_string(), reason })?;
            self.crypto.set(CryptoState::Unlocked(crypto));
            Ok(self.encryption_status())
        }

        /// Enable at-rest encryption for this store, writing `storage.json` and encrypting all
        /// existing root documents, disk files, and `.mailcraft` data files (rewritten into fresh
        /// databases so no plaintext pages remain in freelist space).
        pub fn enable_encryption(
            &self,
            key: &StorageKey,
            mode: EncryptionMode,
            kdf: Option<KdfParams>,
        ) -> Result<(EncryptionStatus, MigrationReport)> {
            self.enable_encryption_with(key, mode, kdf, |_| Ok(()))
        }

        /// Like [`Store::enable_encryption`], but invokes `before_commit(key_id)` after generating
        /// the manifest and BEFORE writing `storage.json` or encrypting any files (e.g., to persist
        /// the key in the OS credential store so key-save failures can never orphan encrypted data).
        pub fn enable_encryption_with(
            &self,
            key: &StorageKey,
            mode: EncryptionMode,
            kdf: Option<KdfParams>,
            before_commit: impl FnOnce(&str) -> std::result::Result<(), String>,
        ) -> Result<(EncryptionStatus, MigrationReport)> {
            if self.is_memory() {
                return Err(StoreError::Io {
                    path: self.root.display().to_string(),
                    source: io::Error::new(io::ErrorKind::Unsupported, "cannot encrypt an in-memory store"),
                });
            }
            match self.crypto.state() {
                CryptoState::Locked { .. } => {
                    return Err(StoreError::Locked {
                        path: self.root.join(MANIFEST_FILE).display().to_string(),
                        reason: "storage is already encrypted and locked; unlock it first".into(),
                    });
                }
                CryptoState::Unlocked(_) => {
                    return Err(StoreError::Io {
                        path: self.root.join(MANIFEST_FILE).display().to_string(),
                        source: io::Error::new(io::ErrorKind::AlreadyExists, "storage encryption is already enabled; use rekey to rotate keys"),
                    });
                }
                CryptoState::Plain => {}
            }
            self.flush_marks();
            let (manifest, crypto) = StorageManifest::create(key, mode, kdf)
                .map_err(|e| StoreError::Io { path: self.root.join(MANIFEST_FILE).display().to_string(), source: io::Error::other(e) })?;
            before_commit(&manifest.key_id)
                .map_err(|e| StoreError::Io { path: self.root.join(MANIFEST_FILE).display().to_string(), source: io::Error::other(e) })?;
            // Persist manifest and activate encryption first so concurrent/new writes encrypt
            // immediately and an interrupted migration remains readable and resumable.
            manifest.write(&self.root)?;
            self.crypto.set(CryptoState::Unlocked(crypto.clone()));
            let report = self.migrate_all_files(None, Some(&crypto))?;
            Ok((self.encryption_status(), report))
        }

        /// Rotate the storage encryption key (or change mode between keychain/passphrase/env),
        /// re-encrypting every root document, disk file, and `.mailcraft` data file under `new_key`.
        pub fn rekey_encryption(
            &self,
            new_key: &StorageKey,
            mode: EncryptionMode,
            kdf: Option<KdfParams>,
        ) -> Result<(EncryptionStatus, MigrationReport)> {
            self.rekey_encryption_with(new_key, mode, kdf, |_| Ok(()))
        }

        /// Like [`Store::rekey_encryption`], invoking `before_commit(new_key_id)` BEFORE migrating
        /// any files or replacing `storage.json`.
        pub fn rekey_encryption_with(
            &self,
            new_key: &StorageKey,
            mode: EncryptionMode,
            kdf: Option<KdfParams>,
            before_commit: impl FnOnce(&str) -> std::result::Result<(), String>,
        ) -> Result<(EncryptionStatus, MigrationReport)> {
            if self.is_memory() {
                return Err(StoreError::Io {
                    path: self.root.display().to_string(),
                    source: io::Error::new(io::ErrorKind::Unsupported, "cannot rekey an in-memory store"),
                });
            }
            let old_crypto = match self.crypto.state() {
                CryptoState::Unlocked(c) => c,
                CryptoState::Locked { .. } => {
                    return Err(StoreError::Locked {
                        path: self.root.join(MANIFEST_FILE).display().to_string(),
                        reason: "unlock storage with the current key before rotating keys".into(),
                    });
                }
                CryptoState::Plain => {
                    return self.enable_encryption_with(new_key, mode, kdf, before_commit);
                }
            };
            self.flush_marks();
            let (manifest, new_crypto) = StorageManifest::create(new_key, mode, kdf)
                .map_err(|e| StoreError::Io { path: self.root.join(MANIFEST_FILE).display().to_string(), source: io::Error::other(e) })?;
            before_commit(&manifest.key_id)
                .map_err(|e| StoreError::Io { path: self.root.join(MANIFEST_FILE).display().to_string(), source: io::Error::other(e) })?;
            let report = self.migrate_all_files(Some(&old_crypto), Some(&new_crypto))?;
            manifest.write(&self.root)?;
            self.crypto.set(CryptoState::Unlocked(new_crypto));
            Ok((self.encryption_status(), report))
        }

        /// Disable at-rest encryption, decrypting every root document, disk file, and `.mailcraft`
        /// data file back to standard MailCraft storage and removing `storage.json`.
        pub fn disable_encryption(&self) -> Result<(EncryptionStatus, MigrationReport)> {
            if self.is_memory() {
                return Ok((self.encryption_status(), MigrationReport::default()));
            }
            let old_crypto = match self.crypto.state() {
                CryptoState::Plain => return Ok((self.encryption_status(), MigrationReport::default())),
                CryptoState::Locked { .. } => {
                    return Err(StoreError::Locked {
                        path: self.root.join(MANIFEST_FILE).display().to_string(),
                        reason: "unlock storage with the current key before disabling encryption".into(),
                    });
                }
                CryptoState::Unlocked(c) => c,
            };
            self.flush_marks();
            let report = self.migrate_all_files(Some(&old_crypto), None)?;
            StorageManifest::remove(&self.root)?;
            self.crypto.set(CryptoState::Plain);
            Ok((self.encryption_status(), report))
        }

        fn migrate_all_files(&self, read_crypto: Option<&StorageCrypto>, write_crypto: Option<&StorageCrypto>) -> Result<MigrationReport> {
            let mut report = MigrationReport::default();

            // 1. Root documents (`accounts.json`, `rules.json`, `snoozes.json`, etc.).
            if let Ok(rd) = fs::read_dir(&self.root) {
                for entry in rd.flatten() {
                    let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
                    if entry.file_type().is_ok_and(|t| t.is_file()) && is_root_data_file(&name) {
                        let bytes = migrate_disk_file(&entry.path(), Domain::Root, read_crypto, write_crypto)?;
                        report.root_files = report.root_files.saturating_add(1);
                        report.bytes_processed = report.bytes_processed.saturating_add(bytes);
                    }
                }
            }

            // 2. Account data files (`.mailcraft` databases) or plain account directories on disk.
            match &self.files.main {
                Files::Packed(packs) => {
                    for account in packs.known_accounts() {
                        let (entries, bytes) =
                            packs.rewrite_encryption(&account, read_crypto, write_crypto).map_err(|source| io_err_str(account.clone(), source))?;
                        report.data_file_entries = report.data_file_entries.saturating_add(entries);
                        report.bytes_processed = report.bytes_processed.saturating_add(bytes);
                    }
                }
                Files::Disk { .. } => {
                    if let Ok(rd) = fs::read_dir(&self.root) {
                        let mut paths = Vec::new();
                        for entry in rd.flatten() {
                            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
                            if entry.file_type().is_ok_and(|t| t.is_dir()) && is_account_disk_dir(&name) {
                                collect_disk_files(&entry.path(), 0, &mut paths).map_err(io_err(&entry.path()))?;
                            }
                        }
                        for path in paths {
                            let bytes = migrate_disk_file(&path, Domain::Data, read_crypto, write_crypto)?;
                            report.account_files = report.account_files.saturating_add(1);
                            report.bytes_processed = report.bytes_processed.saturating_add(bytes);
                        }
                    }
                }
                Files::Memory(..) | Files::Failing(..) => {}
            }

            Ok(report)
        }
    }
}
