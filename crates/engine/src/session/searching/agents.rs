//! Search for AI agents (issue #255, their `search_mail`): the query as the search box reads it, over
//! the folders' lists and the text of the messages downloaded, apart from the search box's own
//! search: the window's list, selection, reading pane and search stay as they are. What a
//! message's summary settles is settled from it; what needs its words is read from its text, the
//! newest first, as many as [`TEXTS_READ`].

use std::cmp::Reverse;
use std::collections::HashMap;

use mailcraft_model::search::{Doc, SummaryText};
use mailcraft_model::summary::SharedSummary;
use mailcraft_store::search::{Field, Reader};

use super::look_up::Terms;
use super::matching::{self, Index, Recorder, Verdict};
use super::*;

/// The most messages whose text one search reads: in the open window, it reads them on the
/// window's own thread.
pub(crate) const TEXTS_READ: usize = 1_000;

/// What a search for agents found.
pub(crate) struct AgentFound {
    /// The newest first.
    pub hits: Vec<SharedSummary>,
    /// Messages whose text settled it (and those it would have, past [`TEXTS_READ`]).
    pub texts_read: usize,
    pub texts_left: usize,
}

impl Session {
    /// Search `folders` (account, path) for `query`, as the search box does, using each account's
    /// local full-text search index when present and falling back to message source for unindexed
    /// messages. Never disturbs the window's active search, list, selection, or reading pane.
    pub(crate) fn agent_search_in(&mut self, query: &str, folders: &[(String, String)]) -> AgentFound {
        let q = self.query_of(query);
        let needs_text = q.needs_text();
        let mut words: Vec<(Field, String)> = Vec::new();
        if needs_text {
            for (tf, w, _) in q.text_words() {
                if w.is_empty() {
                    continue;
                }
                let address = w.contains(['@', '.']);
                for f in [Some(Field::from(tf)), address.then_some(Field::Address)].into_iter().flatten() {
                    if !words.iter().any(|(g, x)| *g == f && *x == w) {
                        words.push((f, w.clone()));
                    }
                }
            }
        }
        let phrases: Vec<(Field, Vec<String>)> =
            if needs_text { q.text_phrases().into_iter().map(|(tf, ws)| (Field::from(tf), ws)).collect() } else { Vec::new() };

        // Open each searched account's search index reader and resolve query terms once.
        let mut readers: HashMap<String, (Reader, Option<Terms>)> = HashMap::new();
        if let Some(store) = self.store.clone() {
            for (account, _) in folders {
                if readers.contains_key(account) {
                    continue;
                }
                if let Ok(Some(mut reader)) = Reader::open(&store, account) {
                    let terms = if needs_text { Terms::resolve_all(&mut reader, &store, &words, &phrases) } else { None };
                    readers.insert(account.clone(), (reader, terms));
                }
            }
        }

        let mut hits: Vec<SharedSummary> = Vec::new();
        let mut to_verify: Vec<(SharedSummary, u32)> = Vec::new();
        let mut unsure: Vec<SharedSummary> = Vec::new();

        for (a, f) in folders {
            let index = readers.get(a).map(|(r, t)| Index::of(r, t.as_ref(), f));
            for m in self.folder_state(a, f).messages.iter().filter(|m| !m.flags.deleted) {
                let st = SummaryText::for_query(m, &q);
                match matching::classify(&q, m, &st, false, index, None) {
                    Verdict::Yes => hits.push(m.clone()),
                    Verdict::No | Verdict::CutShort => {}
                    Verdict::Verify(doc) => to_verify.push((m.clone(), doc)),
                    Verdict::Missing => unsure.push(m.clone()),
                }
            }
        }

        to_verify.sort_by_key(|(m, _)| Reverse(m.date));
        unsure.sort_by_key(|m| Reverse(m.date));
        let total_candidates = to_verify.len().saturating_add(unsure.len());
        let texts_left = total_candidates.saturating_sub(TEXTS_READ);
        let mut texts_read = 0usize;

        if let Some(store) = self.store.clone() {
            for (m, doc) in to_verify {
                if texts_read >= TEXTS_READ {
                    break;
                }
                let matched = if let Some((reader, _)) = readers.get_mut(&m.key.account) {
                    let info = reader.info(doc);
                    match reader.text(&store, doc) {
                        Ok(Some(blob)) => {
                            texts_read += 1;
                            let st = SummaryText::for_query(&m, &q);
                            let atoms = Recorder::atoms(&q, &m, &st, false);
                            let files = info.and_then(|i| i.files_known);
                            let truncated = info.is_some_and(|i| i.truncated);
                            let ans = matching::from_blob(&blob, &atoms, files, truncated);
                            q.matches(&Doc { summary: &m, summary_text: &st, awaiting: false, files: ans.files, text: &ans })
                        }
                        _ => false,
                    }
                } else {
                    false
                };
                if matched {
                    hits.push(m);
                }
            }
        }

        for m in unsure {
            if texts_read >= TEXTS_READ {
                break;
            }
            let Some(raw) = self.body_raw(&m.key) else { continue };
            texts_read += 1;
            let st = SummaryText::for_query(&m, &q);
            let atoms = Recorder::atoms(&q, &m, &st, false);
            let ans = matching::from_source(&raw, &atoms);
            if q.matches(&Doc { summary: &m, summary_text: &st, awaiting: false, files: ans.files, text: &ans }) {
                hits.push(m);
            }
        }

        hits.sort_by_key(|m| Reverse(m.date));
        AgentFound { hits, texts_read, texts_left }
    }
}
