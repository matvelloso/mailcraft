//! Background semantic/hybrid search worker for AI agents connected to the open desktop window
//! (`agents.semantic`). Keeps the UI thread completely responsive while running offline E5 Small
//! inference over a pre-filtered [`AgentSemanticSnapshot`].

use craft_control::ControlRequest;
use mailcraft_engine::agents::{AgentSemanticSnapshot, SemanticMode};
use serde_json::{Value, json};

use super::reply;

#[cfg(feature = "semantic")]
pub(super) struct SemanticWorker {
    tx: std::sync::mpsc::Sender<(AgentSemanticSnapshot, ControlRequest)>,
}

#[cfg(not(feature = "semantic"))]
pub(super) struct SemanticWorker;

impl SemanticWorker {
    #[cfg(feature = "semantic")]
    pub(super) fn new() -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<(AgentSemanticSnapshot, ControlRequest)>();
        std::thread::Builder::new().name("agent-semantic".into()).spawn(move || run_worker(rx)).ok()?;
        Some(Self { tx })
    }

    #[cfg(not(feature = "semantic"))]
    pub(super) fn new() -> Option<Self> {
        Some(Self)
    }

    pub(super) fn submit(&self, snapshot: AgentSemanticSnapshot, req: ControlRequest) {
        #[cfg(feature = "semantic")]
        {
            if let Err(err) = self.tx.send((snapshot, req)) {
                reply(&err.0.1, Err("semantic search worker is unavailable".into()));
            }
        }
        #[cfg(not(feature = "semantic"))]
        {
            reply(&req, fallback_unavailable(&snapshot, "this MailCraft build does not include the local semantic search engine"));
        }
    }
}

/// When semantic inference is unavailable (model not installed or feature disabled): return
/// keyword hits for `hybrid` mode with `semanticAvailable: false`, or a helpful error for pure
/// `semantic` mode.
fn fallback_unavailable(snap: &AgentSemanticSnapshot, reason: &str) -> Result<Value, String> {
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
fn run_worker(rx: std::sync::mpsc::Receiver<(AgentSemanticSnapshot, ControlRequest)>) {
    use std::collections::HashMap;
    use std::time::Duration;

    use mailcraft_engine::store::search::Reader;
    use mailcraft_semantic::{Encoder, dot};
    use sha2::{Digest, Sha256};

    let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(3).build() else { return };
    let mut encoder: Option<(std::path::PathBuf, Encoder)> = None;
    let mut mem_vectors: HashMap<[u8; 32], Vec<f32>> = HashMap::new();

    loop {
        let (snap, req) = match rx.recv_timeout(Duration::from_secs(180)) {
            Ok(job) => job,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                encoder = None;
                continue;
            }
            Err(_) => break,
        };
        if req.ticket.is_cancelled() {
            continue;
        }
        let Some(model_dir) = crate::desktop::semantic::bundle_dir() else {
            reply(
                &req,
                fallback_unavailable(
                    &snap,
                    "local semantic model is not installed yet (download it in MailCraft search or set MAILCRAFT_SEMANTIC_MODEL)",
                ),
            );
            continue;
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.install(|| -> Result<Value, String> {
                if encoder.as_ref().is_none_or(|(p, _)| *p != model_dir) {
                    let loaded = Encoder::load(&model_dir).map_err(|e| format!("could not load local semantic model: {e}"))?;
                    encoder = Some((model_dir.clone(), loaded));
                }
                let Some((_, model)) = encoder.as_ref() else {
                    return Err("semantic model failed to initialize".into());
                };
                let query_text = format!("query: {}", snap.semantic_query);
                let mut q_vecs = model.encode(&[query_text.as_str()]).map_err(|e| format!("semantic encode failed: {e}"))?.0;
                let q = q_vecs.pop().ok_or("semantic encoder returned no query vector")?;

                let mut readers: HashMap<String, Option<Reader>> = HashMap::new();
                let mut scored: Vec<ScoredItem> = Vec::new();
                let mut limited = snap.limited;
                let mut processed = 0usize;

                // Score mail candidates.
                for (summary, meta) in &snap.candidates {
                    if req.ticket.is_cancelled() {
                        return Err("cancelled".into());
                    }
                    let text = if let Some(store) = &snap.store {
                        let reader =
                            readers.entry(summary.key.account.clone()).or_insert_with(|| Reader::open(store, &summary.key.account).ok().flatten());
                        extract_mail_body(store, reader, summary)
                    } else {
                        summary.preview.clone()
                    };
                    let header =
                        format!("passage: {} {} {}\n", clean(&summary.subject, 160), clean(&summary.from.name, 60), clean(&summary.from.email, 100));
                    let Ok((passages, cut)) = model.passages(&header, &text) else { continue };
                    limited |= cut;
                    let mut best: Option<(f32, String)> = None;
                    for passage in passages {
                        let digest: [u8; 32] = Sha256::digest(passage.as_bytes()).into();
                        let vec = if let Some(v) = mem_vectors.get(&digest) {
                            v
                        } else {
                            let Ok(mut out) = model.encode(&[passage.as_str()]) else { continue };
                            let Some(v) = out.0.pop() else { continue };
                            if mem_vectors.len() >= 16_384 {
                                mem_vectors.clear();
                            }
                            mem_vectors.entry(digest).or_insert(v)
                        };
                        let score = dot(&q, vec);
                        if best.as_ref().is_none_or(|(b, _)| score > *b) {
                            let snippet = clean(passage.strip_prefix(&header).unwrap_or(&passage), 240);
                            best = Some((score, snippet));
                        }
                    }
                    processed += 1;
                    if let Some((score, snippet)) = best {
                        let kw_rank = snap.keyword_hits.iter().position(|(m, _)| m.key == summary.key);
                        scored.push(ScoredItem {
                            id: summary.key.to_id(),
                            source: "mail",
                            vec_score: score,
                            keyword_rank: kw_rank,
                            snippet,
                            item: meta.clone(),
                        });
                    }
                }

                // Score PIM items (events, tasks, notes).
                for pim in &snap.pim_items {
                    if req.ticket.is_cancelled() {
                        return Err("cancelled".into());
                    }
                    let header = format!("passage: {}\n", clean(pim.source.code(), 32));
                    let Ok((passages, cut)) = model.passages(&header, &pim.passage) else { continue };
                    limited |= cut;
                    let mut best: Option<(f32, String)> = None;
                    for passage in passages {
                        let digest: [u8; 32] = Sha256::digest(passage.as_bytes()).into();
                        let vec = if let Some(v) = mem_vectors.get(&digest) {
                            v
                        } else {
                            let Ok(mut out) = model.encode(&[passage.as_str()]) else { continue };
                            let Some(v) = out.0.pop() else { continue };
                            if mem_vectors.len() >= 16_384 {
                                mem_vectors.clear();
                            }
                            mem_vectors.entry(digest).or_insert(v)
                        };
                        let score = dot(&q, vec);
                        if best.as_ref().is_none_or(|(b, _)| score > *b) {
                            let snippet = clean(passage.strip_prefix(&header).unwrap_or(&passage), 240);
                            best = Some((score, snippet));
                        }
                    }
                    processed += 1;
                    if let Some((score, snippet)) = best {
                        scored.push(ScoredItem {
                            id: pim.id.clone(),
                            source: pim.source.code(),
                            vec_score: score,
                            keyword_rank: pim.keyword_rank,
                            snippet,
                            item: pim.metadata.clone(),
                        });
                    }
                }

                scored.sort_by(|a, b| b.vec_score.total_cmp(&a.vec_score));

                let mut ranked: Vec<(f32, Value)> = match snap.mode {
                    SemanticMode::Semantic => scored
                        .into_iter()
                        .take(snap.limit)
                        .map(|s| {
                            let rounded = (f64::from(s.vec_score) * 10_000.0).round() / 10_000.0;
                            (
                                s.vec_score,
                                json!({
                                    "source": s.source,
                                    "score": rounded,
                                    "snippet": s.snippet,
                                    "item": s.item,
                                }),
                            )
                        })
                        .collect(),
                    SemanticMode::Hybrid => {
                        let mut fused: Vec<(f32, Value)> = Vec::new();
                        let mut seen_ids = std::collections::HashSet::new();
                        for (vec_rank, s) in scored.into_iter().enumerate() {
                            seen_ids.insert(s.id.clone());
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
                            if seen_ids.insert(m.key.to_id()) {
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
                        fused.truncate(snap.limit);
                        fused
                    }
                };

                let results: Vec<Value> = ranked.drain(..).map(|(_, v)| v).collect();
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
            })
        }));

        match result {
            Ok(res) => reply(&req, res),
            Err(_) => {
                encoder = None;
                reply(&req, Err("semantic search failed unexpectedly".into()));
            }
        }
    }
}

#[cfg(feature = "semantic")]
struct ScoredItem {
    id: String,
    source: &'static str,
    vec_score: f32,
    keyword_rank: Option<usize>,
    snippet: String,
    item: Value,
}

#[cfg(feature = "semantic")]
fn clean(text: &str, max: usize) -> String {
    text.chars().take(max).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(feature = "semantic")]
fn extract_mail_body(
    store: &mailcraft_engine::store::Store,
    reader: &mut Option<mailcraft_engine::store::search::Reader>,
    m: &mailcraft_engine::model::SharedSummary,
) -> String {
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
