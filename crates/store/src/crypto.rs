//! Encrypted at-rest local storage for MailCraft's cache (root documents, plain-file accounts,
//! and `.mailcraft` data files).
//!
//! Format of an encrypted envelope (`ENCRYPTED` v1):
//! ```text
//! offset  len  field
//!   0      16  magic: b"\0MailCraft:enc1\0"
//!  16       1  flags:
//!                bit 0 (0x01): payload is raw deflate compressed
//!                bits 1..2:    domain (00 = account/data, 01 = root doc, 10 = semantic cache)
//!                bits 3..7:    reserved (must be 0)
//!  17      16  key_id (128-bit random identifier matching storage.json)
//!  33      12  nonce (96-bit CSPRNG nonce)
//!  45       N  AES-256-GCM ciphertext
//!  45+N    16  AES-256-GCM authentication tag
//! ```
//!
//! Associated data (AAD) is the 33-byte prefix `magic || flags || key_id`, cryptographically
//! binding the compression flag, storage domain, and store key identifier. Subkeys per domain are
//! derived via HKDF-SHA256 from the 256-bit master key with `key_id` as salt.
//!
//! Portable status types compile on all targets (including `wasm32`); cryptographic primitives are
//! native-only because the browser cache stays in memory.

use serde::{Deserialize, Serialize};

/// How the local storage encryption key is managed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EncryptionMode {
    /// Master key kept in the OS credential store (macOS Keychain, Windows Credential Manager,
    /// Linux Secret Service).
    #[default]
    Keychain,
    /// Master key derived from a user passphrase via Argon2id.
    Passphrase,
    /// Master key supplied externally (e.g., `MAILCRAFT_STORAGE_KEY`).
    Env,
}

/// Public summary of local storage encryption for a data folder (safe to show in UI, CLI, and MCP).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptionStatus {
    pub enabled: bool,
    pub unlocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<EncryptionMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    pub algorithm: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kdf: Option<String>,
}

impl Default for EncryptionStatus {
    fn default() -> Self {
        Self { enabled: false, unlocked: true, mode: None, key_id: None, algorithm: "AES-256-GCM".into(), kdf: None }
    }
}

/// Summary of a storage encryption, decryption, or key-rotation migration.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub root_files: usize,
    pub account_files: usize,
    pub data_file_entries: usize,
    pub bytes_processed: u64,
}

/// Key derivation parameters stored in `storage.json` for passphrase-derived keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KdfParams {
    pub algorithm: String,
    pub salt: String,
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    /// Human-readable description for status reporting.
    pub fn describe(&self) -> String {
        format!("{} (m={} KiB, t={}, p={})", self.algorithm, self.m_cost, self.t_cost, self.p_cost)
    }
}

/// Magic header for encrypted MailCraft storage envelopes (16 bytes).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const ENCRYPTED: &[u8] = b"\0MailCraft:enc1\0";

#[cfg(not(target_arch = "wasm32"))]
mod manifest;
#[cfg(not(target_arch = "wasm32"))]
pub use manifest::*;

/// Native crypto implementation.
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fmt;
    use std::io;
    use std::path::Path;
    use std::sync::{Arc, RwLock};

    use aes_gcm::aead::{Aead, OsRng, Payload, rand_core::RngCore};
    use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
    use argon2::{Algorithm, Argon2, Params, Version};
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
    use hkdf::Hkdf;
    use sha2::Sha256;
    use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

    use super::{ENCRYPTED, EncryptionMode, EncryptionStatus, KdfParams, StorageManifest};
    use crate::locked_io;

    /// Compressed-payload flag bit (payload is raw deflate stream).
    const FLAG_COMPRESSED: u8 = 0x01;
    /// Domain bitmask (bits 1..=2).
    const DOMAIN_MASK: u8 = 0x06;
    /// All known flag bits; anything outside this mask is rejected.
    const KNOWN_FLAGS: u8 = FLAG_COMPRESSED | DOMAIN_MASK;
    /// AAD covers magic (16) + flags (1) + key_id (16) = 33 bytes.
    const AAD_LEN: usize = 33;
    /// Full header covers AAD (33) + nonce (12) = 45 bytes.
    const HEADER_LEN: usize = AAD_LEN + 12;
    /// AES-256-GCM authentication tag size.
    const TAG_LEN: usize = 16;
    /// Verification plaintext encrypted into `storage.json`.
    pub(crate) const CHECK_PLAINTEXT: &[u8] = b"MailCraft:storage:v1";

    /// Default Argon2id parameters: 64 MiB, 3 iterations, 1 lane.
    pub const DEFAULT_ARGON2_M_COST: u32 = 65_536;
    pub const DEFAULT_ARGON2_T_COST: u32 = 3;
    pub const DEFAULT_ARGON2_P_COST: u32 = 1;
    /// Minimum accepted Argon2id parameters when loading a manifest.
    const MIN_ARGON2_M_COST: u32 = 8_192;
    const MIN_ARGON2_T_COST: u32 = 1;
    const MIN_ARGON2_P_COST: u32 = 1;

    /// Domain separation for HKDF subkeys and envelope AAD.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Domain {
        /// Account data (inside `.mailcraft` data files or account folders on disk).
        Data,
        /// Root configuration/state documents (`accounts.json`, `rules.json`, `snoozes.json`, etc.).
        Root,
        /// Semantic vector cache blobs.
        Semantic,
        /// Manifest verification token inside `storage.json`.
        Check,
    }

    impl Domain {
        const fn flag_bits(self) -> u8 {
            match self {
                Domain::Data => 0x00,
                Domain::Root => 0x02,
                Domain::Semantic => 0x04,
                Domain::Check => 0x06,
            }
        }

        const fn from_flags(flags: u8) -> Self {
            match flags & DOMAIN_MASK {
                0x00 => Domain::Data,
                0x02 => Domain::Root,
                0x04 => Domain::Semantic,
                _ => Domain::Check,
            }
        }

        const fn hkdf_info(self) -> &'static [u8] {
            match self {
                Domain::Data => b"mailcraft.storage.v1.data",
                Domain::Root => b"mailcraft.storage.v1.root",
                Domain::Semantic => b"mailcraft.storage.v1.semantic",
                Domain::Check => b"mailcraft.storage.v1.check",
            }
        }
    }

    /// A 256-bit storage master key, zeroized automatically on drop and redacted in `Debug`.
    #[derive(Clone, Zeroize, ZeroizeOnDrop)]
    pub struct StorageKey {
        bytes: [u8; 32],
    }

    impl fmt::Debug for StorageKey {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("StorageKey([REDACTED])")
        }
    }

    impl PartialEq for StorageKey {
        fn eq(&self, other: &Self) -> bool {
            // Constant-time byte comparison.
            let mut diff = 0u8;
            for (a, b) in self.bytes.iter().zip(other.bytes.iter()) {
                diff |= a ^ b;
            }
            diff == 0
        }
    }

    impl Eq for StorageKey {}

    impl StorageKey {
        /// Generate a fresh 256-bit random master key using the OS CSPRNG.
        pub fn generate() -> Self {
            let mut bytes = [0u8; 32];
            OsRng.fill_bytes(&mut bytes);
            Self { bytes }
        }

        /// Construct a key from raw bytes.
        pub fn from_bytes(bytes: [u8; 32]) -> Self {
            Self { bytes }
        }

        /// Parse a 256-bit key from 64 hex digits or standard/URL-safe base64.
        pub fn parse(raw: &str) -> Result<Self, String> {
            let s = raw.trim();
            if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
                let mut bytes = [0u8; 32];
                for (i, slot) in bytes.iter_mut().enumerate() {
                    let pair = s.get(i * 2..i * 2 + 2).ok_or_else(|| "invalid hex key".to_string())?;
                    *slot = u8::from_str_radix(pair, 16).map_err(|_| "invalid hex key".to_string())?;
                }
                return Ok(Self { bytes });
            }
            for engine in [&STANDARD, &URL_SAFE, &URL_SAFE_NO_PAD] {
                if let Ok(decoded) = engine.decode(s)
                    && decoded.len() == 32
                {
                    let mut bytes = [0u8; 32];
                    bytes.copy_from_slice(&decoded);
                    return Ok(Self { bytes });
                }
            }
            Err("storage key must be 64 hex characters or 32-byte base64".into())
        }

        /// Lowercase 64-char hex representation, wrapped in `Zeroizing`.
        pub fn to_hex(&self) -> Zeroizing<String> {
            let mut out = String::with_capacity(64);
            for b in self.bytes {
                out.push_str(&format!("{b:02x}"));
            }
            Zeroizing::new(out)
        }

        /// Generate default Argon2id parameters with a fresh 16-byte CSPRNG salt.
        pub fn new_passphrase_kdf() -> KdfParams {
            let mut salt = [0u8; 16];
            OsRng.fill_bytes(&mut salt);
            KdfParams {
                algorithm: "argon2id".into(),
                salt: STANDARD.encode(salt),
                m_cost: DEFAULT_ARGON2_M_COST,
                t_cost: DEFAULT_ARGON2_T_COST,
                p_cost: DEFAULT_ARGON2_P_COST,
            }
        }

        /// Derive a 256-bit master key from `passphrase` using validated Argon2id parameters.
        pub fn derive_passphrase(passphrase: &str, kdf: &KdfParams) -> Result<Self, String> {
            if passphrase.is_empty() {
                return Err("passphrase must not be empty".into());
            }
            if !kdf.algorithm.eq_ignore_ascii_case("argon2id") {
                return Err(format!("unsupported KDF algorithm: {}", kdf.algorithm));
            }
            if kdf.m_cost < MIN_ARGON2_M_COST || kdf.t_cost < MIN_ARGON2_T_COST || kdf.p_cost < MIN_ARGON2_P_COST {
                return Err("KDF parameters are below minimum security thresholds".into());
            }
            let salt = STANDARD.decode(kdf.salt.trim()).map_err(|_| "invalid KDF salt in storage manifest".to_string())?;
            if salt.len() < 16 {
                return Err("KDF salt must be at least 16 bytes".into());
            }
            let params = Params::new(kdf.m_cost, kdf.t_cost, kdf.p_cost, Some(32)).map_err(|e| format!("invalid Argon2id params: {e}"))?;
            let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
            let mut bytes = [0u8; 32];
            argon.hash_password_into(passphrase.as_bytes(), &salt, &mut bytes).map_err(|e| format!("Argon2id derivation failed: {e}"))?;
            Ok(Self { bytes })
        }

        pub(crate) fn as_bytes(&self) -> &[u8; 32] {
            &self.bytes
        }
    }

    #[derive(Zeroize, ZeroizeOnDrop)]
    struct Subkeys {
        data: [u8; 32],
        root: [u8; 32],
        semantic: [u8; 32],
        check: [u8; 32],
    }

    struct CryptoInner {
        key_id: [u8; 16],
        key_id_hex: String,
        mode: EncryptionMode,
        kdf_desc: Option<String>,
        subkeys: Subkeys,
    }

    /// Unlocked cryptographic context for a MailCraft store.
    #[derive(Clone)]
    pub struct StorageCrypto {
        inner: Arc<CryptoInner>,
    }

    impl fmt::Debug for StorageCrypto {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("StorageCrypto").field("key_id", &self.inner.key_id_hex).field("mode", &self.inner.mode).finish_non_exhaustive()
        }
    }

    impl StorageCrypto {
        /// Derive domain-separated subkeys from `master` and `key_id`.
        pub fn new(master: &StorageKey, key_id: [u8; 16], mode: EncryptionMode, kdf_desc: Option<String>) -> Result<Self, String> {
            let hk = Hkdf::<Sha256>::new(Some(&key_id), master.as_bytes());
            let derive = |domain: Domain| -> Result<[u8; 32], String> {
                let mut okm = [0u8; 32];
                hk.expand(domain.hkdf_info(), &mut okm).map_err(|_| "HKDF expansion failed".to_string())?;
                Ok(okm)
            };
            let subkeys = Subkeys {
                data: derive(Domain::Data)?,
                root: derive(Domain::Root)?,
                semantic: derive(Domain::Semantic)?,
                check: derive(Domain::Check)?,
            };
            let key_id_hex = hex_16(&key_id);
            Ok(Self { inner: Arc::new(CryptoInner { key_id, key_id_hex, mode, kdf_desc, subkeys }) })
        }

        pub fn key_id(&self) -> &str {
            &self.inner.key_id_hex
        }

        pub fn key_id_bytes(&self) -> [u8; 16] {
            self.inner.key_id
        }

        pub fn mode(&self) -> EncryptionMode {
            self.inner.mode
        }

        pub fn kdf_desc(&self) -> Option<&str> {
            self.inner.kdf_desc.as_deref()
        }

        fn cipher(&self, domain: Domain) -> io::Result<Aes256Gcm> {
            let raw = match domain {
                Domain::Data => &self.inner.subkeys.data,
                Domain::Root => &self.inner.subkeys.root,
                Domain::Semantic => &self.inner.subkeys.semantic,
                Domain::Check => &self.inner.subkeys.check,
            };
            Aes256Gcm::new_from_slice(raw).map_err(|_| io::Error::other("invalid AES-256 key length"))
        }

        /// Encrypt `payload` into a MailCraft v1 authenticated envelope under `domain`.
        pub fn encrypt(&self, domain: Domain, payload: &[u8], compressed: bool) -> io::Result<Vec<u8>> {
            let flags = domain.flag_bits() | if compressed { FLAG_COMPRESSED } else { 0 };
            let mut nonce_bytes = [0u8; 12];
            OsRng.fill_bytes(&mut nonce_bytes);

            let mut out = Vec::with_capacity(HEADER_LEN.saturating_add(payload.len()).saturating_add(TAG_LEN));
            out.extend_from_slice(ENCRYPTED);
            out.push(flags);
            out.extend_from_slice(&self.inner.key_id);
            out.extend_from_slice(&nonce_bytes);

            let aad = out.get(..AAD_LEN).ok_or_else(|| io::Error::other("envelope header too short"))?;
            let cipher = self.cipher(domain)?;
            let ct = cipher
                .encrypt(Nonce::from_slice(&nonce_bytes), Payload { msg: payload, aad })
                .map_err(|_| io::Error::other("AES-256-GCM encryption failed"))?;
            out.extend_from_slice(&ct);
            Ok(out)
        }

        /// Decrypt a MailCraft v1 authenticated envelope, verifying `expected_domain` and `key_id`.
        /// Returns `(payload, compressed)`.
        pub fn decrypt(&self, expected_domain: Domain, envelope: &[u8]) -> io::Result<(Vec<u8>, bool)> {
            let Some(rest) = envelope.strip_prefix(ENCRYPTED) else {
                return Err(locked_io("not an encrypted MailCraft envelope"));
            };
            if envelope.len() < HEADER_LEN + TAG_LEN {
                return Err(locked_io("encrypted envelope is truncated"));
            }
            let flags = *rest.first().ok_or_else(|| locked_io("encrypted envelope missing flags"))?;
            if flags & !KNOWN_FLAGS != 0 {
                return Err(locked_io("encrypted envelope uses unsupported flags"));
            }
            let domain = Domain::from_flags(flags);
            if domain != expected_domain {
                return Err(locked_io("encrypted envelope domain mismatch"));
            }
            let key_id = envelope.get(17..33).ok_or_else(|| locked_io("encrypted envelope missing key id"))?;
            if key_id != self.inner.key_id {
                return Err(locked_io("encrypted with a different storage key"));
            }
            let aad = envelope.get(..AAD_LEN).ok_or_else(|| locked_io("encrypted envelope missing header"))?;
            let nonce = envelope.get(AAD_LEN..HEADER_LEN).ok_or_else(|| locked_io("encrypted envelope missing nonce"))?;
            let ct = envelope.get(HEADER_LEN..).ok_or_else(|| locked_io("encrypted envelope missing ciphertext"))?;
            let cipher = self.cipher(expected_domain)?;
            let plain = cipher
                .decrypt(Nonce::from_slice(nonce), Payload { msg: ct, aad })
                .map_err(|_| locked_io("decryption failed (wrong key or tampered data)"))?;
            Ok((plain, flags & FLAG_COMPRESSED != 0))
        }

        /// Encrypt a semantic vector cache blob using the store's `Domain::Semantic` subkey.
        pub fn encrypt_semantic(&self, payload: &[u8]) -> io::Result<Vec<u8>> {
            self.encrypt(Domain::Semantic, payload, false)
        }

        /// Decrypt a semantic vector cache blob using the store's `Domain::Semantic` subkey.
        pub fn decrypt_semantic(&self, envelope: &[u8]) -> io::Result<Vec<u8>> {
            let (plain, _) = self.decrypt(Domain::Semantic, envelope)?;
            Ok(plain)
        }
    }

    /// Generate a fresh random 16-byte key identifier.
    pub(crate) fn random_key_id() -> [u8; 16] {
        let mut id = [0u8; 16];
        OsRng.fill_bytes(&mut id);
        id
    }

    pub(crate) fn hex_16(bytes: &[u8; 16]) -> String {
        let mut out = String::with_capacity(32);
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }

    pub(crate) fn parse_hex_16(s: &str) -> Result<[u8; 16], String> {
        let s = s.trim();
        if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid keyId in storage.json".into());
        }
        let mut out = [0u8; 16];
        for (i, slot) in out.iter_mut().enumerate() {
            let pair = s.get(i * 2..i * 2 + 2).ok_or_else(|| "invalid keyId".to_string())?;
            *slot = u8::from_str_radix(pair, 16).map_err(|_| "invalid keyId".to_string())?;
        }
        Ok(out)
    }

    /// Live encryption state shared across a `Store` and its backends (`Files::Disk`, `Packs`).
    #[derive(Clone, Debug)]
    pub(crate) enum CryptoState {
        Plain,
        Locked { manifest: StorageManifest },
        Unlocked(StorageCrypto),
    }

    /// Thread-safe handle to a store's encryption state.
    #[derive(Clone, Debug)]
    pub(crate) struct CryptoSlot(Arc<RwLock<CryptoState>>);

    impl Default for CryptoSlot {
        fn default() -> Self {
            Self(Arc::new(RwLock::new(CryptoState::Plain)))
        }
    }

    impl CryptoSlot {
        /// Load `<root>/storage.json` if present and optionally unlock with `key`.
        pub(crate) fn open(root: &Path, key: Option<&StorageKey>) -> crate::Result<Self> {
            let Some(manifest) = StorageManifest::read(root)? else {
                return Ok(Self::default());
            };
            if !manifest.enabled {
                return Ok(Self::default());
            }
            if let Some(k) = key {
                match manifest.verify(k) {
                    Ok(crypto) => Ok(Self(Arc::new(RwLock::new(CryptoState::Unlocked(crypto))))),
                    Err(reason) => Err(crate::StoreError::Locked { path: root.join(super::MANIFEST_FILE).display().to_string(), reason }),
                }
            } else {
                Ok(Self(Arc::new(RwLock::new(CryptoState::Locked { manifest }))))
            }
        }

        pub(crate) fn state(&self) -> CryptoState {
            self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        }

        pub(crate) fn set(&self, state: CryptoState) {
            *self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner) = state;
        }

        pub(crate) fn status(&self) -> EncryptionStatus {
            match &*self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner) {
                CryptoState::Plain => EncryptionStatus::default(),
                CryptoState::Locked { manifest } => EncryptionStatus {
                    enabled: true,
                    unlocked: false,
                    mode: Some(manifest.mode),
                    key_id: Some(manifest.key_id.clone()),
                    algorithm: "AES-256-GCM".into(),
                    kdf: manifest.kdf.as_ref().map(KdfParams::describe),
                },
                CryptoState::Unlocked(c) => EncryptionStatus {
                    enabled: true,
                    unlocked: true,
                    mode: Some(c.mode()),
                    key_id: Some(c.key_id().to_string()),
                    algorithm: "AES-256-GCM".into(),
                    kdf: c.kdf_desc().map(str::to_string),
                },
            }
        }

        /// Obtain the unlocked crypto context if encryption is enabled, `None` when plain, or
        /// `PermissionDenied` (`LockedIo`) if the store is locked.
        pub(crate) fn for_write(&self) -> io::Result<Option<StorageCrypto>> {
            match &*self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner) {
                CryptoState::Plain => Ok(None),
                CryptoState::Unlocked(c) => Ok(Some(c.clone())),
                CryptoState::Locked { .. } => Err(locked_io("unlock storage with its encryption key before writing")),
            }
        }

        /// Decrypt `bytes` when it starts with `ENCRYPTED`; pass through plain data when unlocked
        /// or plain. Refuses encrypted bytes when locked or plain (no key).
        pub(crate) fn read_bytes(&self, domain: Domain, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
            if !bytes.starts_with(ENCRYPTED) {
                return Ok(bytes);
            }
            match &*self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner) {
                CryptoState::Unlocked(c) => {
                    let (payload, compressed) = c.decrypt(domain, &bytes)?;
                    if compressed { inflate_payload(&payload) } else { Ok(payload) }
                }
                CryptoState::Locked { .. } => Err(locked_io("storage is encrypted and locked; unlock with its encryption key")),
                CryptoState::Plain => Err(locked_io("file is encrypted but no storage key is loaded (storage.json missing or disabled)")),
            }
        }

        /// Encrypt `bytes` for disk storage when encryption is enabled; returns `bytes` unchanged
        /// when plain, or errors when locked.
        pub(crate) fn write_bytes<'a>(&self, domain: Domain, bytes: &'a [u8]) -> io::Result<std::borrow::Cow<'a, [u8]>> {
            match self.for_write()? {
                Some(c) => Ok(c.encrypt(domain, bytes, false)?.into()),
                None => Ok(bytes.into()),
            }
        }

        /// Determine the domain for a file path relative to `root`: files directly inside `root`
        /// (like `accounts.json`, `rules.json`) use `Domain::Root`; files inside subdirectories
        /// use `Domain::Data`.
        pub(crate) fn domain_for(root: &Path, path: &Path) -> Domain {
            match path.strip_prefix(root) {
                Ok(rel) if rel.components().count() <= 1 => Domain::Root,
                _ => Domain::Data,
            }
        }
    }

    /// Inflate a raw deflate payload from an encrypted envelope, bounded by `INFLATE_MAX`.
    pub(crate) fn inflate_payload(stream: &[u8]) -> io::Result<Vec<u8>> {
        use std::io::Read;
        const INFLATE_MAX: u64 = 1 << 30;
        let mut out = Vec::with_capacity(stream.len().saturating_mul(3).min(64 << 20));
        flate2::read::DeflateDecoder::new(stream).take(INFLATE_MAX + 1).read_to_end(&mut out)?;
        if out.len() as u64 > INFLATE_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a compressed file is too big"));
        }
        Ok(out)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

/// Minimal stub on wasm32 (browser cache lives in memory).
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug, Default)]
pub(crate) struct CryptoSlot;

#[cfg(target_arch = "wasm32")]
impl CryptoSlot {
    pub(crate) fn status(&self) -> EncryptionStatus {
        EncryptionStatus::default()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
