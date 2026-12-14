//! Collapse chunks to their parent before fusing vector rank and local text-search rank.
use super::{Cache, Encoder, Request, SemanticView, SharedSummary};
use mailcraft_engine::{mime, store::search::Reader};
use mailcraft_semantic::dot;
use mailcraft_ui_egui::SemanticHit;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const CANDIDATES: usize = 50;
const DISPLAY: usize = 8;

fn clean(text: &str, max: usize) -> String {
    text.chars().take(max).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn body(request: &Request, reader: &mut Option<Reader>, m: &SharedSummary) -> String {
    if let Some(reader) = reader
        && let Some(doc) = reader.doc(&m.key)
        && let Ok(Some(blob)) = reader.text(&request.store, doc)
        && !blob.text.trim().is_empty()
    {
        return blob.text;
    }
    // A just-synced message can arrive before the word index has caught up.
    // Never fetch mail or ask the viewer to unlock protected contents.
    if m.size <= 4 * 1024 * 1024
        && let Some(bytes) = request.store.read_body(&m.key)
    {
        let text = mime::index_doc(&bytes).text;
        if !text.trim().is_empty() {
            return text;
        }
    }
    m.preview.clone()
}

fn hit(m: &SharedSummary, snippet: &str) -> SemanticHit {
    SemanticHit {
        key: m.key.clone(),
        sender: clean(if m.from.name.is_empty() { &m.from.email } else { &m.from.name }, 80),
        subject: clean(&m.subject, 180),
        snippet: clean(snippet, 240),
    }
}

fn fuse(scores: &[(f32, SemanticHit)], exact: &[SharedSummary]) -> Vec<SemanticHit> {
    let mut results = Vec::new();
    for (rank, (_, item)) in scores.iter().enumerate() {
        let keyword = exact.iter().position(|m| m.key == item.key);
        let value = 1.0 / (61 + rank) as f32 + keyword.map_or(0.0, |i| 1.0 / (61 + i) as f32);
        results.push((value, item.clone()));
    }
    for (rank, m) in exact.iter().enumerate() {
        if !scores.iter().any(|(_, item)| item.key == m.key) {
            results.push((1.0 / (61 + rank) as f32, hit(m, &m.preview)));
        }
    }
    results.sort_by(|a, b| b.0.total_cmp(&a.0));
    results.into_iter().take(DISPLAY).map(|(_, item)| item).collect()
}

pub(super) struct Indexed {
    chunks: Vec<([u8; 32], String)>,
    cut: bool,
}

pub(super) fn search(
    model: &Encoder,
    memo: &mut Cache,
    request: &Request,
    cancelled: &impl Fn() -> bool,
    send: &impl Fn(SemanticView),
) -> Option<()> {
    let query = format!("query: {}", request.query);
    let q = model.encode(&[&query]).ok()?.0.pop()?;
    if memo.revision != Some(request.revision) {
        memo.hot.clear();
        memo.revision = Some(request.revision);
    }
    let mut reader = None;
    let mut scores: Vec<(f32, SemanticHit)> = Vec::new();
    let mut last = Instant::now();
    let mut limited = request.limited;
    let publish = |processed, running, memory_only, limited, scores: &[(f32, SemanticHit)]| {
        send(SemanticView {
            enabled: true,
            running,
            total: request.candidates.len(),
            processed,
            limited,
            memory_only,
            hits: fuse(scores, &request.exact).into(),
            ..Default::default()
        });
    };
    for (i, m) in request.candidates.iter().enumerate() {
        if cancelled() {
            return Some(());
        }
        let fresh = memo.hot.get(&m.key).is_some_and(|entry| entry.chunks.iter().all(|(key, _)| memo.vectors.contains_key(key)));
        if !fresh {
            let reader = reader.get_or_insert_with(|| Reader::open(&request.store, &request.account).ok().flatten());
            let text = body(request, reader, m);
            let header = format!("passage: {} {} {}\n", clean(&m.subject, 160), clean(&m.from.name, 60), clean(&m.from.email, 100));
            let (passages, cut) = model.passages(&header, &text).ok()?;
            let mut chunks = Vec::new();
            for passage in passages {
                if cancelled() {
                    return Some(());
                }
                let key: [u8; 32] = Sha256::digest(passage.as_bytes()).into();
                if !memo.vectors.contains_key(&key) {
                    let vector = model.encode(&[&passage]).ok()?.0.pop()?;
                    memo.put(key, vector);
                }
                chunks.push((key, clean(passage.strip_prefix(&header).unwrap_or(&passage), 240)));
            }
            if memo.hot.len() >= super::MAX_MESSAGES {
                memo.hot.clear();
            }
            memo.hot.insert(m.key.clone(), Indexed { chunks, cut });
        }
        let entry = memo.hot.get(&m.key)?;
        limited |= entry.cut;
        let best =
            entry.chunks.iter().filter_map(|(key, snippet)| Some((dot(&q, memo.vectors.get(key)?), snippet))).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((score, snippet)) = best {
            let at = scores.partition_point(|(s, _)| *s >= score);
            if at < CANDIDATES {
                scores.insert(at, (score, hit(m, snippet)));
                scores.truncate(CANDIDATES);
            }
        }
        if cancelled() {
            return Some(());
        }
        memo.save(&request.store, &request.account, false);
        if i == 0 || last.elapsed() >= Duration::from_millis(250) {
            publish(i + 1, true, memo.memory_only(), limited, &scores);
            last = Instant::now();
        }
    }
    if !cancelled() {
        memo.save(&request.store, &request.account, true);
        publish(request.candidates.len(), false, memo.memory_only(), limited, &scores);
    }
    Some(())
}
