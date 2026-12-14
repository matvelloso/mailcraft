use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use base64::Engine as _;
use mailcraft_model::{AccountConfig, Folder, MessageKey, Summary};

use crate::crypto::{Domain, ENCRYPTED, EncryptionMode, KdfParams, MANIFEST_FILE, StorageCrypto, StorageKey, StorageManifest};
use crate::{FolderState, Store, StoreError};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(1);

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("mailcraft-crypto-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn dir_contains_bytes(dir: &Path, needle: &[u8]) -> bool {
    let Ok(rd) = fs::read_dir(dir) else { return false };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if dir_contains_bytes(&p, needle) {
                return true;
            }
        } else if fs::read(&p).is_ok_and(|b| contains_bytes(&b, needle)) {
            return true;
        }
    }
    false
}

#[test]
fn key_parsing_redaction_and_argon2_derivation() {
    let key = StorageKey::generate();
    assert_eq!(format!("{key:?}"), "StorageKey([REDACTED])");
    let hex = key.to_hex();
    assert_eq!(hex.len(), 64);
    assert_eq!(StorageKey::parse(&hex).unwrap(), key);

    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD.encode(key.as_bytes());
    assert_eq!(StorageKey::parse(&b64).unwrap(), key);
    assert!(StorageKey::parse("not-a-valid-key").is_err());

    // Fast valid Argon2id parameters for unit testing (above minimum thresholds).
    let kdf = KdfParams {
        algorithm: "argon2id".into(),
        salt: base64::engine::general_purpose::STANDARD.encode([42u8; 16]),
        m_cost: 8_192,
        t_cost: 1,
        p_cost: 1,
    };
    let k1 = StorageKey::derive_passphrase("correct horse battery staple", &kdf).unwrap();
    let k2 = StorageKey::derive_passphrase("correct horse battery staple", &kdf).unwrap();
    let k3 = StorageKey::derive_passphrase("wrong passphrase", &kdf).unwrap();
    assert_eq!(k1, k2);
    assert_ne!(k1, k3);
    assert!(StorageKey::derive_passphrase("", &kdf).is_err());
}

#[test]
fn envelope_roundtrip_domain_separation_and_tamper_detection() {
    let key = StorageKey::generate();
    let (manifest, crypto) = StorageManifest::create(&key, EncryptionMode::Keychain, None).unwrap();
    assert_eq!(manifest.verify(&key).unwrap().key_id(), crypto.key_id());
    assert!(manifest.verify(&StorageKey::generate()).is_err());

    let msg = b"Confidential project roadmap and budget figures";
    for (domain, compressed) in [(Domain::Data, false), (Domain::Data, true), (Domain::Root, false), (Domain::Semantic, false)] {
        let env = crypto.encrypt(domain, msg, compressed).unwrap();
        assert!(env.starts_with(ENCRYPTED));
        assert!(!contains_bytes(&env, b"Confidential"));
        let (plain, got_compressed) = crypto.decrypt(domain, &env).unwrap();
        assert_eq!(plain, msg);
        assert_eq!(got_compressed, compressed);

        // Domain substitution must fail.
        let other_domain = if domain == Domain::Data { Domain::Root } else { Domain::Data };
        assert!(crypto.decrypt(other_domain, &env).is_err());

        // Flipping any byte in header, flags, key_id, nonce, ciphertext, or tag must fail.
        for idx in [16, 17, 32, 33, 44, 45, env.len() - 1] {
            let mut bad = env.clone();
            bad[idx] ^= 0x01;
            let err = crypto.decrypt(domain, &bad).unwrap_err();
            assert!(crate::is_locked_io(&err), "tamper at byte {idx} must be LockedIo");
        }
    }

    // Wrong key must fail even with same key_id.
    let other_key = StorageKey::generate();
    let other = StorageCrypto::new(&other_key, crypto.key_id_bytes(), EncryptionMode::Keychain, None).unwrap();
    let env = crypto.encrypt(Domain::Data, msg, false).unwrap();
    assert!(other.decrypt(Domain::Data, &env).is_err());
}

#[test]
fn packed_store_encrypt_rekey_decrypt_and_zero_plaintext_leak() {
    let root = temp_dir("packed");
    let files = root.join("Files");

    let canary_email = "zoe-canary@secret-vault.example";
    let canary_subj = "CANARY_MERGER_TERM_SHEET_98765";
    let canary_body = "CANARY_CONFIDENTIAL_PAYLOAD_XYZ123";
    let canary_rule = "CANARY_VIP_FILTER_RULE";
    // Large body (>64 KiB) to exercise redb pieced storage under encryption.
    let large_body = format!("Subject: Large Attachment\r\n\r\n{canary_body}\r\n{}", "A1B2C3D4".repeat(12_000));
    let small_body = format!("Subject: {canary_subj}\r\nFrom: {canary_email}\r\n\r\n{canary_body}\r\n");

    let k_small = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let k_large = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 2 };

    // 1. Seed a plain store first.
    {
        let store = Store::open_packed(&root, &files).unwrap();
        assert!(!store.encryption_status().enabled);
        let acc = AccountConfig { id: "a1".into(), email: canary_email.into(), ..Default::default() };
        store.save_accounts(&[acc]).unwrap();
        store.save_doc("rules.json", &vec![canary_rule]).unwrap();
        store.save_folders("a1", &[Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() }]).unwrap();
        let state = FolderState {
            validity: 1,
            uid_next: 3,
            messages: vec![
                Summary { key: k_small.clone(), subject: canary_subj.into(), ..Default::default() }.into(),
                Summary { key: k_large.clone(), subject: "Large Attachment".into(), ..Default::default() }.into(),
            ],
            ..Default::default()
        };
        store.save_folder("a1", "INBOX", &state).unwrap();
        store.write_body(&k_small, small_body.as_bytes()).unwrap();
        store.write_body(&k_large, large_body.as_bytes()).unwrap();
        store.seal_all().unwrap();
    }

    // Confirm canary IS present before encryption (sanity check on our leak detector).
    assert!(contains_bytes(&fs::read(root.join("accounts.json")).unwrap(), canary_email.as_bytes()));

    // 2. Enable encryption and migrate existing data.
    let key1 = StorageKey::generate();
    {
        let store = Store::open_packed(&root, &files).unwrap();
        let (status, report) = store.enable_encryption(&key1, EncryptionMode::Keychain, None).unwrap();
        assert!(status.enabled && status.unlocked);
        assert_eq!(status.mode, Some(EncryptionMode::Keychain));
        assert!(report.root_files >= 2, "accounts.json + rules.json migrated: {report:?}");
        assert!(report.data_file_entries >= 4, "data file entries migrated: {report:?}");
        store.seal_all().unwrap();
    }

    // 3. ZERO plaintext leak anywhere in root files or `.mailcraft` databases!
    assert!(root.join(MANIFEST_FILE).is_file());
    for canary in [canary_email.as_bytes(), canary_subj.as_bytes(), canary_body.as_bytes(), canary_rule.as_bytes()] {
        assert!(!contains_bytes(&fs::read(root.join("accounts.json")).unwrap(), canary), "accounts.json leaked plaintext");
        assert!(!contains_bytes(&fs::read(root.join("rules.json")).unwrap(), canary), "rules.json leaked plaintext");
        assert!(!dir_contains_bytes(&files, canary), "data files leaked plaintext (even in freelist!)");
    }

    // 4. Opening without key must be Locked and MUST NOT rename files to .bad or .damaged!
    {
        let locked = Store::open_packed(&root, &files).unwrap();
        assert!(locked.is_locked());
        assert!(matches!(locked.load_accounts(), Err(StoreError::Locked { .. })));
        assert!(matches!(locked.load_body(&k_small), Err(StoreError::Locked { .. })));
        assert!(matches!(locked.write_body(&k_small, b"nope"), Err(StoreError::Locked { .. })));
        assert!(!root.join("accounts.json.bad").exists(), "locked file must never be marked .bad");
        assert!(
            fs::read_dir(&files).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".damaged")),
            "locked data file must never be marked .damaged"
        );

        // Wrong key fails cleanly.
        assert!(matches!(locked.unlock(&StorageKey::generate()), Err(StoreError::Locked { .. })));
        assert!(locked.is_locked());

        // Right key unlocks and everything reads back identically (including pieced large body).
        let status = locked.unlock(&key1).unwrap();
        assert!(status.enabled && status.unlocked);
        assert_eq!(locked.load_accounts().unwrap()[0].email, canary_email);
        assert_eq!(locked.load_doc::<Vec<String>>("rules.json").unwrap(), vec![canary_rule]);
        assert_eq!(locked.load_body(&k_small).unwrap().as_deref(), Some(small_body.as_bytes()));
        assert_eq!(locked.load_body(&k_large).unwrap().as_deref(), Some(large_body.as_bytes()));

        // Compaction, recompress, and health checks work seamlessly on encrypted data files.
        let health = locked.data_file_health("a1").unwrap().unwrap();
        assert!(health.files >= 4);
        assert!(locked.recompress_data_file("a1", &AtomicBool::new(false), &mut |_| {}).unwrap().is_some());
        assert!(locked.compact_data_file("a1").unwrap().is_some());
        assert!(locked.copy_data_file("a1", &mut |_| true, &mut || true).unwrap().is_some());
        assert_eq!(locked.load_body(&k_large).unwrap().as_deref(), Some(large_body.as_bytes()));
    }

    // 5. Rekey with a passphrase-derived key.
    let kdf = KdfParams {
        algorithm: "argon2id".into(),
        salt: base64::engine::general_purpose::STANDARD.encode([7u8; 16]),
        m_cost: 8_192,
        t_cost: 1,
        p_cost: 1,
    };
    let key2 = StorageKey::derive_passphrase("new-vault-passphrase!", &kdf).unwrap();
    {
        let store = Store::open_packed_with_key(&root, &files, Some(&key1)).unwrap();
        let (status, _) = store.rekey_encryption(&key2, EncryptionMode::Passphrase, Some(kdf.clone())).unwrap();
        assert_eq!(status.mode, Some(EncryptionMode::Passphrase));
        assert!(status.kdf.is_some());
        store.seal_all().unwrap();
    }

    // Old key must now fail; new key must succeed; still zero plaintext leak.
    assert!(matches!(Store::open_packed_with_key(&root, &files, Some(&key1)), Err(StoreError::Locked { .. })));
    assert!(!dir_contains_bytes(&files, canary_body.as_bytes()));
    {
        let store = Store::open_packed_with_key(&root, &files, Some(&key2)).unwrap();
        assert_eq!(store.load_body(&k_small).unwrap().as_deref(), Some(small_body.as_bytes()));
        assert_eq!(store.load_body(&k_large).unwrap().as_deref(), Some(large_body.as_bytes()));

        // 6. Disable encryption -> decrypts cleanly and removes storage.json.
        let (status, _) = store.disable_encryption().unwrap();
        assert!(!status.enabled && status.unlocked);
        store.seal_all().unwrap();
    }

    assert!(!root.join(MANIFEST_FILE).exists());
    let plain = Store::open_packed(&root, &files).unwrap();
    assert!(!plain.encryption_status().enabled);
    assert_eq!(plain.load_accounts().unwrap()[0].email, canary_email);
    assert_eq!(plain.load_body(&k_small).unwrap().as_deref(), Some(small_body.as_bytes()));
    assert_eq!(plain.load_body(&k_large).unwrap().as_deref(), Some(large_body.as_bytes()));
    drop(plain);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn search_index_is_encrypted_and_never_set_aside_when_locked() {
    use crate::search::{Field, Reader, Writer};
    use mailcraft_model::search::IndexDoc;

    let root = temp_dir("search-enc");
    let files = root.join("Files");
    let key = StorageKey::generate();
    let canary_word = "hyperencryptedcanarytoken";
    let msg_key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };

    {
        let store = Store::open_packed(&root, &files).unwrap();
        store.save_accounts(&[AccountConfig { id: "a1".into(), email: "a1@vault.example".into(), ..Default::default() }]).unwrap();
        store.enable_encryption(&key, EncryptionMode::Keychain, None).unwrap();

        let mut writer = Writer::open(&store, "a1").unwrap();
        let doc = IndexDoc {
            text: format!("Encrypted Index Test {canary_word}"),
            names: vec!["secret-plan.pdf".into()],
            files: 1,
            truncated: false,
            parts_cut: false,
            has_text: true,
        };
        let doc_id = writer.add(&msg_key, 42, 1_700_000_000, &doc).unwrap();
        assert_eq!(writer.flush(&store).unwrap(), Some(1));
        store.seal_all().unwrap();
        assert_eq!(doc_id, 0);
    }

    assert!(!dir_contains_bytes(&files, canary_word.as_bytes()), "search index must not leak plaintext terms");

    // Reopen locked: opening the search reader MUST return Locked (NEVER Damaged / set aside!).
    {
        let locked = Store::open_packed(&root, &files).unwrap();
        assert!(matches!(Reader::open(&locked, "a1"), Err(StoreError::Locked { .. })));

        locked.unlock(&key).unwrap();
        let mut reader = Reader::open(&locked, "a1").unwrap().expect("index must still be intact after locked open");
        let hits: Vec<u32> = reader.word(&locked, Field::Body, canary_word).unwrap().ones().collect();
        assert_eq!(hits, [0]);
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn disk_layout_store_encryption_and_locked_safety() {
    let root = temp_dir("disk");
    let key = StorageKey::generate();
    let canary = "DISK_LAYOUT_SECRET_999";
    let msg_key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 9 };

    {
        let store = Store::open(&root).unwrap();
        store.save_accounts(&[AccountConfig { id: "a1".into(), email: "a@secret.example".into(), ..Default::default() }]).unwrap();
        store.write_body(&msg_key, format!("Subject: {canary}\r\n\r\n{canary}").as_bytes()).unwrap();
        let (status, report) = store.enable_encryption(&key, EncryptionMode::Env, None).unwrap();
        assert!(status.enabled && status.unlocked);
        assert!(report.root_files >= 1 && report.account_files >= 1);
    }

    assert!(!dir_contains_bytes(&root, canary.as_bytes()), "disk files must not leak plaintext");
    assert!(!dir_contains_bytes(&root, b"a@secret.example"));

    let locked = Store::open(&root).unwrap();
    assert!(locked.is_locked());
    assert!(matches!(locked.load_body(&msg_key), Err(StoreError::Locked { .. })));
    locked.unlock(&key).unwrap();
    assert_eq!(locked.load_body(&msg_key).unwrap().as_deref(), Some(format!("Subject: {canary}\r\n\r\n{canary}").as_bytes()));

    let _ = fs::remove_dir_all(&root);
}
