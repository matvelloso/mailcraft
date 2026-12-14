//! Model files are public assets. No mailbox data, identifiers or queries enter the download.
use mailcraft_engine::model::job::Release;
use mailcraft_net::updates::{Feed, Progress, download_installer};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

pub(super) fn destination() -> Option<PathBuf> {
    let root = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".local/share" })
    };
    let manifest = mailcraft_semantic::manifest().ok()?;
    Some(root.join("MailCraft/models").join(manifest["revision"].as_str()?))
}

pub(super) struct Transfer {
    pub progress: Arc<Progress>,
    pub thread: Option<JoinHandle<Option<PathBuf>>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Transfer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(super) fn start() -> Option<Transfer> {
    let progress = Arc::new(Progress::default());
    let stop = Arc::new(AtomicBool::new(false));
    let (p, c) = (progress.clone(), stop.clone());
    let thread = std::thread::Builder::new()
        .name("semantic-download".into())
        .spawn(move || {
            let dir = destination()?;
            fetch(&dir, &p, &c)?;
            Some(dir)
        })
        .ok()?;
    Some(Transfer { progress, thread: Some(thread), stop })
}

fn fetch(dir: &Path, progress: &Progress, stop: &AtomicBool) -> Option<()> {
    let manifest = mailcraft_semantic::manifest().ok()?;
    let tag = format!("model-{}", manifest["revision"].as_str()?);
    let feed = Feed::github();
    for name in ["config.json", "tokenizer.json", "model.safetensors"] {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let file = &manifest["files"][name];
        let release = Release { download: feed.file_address(&tag, name)?, size: file["size"].as_u64()?, ..Default::default() };
        download_installer(&feed, &release, file["sha256"].as_str()?, dir, progress, stop).ok()??;
    }
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    mailcraft_semantic::Encoder::load(dir).ok()?.parity().ok()?;
    std::fs::write(dir.join("verified"), tag).ok()
}

#[test]
#[ignore = "requires the pinned local E5 bundle"]
fn reuse_verified_download_offline() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/semantic-bench/bundle");
    let dir = std::env::temp_dir().join(format!("mc-model-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let stop = AtomicBool::new(true);
    let p = Progress::default();
    assert!(fetch(&dir, &p, &stop).is_none());
    assert!(!dir.join("verified").exists());
    for name in ["config.json", "tokenizer.json", "model.safetensors"] {
        std::fs::copy(source.join(name), dir.join(name)).unwrap();
    }
    stop.store(false, Ordering::Relaxed);
    fetch(&dir, &p, &stop).expect("valid local assets can be reused");
    assert!(dir.join("verified").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}
