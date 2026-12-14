//! Data types shared between the UI and the optional local semantic search service.
use mailcraft_engine::model::MessageKey;

#[derive(Clone, Copy)]
pub enum SemanticAction {
    Poll,
    Enable,
    Download,
    Disable,
    Clear,
}

#[derive(Clone)]
pub struct SemanticHit {
    pub key: MessageKey,
    pub sender: String,
    pub subject: String,
    pub snippet: String,
}

#[derive(Clone, Default)]
pub struct SemanticView {
    pub enabled: bool,
    pub needs_model: bool,
    pub download: Option<(u64, u64)>,
    pub running: bool,
    pub failed: bool,
    pub memory_only: bool,
    pub limited: bool,
    pub processed: usize,
    pub total: usize,
    pub hits: std::sync::Arc<[SemanticHit]>,
}
