//! On-demand semantic mail search. No model or worker until explicitly enabled.
//! Only a live, bounded search snapshot can supply a result. Cached vectors are keyed
//! by passage content so a move can reuse them without reviving the old message.
mod cache;
mod download;
mod ranking;
use cache::Cache;
use mailcraft_engine::{Module, SearchScope, Session, model::SharedSummary, store::Store};
use mailcraft_semantic::Encoder;
use mailcraft_ui_egui::{SemanticAction, SemanticView};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

const MAX_MESSAGES: usize = 5000;

#[derive(PartialEq)]
struct Revision {
    view: mailcraft_engine::View,
    query: String,
    scope: SearchScope,
    changes: u64,
    list: u64,
    generation: u64,
}

struct Request {
    revision: (u64, u64),
    store: Store,
    account: String,
    query: String,
    candidates: Vec<SharedSummary>,
    exact: Vec<SharedSummary>,
    limited: bool,
}

enum Work {
    Find(u64, Request),
    Clear(Store, String),
    Unload,
}

struct Worker {
    version: Arc<AtomicU64>,
    input: mpsc::Sender<Work>,
    output: mpsc::Receiver<(u64, SemanticView)>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

impl Worker {
    fn start(path: PathBuf) -> Option<Self> {
        let (input, requests) = mpsc::channel();
        let (updates, output) = mpsc::channel();
        let version = Arc::new(AtomicU64::new(0));
        let current = version.clone();
        std::thread::Builder::new()
            .name("mail-semantic".into())
            .spawn(move || {
                let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(3).build() else { return };
                let mut encoder = None;
                let mut saved: Option<(String, Cache)> = None;
                loop {
                    let job = match requests.recv_timeout(Duration::from_secs(120)) {
                        Ok(work) => work,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            encoder = None;
                            saved = None;
                            continue;
                        }
                        Err(_) => break,
                    };
                    let (id, request) = match job {
                        Work::Clear(store, account) => {
                            saved = None;
                            encoder = None;
                            if !cache::clear(&store, &account) {
                                log::warn!("Could not clear the local semantic index");
                            }
                            continue;
                        }
                        Work::Unload => {
                            saved = None;
                            encoder = None;
                            continue;
                        }
                        Work::Find(id, request) => (id, request),
                    };
                    let cancelled = || current.load(Ordering::Relaxed) != id;
                    if cancelled() {
                        continue;
                    }
                    let send = |v| {
                        if !cancelled() {
                            let _ = updates.send((id, v));
                        }
                    };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        pool.install(|| {
                            if encoder.is_none() {
                                encoder = Encoder::load(&path).ok();
                            }
                            let model = encoder.as_ref()?;
                            if cancelled() {
                                return Some(());
                            }
                            if saved.as_ref().is_none_or(|(account, _)| account != &request.account) {
                                saved = Some((request.account.clone(), Cache::open(&request.store, &request.account)));
                            }
                            let (_, memo) = saved.as_mut()?;
                            ranking::search(model, memo, &request, &cancelled, &send)
                        })
                    }));
                    if !matches!(result, Ok(Some(()))) {
                        encoder = None;
                        saved = None;
                        send(SemanticView { enabled: true, failed: true, ..Default::default() });
                    }
                }
            })
            .ok()?;
        Some(Self { version, input, output })
    }
}

#[derive(Default)]
pub(crate) struct Search {
    account: Option<String>,
    worker: Option<Worker>,
    transfer: Option<download::Transfer>,
    requested: Option<Revision>,
    state: SemanticView,
}

pub(crate) fn bundle_dir() -> Option<PathBuf> {
    bundle()
}

fn bundle() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MAILCRAFT_SEMANTIC_MODEL") {
        return Some(path.into());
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
    download::destination().filter(|dir| dir.join("verified").is_file())
}

impl Search {
    fn cancel(&mut self) {
        if let Some(w) = &self.worker {
            w.version.fetch_add(1, Ordering::Relaxed);
        }
        self.requested = None;
        self.state = SemanticView { enabled: self.account.is_some(), ..Default::default() };
    }

    pub(super) fn update(&mut self, s: &Session, action: SemanticAction) -> Option<SemanticView> {
        let account = s.current_account().map(|a| a.config.id.as_str());
        if self.account.is_some() && self.account.as_deref() != account || matches!(action, SemanticAction::Disable | SemanticAction::Clear) {
            self.transfer = None;
            self.account = None;
            self.cancel();
            if let Some(w) = &self.worker {
                let _ = w.input.send(Work::Unload);
            }
        }
        let account = account?;
        if matches!(action, SemanticAction::Enable | SemanticAction::Clear) {
            if self.worker.is_none() {
                let path = bundle().or_else(|| matches!(action, SemanticAction::Clear).then(PathBuf::new));
                self.worker = path.and_then(Worker::start);
            }
            if matches!(action, SemanticAction::Clear) {
                if let (Some(w), Some(store)) = (&self.worker, &s.store) {
                    let _ = w.input.send(Work::Clear(store.clone(), account.to_owned()));
                    self.worker = None;
                }
            } else {
                self.account = Some(account.to_owned());
                self.cancel();
                self.state.needs_model = self.worker.is_none();
            }
        }
        if self.account.is_none() {
            return Some(SemanticView::default());
        }
        if self.state.needs_model {
            if matches!(action, SemanticAction::Download) && self.transfer.is_none() {
                self.transfer = download::start();
                self.state.failed = self.transfer.is_none();
            }
            if let Some(t) = &mut self.transfer {
                self.state.running = true;
                self.state.download = Some(t.progress.get());
                if t.thread.as_ref().is_some_and(|t| t.is_finished()) {
                    self.worker = t.thread.take().and_then(|t| t.join().ok().flatten()).and_then(Worker::start);
                    self.transfer = None;
                    self.cancel();
                    self.state.needs_model = self.worker.is_none();
                    self.state.failed = self.worker.is_none();
                }
            }
            if self.state.needs_model {
                return Some(self.state.clone());
            }
        }
        let active = s.semantic_scope(account).filter(|_| s.module == Module::Mail && s.compose.is_none());
        let Some((query, changes)) = active else {
            if self.requested.is_some() {
                self.cancel();
            }
            return Some(self.state.clone());
        };
        let revision = Revision {
            view: s.view.clone(),
            query: query.into(),
            scope: s.search.as_ref()?.1,
            changes,
            list: s.nav_structure(),
            generation: s.index_pass(account).map_or(0, |p| p.generation),
        };
        if self.requested.as_ref() != Some(&revision) {
            self.cancel();
            let revision_id = (changes, revision.generation);
            self.requested = Some(revision);
            let mut candidates = s.semantic_candidates(account, MAX_MESSAGES + 1);
            let limited = candidates.len() > MAX_MESSAGES;
            candidates.truncate(MAX_MESSAGES);
            self.state.total = candidates.len();
            self.state.limited = limited;
            let eligible: std::collections::HashSet<_> = candidates.iter().map(|m| &m.key).collect();
            let exact = s.list.iter().take(50).filter(|m| eligible.contains(&m.key)).cloned().collect();
            let request =
                Request { revision: revision_id, store: s.store.clone()?, account: account.into(), query: query.into(), candidates, exact, limited };
            self.state.running = self.worker.as_ref().is_some_and(|w| w.input.send(Work::Find(w.version.load(Ordering::Relaxed), request)).is_ok());
            self.state.failed = !self.state.running;
        }
        if let Some(w) = &self.worker {
            loop {
                match w.output.try_recv() {
                    Ok((id, state)) => {
                        if id == w.version.load(Ordering::Relaxed) {
                            self.state = state;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.state.running = false;
                        self.state.failed = true;
                        self.worker = None;
                        break;
                    }
                }
            }
        }
        Some(self.state.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailcraft_engine::{model::dates::Clock, sample};
    use serde_json::json;
    use std::time::Instant;

    fn sample_session() -> Session {
        let store = Store::memory();
        let now = 1_800_000_000;
        sample::seed_if_empty(&store, now).unwrap();
        Session::open(Some(store), Clock::new(now, 0))
    }

    #[test]
    fn only_plain_queries_in_the_selected_account_can_be_expanded() {
        let mut s = sample_session();
        let account = sample::SAMPLE_ACCOUNT;
        s.run_search("approval for artwork", SearchScope::Current);
        let candidates = s.semantic_candidates(account, 100);
        assert!(!candidates.is_empty());
        assert!(candidates.iter().all(|m| m.key.folder == "INBOX" && m.key.account == account));
        assert!(s.semantic_candidates("another", 100).is_empty());
        assert_eq!(s.semantic_candidates(account, 1).len(), 1);
        for q in ["from:Zoe proof", "subject:poster", "is:unread", "\"festival poster\"", "-poster", ""] {
            s.run_search(q, SearchScope::Mailbox);
            assert!(s.semantic_scope(account).is_none(), "{q}");
        }
        s.run_search("poster", SearchScope::All);
        assert!(s.semantic_scope(account).is_none());
    }

    #[test]
    fn moved_and_deleted_mail_leaves_the_active_snapshot() {
        let mut s = sample_session();
        let account = sample::SAMPLE_ACCOUNT;
        for command in ["mail.move", "mail.delete"] {
            s.run_search("approval", SearchScope::Current);
            let set = s.semantic_candidates(account, 100);
            let key = set[0].key.clone();
            s.run("message.reveal", &json!({"key":key.to_id()})).unwrap();
            s.run(command, &json!({"folder":"Archive"})).unwrap();
            s.run_search("approval", SearchScope::Current);
            assert!(s.semantic_candidates(account, 100).iter().all(|m| m.key != key));
        }
    }

    fn settle(search: &mut Search, s: &Session) -> SemanticView {
        let start = Instant::now();
        loop {
            let view = search.update(s, SemanticAction::Poll).unwrap();
            if !view.running {
                return view;
            }
            assert!(start.elapsed() < Duration::from_secs(120), "worker timed out");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    #[ignore = "requires the verified offline E5 bundle"]
    fn paraphrase_opens_the_message_and_old_queries_never_return() {
        let mut s = sample_session();
        let mut search = Search::default();
        s.run_search("a film review", SearchScope::Current);
        assert!(!search.update(&s, SemanticAction::Poll).unwrap().enabled);
        assert!(search.update(&s, SemanticAction::Enable).unwrap().running);
        let text = "permission to start printing the festival artwork";
        assert_eq!(s.run_search(text, SearchScope::Current), 0);
        let view = settle(&mut search, &s);
        assert!(!view.failed && view.memory_only && view.processed == view.total && view.total > 0);
        let hit = view.hits.first().expect("semantic match");
        assert!(hit.subject.contains("poster"), "{}", hit.subject);
        s.run("message.reveal", &json!({"key":hit.key.to_id()})).unwrap();
        assert_eq!(&s.reading.as_ref().unwrap().key, &hit.key);
        assert!(search.update(&s, SemanticAction::Poll).unwrap().hits.is_empty());
        s.run("mail.delete", &json!({})).unwrap();
        s.run_search(text, SearchScope::Current);
        let again = settle(&mut search, &s);
        assert!(!again.failed && !again.hits.is_empty());
        assert!(again.hits.iter().all(|h| h.key != hit.key));
        assert!(!search.update(&s, SemanticAction::Clear).unwrap().enabled);
    }
}
