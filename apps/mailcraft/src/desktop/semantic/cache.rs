//! Per-account, encrypted memoization. A vector is never a live message reference.
//! Only the current search snapshot can make a cached passage a result.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, AeadCore, OsRng},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use mailcraft_engine::store::Store;
use mailcraft_semantic::DIM;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

const FILE: &str = "semantic-e5-614241f6-v1.json";
const SERVICE: &str = "MailCraft.Semantic.v1";
const MAX: usize = 8192;
const RECORD: usize = 32 + DIM * 4;

fn entry(store: &Store, account: &str) -> keyring::Result<keyring::Entry> {
    let mut id = Sha256::new();
    id.update(store.root().as_os_str().as_encoded_bytes());
    id.update([0]);
    id.update(account);
    keyring::Entry::new(SERVICE, &format!("{:x}", id.finalize()))
}

fn cipher(store: &Store, account: &str) -> Option<Aes256Gcm> {
    if store.is_memory() || account == mailcraft_engine::sample::SAMPLE_ACCOUNT {
        return None;
    }
    let entry = entry(store, account).ok()?;
    match entry.get_secret() {
        Ok(key) => Aes256Gcm::new_from_slice(&key).ok(),
        Err(keyring::Error::NoEntry) => {
            let key = Aes256Gcm::generate_key(&mut OsRng);
            entry.set_secret(&key).ok()?;
            Some(Aes256Gcm::new(&key))
        }
        Err(_) => None,
    }
}

pub(super) fn clear(store: &Store, account: &str) -> bool {
    let erased = store.save_account_doc(account, FILE, "").is_ok();
    if !store.is_memory()
        && account != mailcraft_engine::sample::SAMPLE_ACCOUNT
        && let Ok(e) = entry(store, account)
    {
        let _ = e.delete_credential();
    }
    erased
}

enum CacheCipher {
    Keychain(Box<Aes256Gcm>),
    Storage(mailcraft_engine::store::StorageCrypto),
}

impl CacheCipher {
    fn encrypt(&self, plain: &[u8]) -> Option<String> {
        match self {
            CacheCipher::Keychain(key) => {
                let iv = Aes256Gcm::generate_nonce(&mut OsRng);
                let data = key.encrypt(&iv, plain).ok()?;
                let mut blob = iv.to_vec();
                blob.extend(data);
                Some(STANDARD.encode(blob))
            }
            CacheCipher::Storage(crypto) => {
                let sealed = crypto.encrypt_semantic(plain).ok()?;
                Some(STANDARD.encode(sealed))
            }
        }
    }

    fn decrypt(&self, encoded: &str) -> Option<Vec<u8>> {
        let blob = STANDARD.decode(encoded).ok()?;
        match self {
            CacheCipher::Keychain(key) => {
                let (iv, data) = blob.split_at_checked(12)?;
                key.decrypt(Nonce::from_slice(iv), data).ok()
            }
            CacheCipher::Storage(crypto) => crypto.decrypt_semantic(&blob).ok(),
        }
    }
}

fn cache_cipher(store: &Store, account: &str) -> Option<CacheCipher> {
    if store.is_memory() || account == mailcraft_engine::sample::SAMPLE_ACCOUNT {
        return None;
    }
    if let Some(key) = cipher(store, account) {
        return Some(CacheCipher::Keychain(Box::new(key)));
    }
    store.storage_crypto().map(CacheCipher::Storage)
}

#[derive(Default)]
pub(super) struct Cache {
    // Only retained while the session's mail and lexical index are unchanged.
    pub revision: Option<(u64, u64)>,
    pub hot: HashMap<mailcraft_engine::model::MessageKey, super::ranking::Indexed>,
    fifo: std::collections::VecDeque<[u8; 32]>,
    pub vectors: HashMap<[u8; 32], Vec<f32>>,
    key: Option<CacheCipher>,
    dirty: usize,
}

impl Cache {
    pub fn open(store: &Store, account: &str) -> Self {
        Self::with_cipher(store, account, cache_cipher(store, account))
    }

    #[cfg(test)]
    fn with_key(store: &Store, account: &str, key: Option<Aes256Gcm>) -> Self {
        Self::with_cipher(store, account, key.map(|k| CacheCipher::Keychain(Box::new(k))))
    }

    fn with_cipher(store: &Store, account: &str, key: Option<CacheCipher>) -> Self {
        let mut cache = Self { key, ..Default::default() };
        if let Some(cipher) = &cache.key
            && let Ok(Some(raw)) = store.load_account_doc_bytes(account, FILE)
            && raw.len() <= MAX * RECORD * 2
            && let Ok(encoded) = serde_json::from_slice::<String>(&raw)
            && let Some(plain) = cipher.decrypt(&encoded)
            && plain.len().is_multiple_of(RECORD)
            && plain.len() <= MAX * RECORD
        {
            for row in plain.as_chunks::<RECORD>().0 {
                let mut digest = [0u8; 32];
                digest.copy_from_slice(&row[..32]);
                let vector = row[32..].as_chunks::<4>().0.iter().map(|v| f32::from_le_bytes(*v)).collect();
                cache.fifo.push_back(digest);
                cache.vectors.insert(digest, vector);
            }
        }
        cache
    }

    pub fn memory_only(&self) -> bool {
        self.key.is_none()
    }

    pub fn put(&mut self, digest: [u8; 32], vector: Vec<f32>) {
        if self.vectors.len() >= MAX
            && let Some(old) = self.fifo.pop_front()
        {
            self.vectors.remove(&old);
        }
        self.fifo.push_back(digest);
        self.vectors.insert(digest, vector);
        self.dirty += 1;
    }

    pub fn save(&mut self, store: &Store, account: &str, force: bool) {
        let Some(key) = &self.key else { return };
        if self.dirty == 0 || (!force && self.dirty < 512) {
            return;
        }
        let mut plain = Vec::with_capacity(self.vectors.len() * RECORD);
        for (digest, vector) in &self.vectors {
            plain.extend(digest);
            for n in vector {
                plain.extend(n.to_le_bytes());
            }
        }
        if let Some(encoded) = key.encrypt(&plain)
            && store.save_account_doc(account, FILE, &encoded).is_ok()
        {
            self.dirty = 0;
            return;
        }
        self.key = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reopen_encrypted_index_offline() {
        let dir = std::env::temp_dir().join(format!("mailcraft-semantic-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let key = Aes256Gcm::generate_key(&mut OsRng);
        let account = mailcraft_engine::sample::SAMPLE_ACCOUNT;
        {
            let store = Store::open(dir.clone()).unwrap();
            let mut cache = Cache::with_key(&store, account, Some(Aes256Gcm::new(&key)));
            cache.put([3; 32], vec![0.5; DIM]);
            cache.save(&store, account, true);
        }
        {
            let store = Store::open(dir.clone()).unwrap();
            let open = || Cache::with_key(&store, account, Some(Aes256Gcm::new(&key)));
            assert_eq!(open().vectors[&[3; 32]][0], 0.5);
            assert!(clear(&store, account));
            assert!(open().vectors.is_empty());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_only_authenticated_vectors() {
        let store = Store::memory();
        let key = Aes256Gcm::generate_key(&mut OsRng);
        let open = || Cache::with_key(&store, "a", Some(Aes256Gcm::new(&key)));
        let mut cache = open();
        cache.put([9; 32], vec![0.25; DIM]);
        cache.save(&store, "a", true);
        assert_eq!(open().vectors[&[9; 32]][0], 0.25);
        assert!(Cache::with_key(&store, "b", Some(Aes256Gcm::new(&key))).vectors.is_empty());
        assert!(Cache::with_key(&store, "a", Some(Aes256Gcm::new(&Aes256Gcm::generate_key(&mut OsRng)))).vectors.is_empty());
        assert!(clear(&store, "a"));
        assert!(open().vectors.is_empty());
    }
}
