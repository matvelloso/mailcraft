//! Bounded, privacy-filtered snapshots for offline semantic and hybrid search over MCP.
//!
//! Built inside the engine (sans-I/O and wasm-safe) so both the desktop app (on a background
//! thread without blocking the window) and `mailcraft-cli mcp` (when MailCraft is closed) run the
//! exact same local Multilingual E5 Small ranking with identical hidden-account, Trash/Junk, and
//! S/MIME-encrypted exclusions.

use std::cmp::Reverse;
use std::collections::HashSet;

use mailcraft_model::FolderRole;
use mailcraft_model::search::{Doc, Field, Query, SummaryText, Term, Tri};
use mailcraft_model::summary::SharedSummary;
use mailcraft_store::Store;
use serde_json::{Value, json};

use super::{MESSAGES_MAX, count, text};
use crate::Session;

/// Maximum mail candidates encoded/scored per MCP semantic call.
pub const SEMANTIC_MAIL_MAX: usize = 5_000;
/// Maximum PIM items (events, tasks, notes) encoded/scored per source.
pub const SEMANTIC_PIM_MAX: usize = 1_500;

/// Search mode requested by an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SemanticMode {
    Semantic,
    #[default]
    Hybrid,
}

impl SemanticMode {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        match raw.map(str::trim).unwrap_or("hybrid").to_ascii_lowercase().as_str() {
            "semantic" => Ok(SemanticMode::Semantic),
            "hybrid" => Ok(SemanticMode::Hybrid),
            other => Err(format!("unknown semantic mode `{other}` (use semantic or hybrid)")),
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            SemanticMode::Semantic => "semantic",
            SemanticMode::Hybrid => "hybrid",
        }
    }
}

/// Which local data sources to search semantically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticSource {
    Mail,
    Events,
    Tasks,
    Notes,
}

impl SemanticSource {
    pub fn parse_list(args: &Value, default_all: bool) -> Result<Vec<Self>, String> {
        let Some(raw) = args.get("sources") else {
            return Ok(if default_all {
                vec![SemanticSource::Mail, SemanticSource::Events, SemanticSource::Tasks, SemanticSource::Notes]
            } else {
                vec![SemanticSource::Mail]
            });
        };
        let mut out = Vec::new();
        let mut add_one = |s: &str| -> Result<(), String> {
            match s.trim().to_ascii_lowercase().as_str() {
                "all" => {
                    for src in [SemanticSource::Mail, SemanticSource::Events, SemanticSource::Tasks, SemanticSource::Notes] {
                        if !out.contains(&src) {
                            out.push(src);
                        }
                    }
                    Ok(())
                }
                "mail" | "email" | "messages" => {
                    if !out.contains(&SemanticSource::Mail) {
                        out.push(SemanticSource::Mail);
                    }
                    Ok(())
                }
                "events" | "calendar" => {
                    if !out.contains(&SemanticSource::Events) {
                        out.push(SemanticSource::Events);
                    }
                    Ok(())
                }
                "tasks" => {
                    if !out.contains(&SemanticSource::Tasks) {
                        out.push(SemanticSource::Tasks);
                    }
                    Ok(())
                }
                "notes" => {
                    if !out.contains(&SemanticSource::Notes) {
                        out.push(SemanticSource::Notes);
                    }
                    Ok(())
                }
                other => Err(format!("unknown semantic source `{other}` (use mail, events, tasks, notes, or all)")),
            }
        };
        match raw {
            Value::String(s) => {
                for part in s.split(',') {
                    if !part.trim().is_empty() {
                        add_one(part)?;
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    let s = item.as_str().ok_or("`sources` entries must be strings")?;
                    add_one(s)?;
                }
            }
            _ => return Err("`sources` must be a string or array of strings".into()),
        }
        if out.is_empty() {
            out.push(SemanticSource::Mail);
        }
        Ok(out)
    }

    pub fn code(self) -> &'static str {
        match self {
            SemanticSource::Mail => "mail",
            SemanticSource::Events => "events",
            SemanticSource::Tasks => "tasks",
            SemanticSource::Notes => "notes",
        }
    }
}

/// One non-mail item (event, task, or note) prepared for local semantic ranking.
#[derive(Clone, Debug)]
pub struct AgentSemanticItem {
    pub source: SemanticSource,
    pub id: String,
    pub account: String,
    pub passage: String,
    pub metadata: Value,
    /// Whether keyword pre-matching also matched this item (used for hybrid RRF boost).
    pub keyword_rank: Option<usize>,
}

/// Self-contained snapshot passed to the local E5 Small semantic search worker.
#[derive(Clone)]
pub struct AgentSemanticSnapshot {
    pub store: Option<Store>,
    pub raw_query: String,
    pub semantic_query: String,
    pub mode: SemanticMode,
    pub sources: Vec<SemanticSource>,
    pub limit: usize,
    pub limited: bool,
    pub candidates: Vec<(SharedSummary, Value)>,
    pub keyword_hits: Vec<(SharedSummary, Value)>,
    pub pim_items: Vec<AgentSemanticItem>,
}

impl Session {
    /// Collect a bounded, privacy-filtered snapshot of visible mail and/or PIM items for local
    /// semantic or hybrid search. Never modifies session state and never includes hidden accounts,
    /// Trash, Junk, Deleted, or S/MIME-encrypted messages.
    pub fn agent_semantic_snapshot(&mut self, args: &Value, default_all_sources: bool) -> Result<AgentSemanticSnapshot, String> {
        let raw_query = text(args, "query").ok_or("say what to search for")?.to_string();
        let mode = SemanticMode::parse(text(args, "mode"))?;
        let sources = SemanticSource::parse_list(args, default_all_sources)?;
        let limit = count(args, "limit", 20, MESSAGES_MAX).max(1);
        let extra_filter = text(args, "filter");

        // Split structured filter clauses (e.g. from:, after:, has:attachment, is:unread) from the
        // natural-language semantic query text so users/agents can combine filters + semantic search.
        let (semantic_query, filter_query) = split_semantic_and_filters(self, &raw_query, extra_filter);
        let semantic_query = if semantic_query.trim().is_empty() { raw_query.clone() } else { semantic_query };

        let mut limited = false;
        let mut candidates = Vec::new();
        let mut keyword_hits = Vec::new();

        if sources.contains(&SemanticSource::Mail) {
            let mut folders = self.agent_search_folders_scope(args)?;
            folders.retain(|(a, f)| !self.folder(a, f).is_some_and(|folder| matches!(folder.role, FolderRole::Trash | FolderRole::Junk)));

            let mut eligible: Vec<SharedSummary> = Vec::new();
            for (a, f) in &folders {
                for m in self.folder_state(a, f).messages.iter() {
                    if m.flags.deleted || m.smime == mailcraft_model::Smime::Encrypted {
                        continue;
                    }
                    if let Some(fq) = &filter_query {
                        let st = SummaryText::for_query(m, fq);
                        if fq.eval(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &NoBodyText }) == Tri::No {
                            continue;
                        }
                    }
                    eligible.push(m.clone());
                }
            }
            eligible.sort_by_key(|m| Reverse(m.date));
            if eligible.len() > SEMANTIC_MAIL_MAX {
                limited = true;
                eligible.truncate(SEMANTIC_MAIL_MAX);
            }
            let eligible_keys: HashSet<_> = eligible.iter().map(|m| m.key.clone()).collect();
            candidates = eligible
                .into_iter()
                .map(|m| {
                    let summary = self.agent_summary(&m);
                    (m, summary)
                })
                .collect();

            if mode == SemanticMode::Hybrid {
                let combined_kw = match extra_filter {
                    Some(f) => format!("{raw_query} {f}"),
                    None => raw_query.clone(),
                };
                let found = self.agent_search_in(&combined_kw, &folders);
                keyword_hits = found
                    .hits
                    .into_iter()
                    .filter(|m| eligible_keys.contains(&m.key))
                    .take(100)
                    .map(|m| {
                        let summary = self.agent_summary(&m);
                        (m, summary)
                    })
                    .collect();
            }
        }

        let only_account = text(args, "account").map(str::to_string);
        if let Some(a) = &only_account {
            self.agent_account(a)?;
        }

        let mut pim_items = Vec::new();
        let kw_lower = semantic_query.to_lowercase();
        let kw_words: Vec<&str> = kw_lower.split_whitespace().filter(|w| w.len() >= 2).collect();

        if sources.contains(&SemanticSource::Events) {
            let mut ev_kw_rank = 0usize;
            for a in &self.accounts {
                if !self.agent_sees(&a.config.id) || only_account.as_deref().is_some_and(|o| o != a.config.id) {
                    continue;
                }
                if let Some(p) = self.pim.get(&a.config.id) {
                    for stored in p.events.iter().take(SEMANTIC_PIM_MAX) {
                        let e = &stored.event;
                        let passage = format!(
                            "passage: Event: {} | Location: {} | Notes: {}",
                            clean_line(&e.summary, 180),
                            clean_line(&e.location, 120),
                            clean_line(&e.description, 1200)
                        );
                        let matched_kw = !kw_words.is_empty() && kw_words.iter().all(|w| passage.to_lowercase().contains(w));
                        let rank = if matched_kw {
                            let r = ev_kw_rank;
                            ev_kw_rank = ev_kw_rank.saturating_add(1);
                            Some(r)
                        } else {
                            None
                        };
                        pim_items.push(AgentSemanticItem {
                            source: SemanticSource::Events,
                            id: e.uid.clone(),
                            account: a.config.id.clone(),
                            passage,
                            metadata: json!({
                                "source": "events",
                                "uid": e.uid,
                                "account": a.config.id,
                                "calendarId": stored.calendar,
                                "title": e.summary,
                                "location": e.location,
                                "start": e.start,
                                "end": e.end,
                                "when": mailcraft_model::dates::full_time(e.start, &self.clock),
                                "allDay": e.all_day,
                            }),
                            keyword_rank: rank,
                        });
                        if pim_items.len() >= SEMANTIC_PIM_MAX {
                            limited = true;
                            break;
                        }
                    }
                }
            }
        }

        if sources.contains(&SemanticSource::Tasks) {
            let mut kw_rank = 0usize;
            for t in self
                .tasks("")
                .into_iter()
                .filter(|t| self.agent_sees(t.account) && only_account.as_deref().is_none_or(|o| o == t.account))
                .take(SEMANTIC_PIM_MAX)
            {
                let passage = format!(
                    "passage: Task: {} | Notes: {} | Categories: {}",
                    clean_line(&t.task.title, 180),
                    clean_line(&t.task.notes, 1200),
                    t.task.categories.join(", ")
                );
                let matched_kw = !kw_words.is_empty() && kw_words.iter().all(|w| passage.to_lowercase().contains(w));
                let rank = if matched_kw {
                    let r = kw_rank;
                    kw_rank = kw_rank.saturating_add(1);
                    Some(r)
                } else {
                    None
                };
                pim_items.push(AgentSemanticItem {
                    source: SemanticSource::Tasks,
                    id: t.task.uid.clone(),
                    account: t.account.to_string(),
                    passage,
                    metadata: json!({
                        "source": "tasks",
                        "uid": t.task.uid,
                        "account": t.account,
                        "list": t.list,
                        "title": t.task.title,
                        "due": t.task.due,
                        "done": t.task.is_done(),
                        "priority": t.task.priority.code(),
                    }),
                    keyword_rank: rank,
                });
            }
        }

        if sources.contains(&SemanticSource::Notes) {
            let mut kw_rank = 0usize;
            for n in self
                .notes("")
                .into_iter()
                .filter(|n| self.agent_sees(n.account) && only_account.as_deref().is_none_or(|o| o == n.account))
                .take(SEMANTIC_PIM_MAX)
            {
                let passage = format!("passage: Note: {}", clean_line(&n.note.text, 1500));
                let matched_kw = !kw_words.is_empty() && kw_words.iter().all(|w| passage.to_lowercase().contains(w));
                let rank = if matched_kw {
                    let r = kw_rank;
                    kw_rank = kw_rank.saturating_add(1);
                    Some(r)
                } else {
                    None
                };
                pim_items.push(AgentSemanticItem {
                    source: SemanticSource::Notes,
                    id: n.note.uid.clone(),
                    account: n.account.to_string(),
                    passage,
                    metadata: json!({
                        "source": "notes",
                        "uid": n.note.uid,
                        "account": n.account,
                        "text": n.note.text.chars().take(500).collect::<String>(),
                        "modified": n.note.modified,
                        "when": mailcraft_model::dates::full_time(n.note.modified, &self.clock),
                    }),
                    keyword_rank: rank,
                });
            }
        }

        Ok(AgentSemanticSnapshot {
            store: self.store.clone(),
            raw_query,
            semantic_query,
            mode,
            sources,
            limit,
            limited,
            candidates,
            keyword_hits,
            pim_items,
        })
    }
}

fn clean_line(text: &str, max: usize) -> String {
    text.chars().take(max).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Split natural-language words from structured MailCraft filter clauses (`from:`, `after:`,
/// `before:`, `is:unread`, `has:attachment`, `category:`, etc.) so semantic search can pre-filter
/// candidates accurately while passing clean prose to E5 Small.
fn split_semantic_and_filters(s: &Session, raw_query: &str, extra_filter: Option<&str>) -> (String, Option<Query>) {
    let parsed = s.query_of(raw_query);
    let mut words = Vec::new();
    let mut filter_clauses = Vec::new();
    for c in parsed.clauses {
        if !c.negated
            && let Term::Words(Field::Any, w) = &c.term
        {
            words.extend(w.iter().cloned());
        } else {
            filter_clauses.push(c);
        }
    }
    if let Some(extra) = extra_filter {
        let extra_parsed = s.query_of(extra);
        filter_clauses.extend(extra_parsed.clauses);
    }
    let filter_query = (!filter_clauses.is_empty()).then(|| Query { clauses: filter_clauses, problems: Vec::new() });
    (words.join(" "), filter_query)
}

/// Summary-only text source used when pre-filtering candidates by structured metadata clauses.
struct NoBodyText;

impl mailcraft_model::search::TextSource for NoBodyText {
    fn word(&self, _field: mailcraft_model::search::TextField, _prefix: &str) -> Tri {
        Tri::Unknown
    }
    fn phrase(&self, _field: mailcraft_model::search::TextField, _phrase: &[String], _raw: &str) -> Tri {
        Tri::Unknown
    }
}
