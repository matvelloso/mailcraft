//! Offline semantic and hybrid search for `mailcraft-cli mcp` (when MailCraft is closed, or
//! directly in local tests). Uses the same pinned Multilingual E5 Small bundle and encrypted
//! per-account vector cache as the desktop app, plus `StorageCrypto` fallback when local storage
//! encryption is enabled without an OS keychain.

use mailcraft_engine::agents::{AgentSemanticSnapshot, SemanticMode};
use mailcraft_engine::store::Store;
use serde_json::{Value, json};

/// Tool schema for `semantic_search` exposed on the MCP server.
pub(super) fn tool_schema() -> Value {
    json!({
        "name": "semantic_search",
        "title": "Semantic & hybrid search",
        "description": "Meaning-based (offline Multilingual E5 Small embeddings) and hybrid (vector + keyword RRF) search across mail, calendar events, tasks, and notes. Understands paraphrases and synonyms, supports combining structured mail filters (`filter`, e.g. `from:ana has:attachment after:2026-01-01`), and excludes hidden accounts, Trash, Junk, and encrypted mail bodies.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Natural-language search query (may also include structured mail operators like `from:ana`)."},
                "filter": {"type": "string", "description": "Optional structured mail filter applied before semantic ranking (e.g. `from:zoe is:unread has:attachment`)."},
                "mode": {"type": "string", "enum": ["hybrid", "semantic"], "description": "`hybrid` (default, vector + keyword Reciprocal Rank Fusion) or `semantic` (pure vector similarity)."},
                "sources": {
                    "type": "array",
                    "items": {"type": "string", "enum": ["all", "mail", "events", "tasks", "notes"]},
                    "description": "Which local data sources to search (default: all — mail, events, tasks, notes)."
                },
                "account": {"type": "string", "description": "Limit to this account's id."},
                "folder": {"type": "string", "description": "Limit mail results to this folder path (requires `account`)."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Maximum results to return (default 20)."}
            },
            "required": ["query"],
            "additionalProperties": false
        },
        "annotations": {
            "title": "Semantic & hybrid search",
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }
    })
}

/// Cached local semantic search engine kept across MCP calls while `mailcraft-cli mcp` runs.
#[derive(Default)]
pub(super) struct SemanticEngine {
    #[cfg(feature = "semantic")]
    encoder: Option<(std::path::PathBuf, mailcraft_semantic::Encoder)>,
    #[cfg(feature = "semantic")]
    mem_vectors: std::collections::HashMap<[u8; 32], Vec<f32>>,
}

impl SemanticEngine {
    pub(super) fn run(&mut self, store: &Store, snap: &AgentSemanticSnapshot) -> Result<Value, String> {
        #[cfg(feature = "semantic")]
        {
            self.run_local(store, snap)
        }
        #[cfg(not(feature = "semantic"))]
        {
            let _ = store;
            fallback_unavailable(
                snap,
                "this mailcraft-cli build does not include the local semantic search engine (rebuild with `--features semantic` or open MailCraft with semantic search)",
            )
        }
    }
}

/// Graceful fallback when semantic inference is unavailable: keyword hits in `hybrid` mode with
/// `semanticAvailable: false`, or an informative error in pure `semantic` mode.
pub(super) fn fallback_unavailable(snap: &AgentSemanticSnapshot, reason: &str) -> Result<Value, String> {
    if snap.mode == SemanticMode::Semantic {
        return Err(reason.into());
    }
    let mut results = Vec::new();
    for (_, meta) in snap.keyword_hits.iter().take(snap.limit) {
        results.push(json!({
            "source": "mail",
            "score": 1.0,
            "snippet": meta.get("preview").and_then(Value::as_str).unwrap_or_default(),
            "item": meta,
        }));
    }
    for item in snap.pim_items.iter().filter(|i| i.keyword_rank.is_some()) {
        if results.len() >= snap.limit {
            break;
        }
        results.push(json!({
            "source": item.source.code(),
            "score": 1.0,
            "snippet": item.passage.chars().take(240).collect::<String>(),
            "item": item.metadata,
        }));
    }
    Ok(json!({
        "query": snap.raw_query,
        "semanticQuery": snap.semantic_query,
        "mode": snap.mode.code(),
        "sources": snap.sources.iter().map(|s| s.code()).collect::<Vec<_>>(),
        "semanticAvailable": false,
        "fallback": "keyword",
        "reason": reason,
        "processed": results.len(),
        "limited": snap.limited,
        "found": results.len(),
        "results": results,
    }))
}

#[cfg(feature = "semantic")]
mod local {
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::path::PathBuf;

    use aes_gcm::{
        Aes256Gcm, KeyInit, Nonce,
        aead::{Aead, AeadCore, OsRng},
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    use mailcraft_engine::agents::{AgentSemanticSnapshot, SemanticMode};
    use mailcraft_engine::model::SharedSummary;
    use mailcraft_engine::store::Store;
    use mailcraft_engine::store::search::Reader;
    use mailcraft_semantic::{DIM, Encoder, dot};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};

    use super::{SemanticEngine, fallback_unavailable};

    const CACHE_FILE: &str = "semantic-e5-614241f6-v1.json";
    const CACHE_SERVICE: &str = "MailCraft.Semantic.v1";
    const CACHE_MAX: usize = 8_192;
    const RECORD: usize = 32 + DIM * 4;

    /// Locate the pinned Multilingual E5 Small bundle using the same precedence as the desktop app.
    pub(super) fn bundle_dir() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("MAILCRAFT_SEMANTIC_MODEL") {
            let p = PathBuf::from(path);
            if p.is_dir() {
                return Some(p);
            }
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let beside = dir.join("semantic-model");
            if beside.is_dir() {
                return Some(beside);
            }
        }
        #[cfg(debug_assertions)]
        {
            let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/semantic-bench/bundle");
            if dev.is_dir() {
                return Some(dev);
            }
        }
        downloaded_model_dir().filter(|dir| dir.join("verified").is_file())
    }

    fn downloaded_model_dir() -> Option<PathBuf> {
        let root = if cfg!(windows) {
            PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        } else {
            PathBuf::from(std::env::var_os("HOME")?).join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".local/share" })
        };
        let manifest = mailcraft_semantic::manifest().ok()?;
        Some(root.join("MailCraft/models").join(manifest["revision"].as_str()?))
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
                CacheCipher::Storage(crypto) => Some(STANDARD.encode(crypto.encrypt_semantic(plain).ok()?)),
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

    struct VectorCache {
        fifo: VecDeque<[u8; 32]>,
        vectors: HashMap<[u8; 32], Vec<f32>>,
        cipher: Option<CacheCipher>,
        dirty: bool,
    }

    impl VectorCache {
        fn open(store: &Store, account: &str) -> Self {
            let cipher = open_cache_cipher(store, account);
            let mut cache = Self { fifo: VecDeque::new(), vectors: HashMap::new(), cipher, dirty: false };
            if let Some(c) = &cache.cipher
                && let Ok(Some(raw)) = store.load_account_doc_bytes(account, CACHE_FILE)
                && raw.len() <= CACHE_MAX * RECORD * 2
                && let Ok(encoded) = serde_json::from_slice::<String>(&raw)
                && let Some(plain) = c.decrypt(&encoded)
                && plain.len().is_multiple_of(RECORD)
                && plain.len() <= CACHE_MAX * RECORD
            {
                for row in plain.as_chunks::<RECORD>().0 {
                    let mut digest = [0u8; 32];
                    digest.copy_from_slice(&row[..32]);
                    let vec = row[32..].as_chunks::<4>().0.iter().map(|v| f32::from_le_bytes(*v)).collect();
                    cache.fifo.push_back(digest);
                    cache.vectors.insert(digest, vec);
                }
            }
            cache
        }

        fn put(&mut self, digest: [u8; 32], vector: Vec<f32>) {
            if self.vectors.len() >= CACHE_MAX
                && let Some(old) = self.fifo.pop_front()
            {
                self.vectors.remove(&old);
            }
            self.fifo.push_back(digest);
            self.vectors.insert(digest, vector);
            self.dirty = true;
        }

        fn save(&mut self, store: &Store, account: &str) {
            if !self.dirty {
                return;
            }
            let Some(c) = &self.cipher else { return };
            let mut plain = Vec::with_capacity(self.vectors.len() * RECORD);
            for (digest, vec) in &self.vectors {
                plain.extend(digest);
                for n in vec {
                    plain.extend(n.to_le_bytes());
                }
            }
            if let Some(encoded) = c.encrypt(&plain)
                && store.save_account_doc(account, CACHE_FILE, &encoded).is_ok()
            {
                self.dirty = false;
            }
        }
    }

    fn open_cache_cipher(store: &Store, account: &str) -> Option<CacheCipher> {
        if store.is_memory() || account == mailcraft_engine::sample::SAMPLE_ACCOUNT {
            return None;
        }
        if std::env::var_os("MAILCRAFT_NO_KEYCHAIN").is_none() {
            let mut id = Sha256::new();
            id.update(store.root().as_os_str().as_encoded_bytes());
            id.update([0]);
            id.update(account);
            if let Ok(entry) = keyring::Entry::new(CACHE_SERVICE, &format!("{:x}", id.finalize())) {
                match entry.get_secret() {
                    Ok(key) => {
                        if let Ok(k) = Aes256Gcm::new_from_slice(&key) {
                            return Some(CacheCipher::Keychain(Box::new(k)));
                        }
                    }
                    Err(keyring::Error::NoEntry) => {
                        let key = Aes256Gcm::generate_key(&mut OsRng);
                        if entry.set_secret(&key).is_ok() {
                            return Some(CacheCipher::Keychain(Box::new(Aes256Gcm::new(&key))));
                        }
                    }
                    Err(_) => {}
                }
            }
        }
        store.storage_crypto().map(CacheCipher::Storage)
    }

    struct Scored {
        id: String,
        source: &'static str,
        vec_score: f32,
        keyword_rank: Option<usize>,
        snippet: String,
        item: Value,
    }

    fn clean(text: &str, max: usize) -> String {
        text.chars().take(max).map(|c| if c.is_control() { ' ' } else { c }).collect()
    }

    fn mail_body(store: &Store, reader: &mut Option<Reader>, m: &SharedSummary) -> String {
        if let Some(reader) = reader
            && let Some(doc) = reader.doc(&m.key)
            && let Ok(Some(blob)) = reader.text(store, doc)
            && !blob.text.trim().is_empty()
        {
            return blob.text;
        }
        if m.size <= 4 * 1024 * 1024
            && let Some(bytes) = store.read_body(&m.key)
        {
            let text = mailcraft_engine::mime::index_doc(&bytes).text;
            if !text.trim().is_empty() {
                return text;
            }
        }
        m.preview.clone()
    }

    impl SemanticEngine {
        pub(super) fn run_local(&mut self, store: &Store, snap: &AgentSemanticSnapshot) -> Result<Value, String> {
            let Some(model_dir) = bundle_dir() else {
                return fallback_unavailable(
                    snap,
                    "local semantic model is not installed yet (download it in MailCraft search or set MAILCRAFT_SEMANTIC_MODEL)",
                );
            };
            if self.encoder.as_ref().is_none_or(|(p, _)| *p != model_dir) {
                let loaded = Encoder::load(&model_dir).map_err(|e| format!("could not load local semantic model: {e}"))?;
                self.encoder = Some((model_dir, loaded));
            }
            let Some((_, model)) = self.encoder.as_ref() else {
                return Err("semantic model failed to initialize".into());
            };
            let query_text = format!("query: {}", snap.semantic_query);
            let mut q_vecs = model.encode(&[query_text.as_str()]).map_err(|e| format!("semantic encode failed: {e}"))?.0;
            let q = q_vecs.pop().ok_or("semantic encoder returned no query vector")?;

            let mut readers: HashMap<String, Option<Reader>> = HashMap::new();
            let mut caches: HashMap<String, VectorCache> = HashMap::new();
            let mut scored: Vec<Scored> = Vec::new();
            let mut limited = snap.limited;
            let mut processed = 0usize;

            for (summary, meta) in &snap.candidates {
                let reader = readers.entry(summary.key.account.clone()).or_insert_with(|| Reader::open(store, &summary.key.account).ok().flatten());
                let text = mail_body(store, reader, summary);
                let header =
                    format!("passage: {} {} {}\n", clean(&summary.subject, 160), clean(&summary.from.name, 60), clean(&summary.from.email, 100));
                let Ok((passages, cut)) = model.passages(&header, &text) else { continue };
                limited |= cut;
                let cache = caches.entry(summary.key.account.clone()).or_insert_with(|| VectorCache::open(store, &summary.key.account));
                let mut best: Option<(f32, String)> = None;
                for passage in passages {
                    let digest: [u8; 32] = Sha256::digest(passage.as_bytes()).into();
                    let score = if let Some(vec) = cache.vectors.get(&digest).or_else(|| self.mem_vectors.get(&digest)) {
                        dot(&q, vec)
                    } else {
                        let Ok(mut out) = model.encode(&[passage.as_str()]) else { continue };
                        let Some(vec) = out.0.pop() else { continue };
                        let s = dot(&q, &vec);
                        if cache.cipher.is_some() {
                            cache.put(digest, vec);
                        } else {
                            if self.mem_vectors.len() >= 16_384 {
                                self.mem_vectors.clear();
                            }
                            self.mem_vectors.insert(digest, vec);
                        }
                        s
                    };
                    if best.as_ref().is_none_or(|(b, _)| score > *b) {
                        let snippet = clean(passage.strip_prefix(&header).unwrap_or(&passage), 240);
                        best = Some((score, snippet));
                    }
                }
                processed += 1;
                if let Some((score, snippet)) = best {
                    let kw_rank = snap.keyword_hits.iter().position(|(m, _)| m.key == summary.key);
                    scored.push(Scored {
                        id: summary.key.to_id(),
                        source: "mail",
                        vec_score: score,
                        keyword_rank: kw_rank,
                        snippet,
                        item: meta.clone(),
                    });
                }
            }

            for pim in &snap.pim_items {
                let header = format!("passage: {}\n", clean(pim.source.code(), 32));
                let Ok((passages, cut)) = model.passages(&header, &pim.passage) else { continue };
                limited |= cut;
                let cache = caches.entry(pim.account.clone()).or_insert_with(|| VectorCache::open(store, &pim.account));
                let mut best: Option<(f32, String)> = None;
                for passage in passages {
                    let digest: [u8; 32] = Sha256::digest(passage.as_bytes()).into();
                    let score = if let Some(vec) = cache.vectors.get(&digest).or_else(|| self.mem_vectors.get(&digest)) {
                        dot(&q, vec)
                    } else {
                        let Ok(mut out) = model.encode(&[passage.as_str()]) else { continue };
                        let Some(vec) = out.0.pop() else { continue };
                        let s = dot(&q, &vec);
                        if cache.cipher.is_some() {
                            cache.put(digest, vec);
                        } else {
                            if self.mem_vectors.len() >= 16_384 {
                                self.mem_vectors.clear();
                            }
                            self.mem_vectors.insert(digest, vec);
                        }
                        s
                    };
                    if best.as_ref().is_none_or(|(b, _)| score > *b) {
                        let snippet = clean(passage.strip_prefix(&header).unwrap_or(&passage), 240);
                        best = Some((score, snippet));
                    }
                }
                processed += 1;
                if let Some((score, snippet)) = best {
                    scored.push(Scored {
                        id: pim.id.clone(),
                        source: pim.source.code(),
                        vec_score: score,
                        keyword_rank: pim.keyword_rank,
                        snippet,
                        item: pim.metadata.clone(),
                    });
                }
            }

            for (account, mut cache) in caches {
                cache.save(store, &account);
            }

            scored.sort_by(|a, b| b.vec_score.total_cmp(&a.vec_score));

            let results: Vec<Value> = match snap.mode {
                SemanticMode::Semantic => scored
                    .into_iter()
                    .take(snap.limit)
                    .map(|s| {
                        let rounded = (f64::from(s.vec_score) * 10_000.0).round() / 10_000.0;
                        json!({
                            "source": s.source,
                            "score": rounded,
                            "snippet": s.snippet,
                            "item": s.item,
                        })
                    })
                    .collect(),
                SemanticMode::Hybrid => {
                    let mut fused: Vec<(f32, Value)> = Vec::new();
                    let mut seen = HashSet::new();
                    for (vec_rank, s) in scored.into_iter().enumerate() {
                        seen.insert(s.id.clone());
                        let rrf = 1.0 / (61 + vec_rank) as f32 + s.keyword_rank.map_or(0.0, |k| 1.0 / (61 + k) as f32);
                        let sim = (f64::from(s.vec_score) * 10_000.0).round() / 10_000.0;
                        let rrf_round = (f64::from(rrf) * 100_000.0).round() / 100_000.0;
                        fused.push((
                            rrf,
                            json!({
                                "source": s.source,
                                "score": rrf_round,
                                "similarity": sim,
                                "keywordRank": s.keyword_rank,
                                "snippet": s.snippet,
                                "item": s.item,
                            }),
                        ));
                    }
                    for (kw_rank, (m, meta)) in snap.keyword_hits.iter().enumerate() {
                        if seen.insert(m.key.to_id()) {
                            let rrf = 1.0 / (61 + kw_rank) as f32;
                            let rrf_round = (f64::from(rrf) * 100_000.0).round() / 100_000.0;
                            fused.push((
                                rrf,
                                json!({
                                    "source": "mail",
                                    "score": rrf_round,
                                    "keywordRank": kw_rank,
                                    "snippet": clean(&m.preview, 240),
                                    "item": meta,
                                }),
                            ));
                        }
                    }
                    fused.sort_by(|a, b| b.0.total_cmp(&a.0));
                    fused.into_iter().take(snap.limit).map(|(_, v)| v).collect()
                }
            };

            Ok(json!({
                "query": snap.raw_query,
                "semanticQuery": snap.semantic_query,
                "mode": snap.mode.code(),
                "sources": snap.sources.iter().map(|s| s.code()).collect::<Vec<_>>(),
                "semanticAvailable": true,
                "processed": processed,
                "limited": limited,
                "found": results.len(),
                "results": results,
            }))
        }
    }
}
