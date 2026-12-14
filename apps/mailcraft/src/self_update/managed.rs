//! Per-user installs. Only an explicit subscription at the expected install path can self-update.
use super::{Kind, plain};
use std::path::{Path, PathBuf};

pub(super) fn channel(marker: &str) -> Option<&'static str> {
    match marker.trim() {
        "stable" => Some("stable"),
        "preview" => Some("preview"),
        _ => None, // Exact pins, missing and damaged settings all fail closed.
    }
}

pub(super) fn installed() -> Option<Kind> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" })?);
    let (parent, relative) = if cfg!(windows) {
        ("Programs", "MailCraft/mailcraft.exe")
    } else if cfg!(target_os = "macos") {
        ("Applications", "MailCraft.app/Contents/MacOS/MailCraft")
    } else {
        (".local/opt", "mailcraft/bin/mailcraft")
    };
    let base = home.join(parent);
    let exe = base.join(relative);
    if exe.canonicalize().ok()? != std::env::current_exe().ok()?.canonicalize().ok()? {
        return None;
    }
    let setting = std::fs::read_to_string(base.join(".mailcraft-channel")).ok()?;
    Some(Kind::Managed(plain(exe), channel(&setting)?))
}

pub(super) fn step(file: &Path, digest: &str, track: &str) -> String {
    use super::install::{ps_quote, sh_quote};
    if cfg!(windows) {
        let script = include_str!("../../../../packaging/fork/install.ps1");
        format!("& {{\n{script}\n}} {} {} {}", ps_quote(track), ps_quote(&file.to_string_lossy()), ps_quote(digest))
    } else {
        let script = include_str!("../../../../packaging/fork/install.sh");
        format!("/bin/sh -c {} sh {} {} {} || exit 1", sh_quote(script), sh_quote(track), sh_quote(file), sh_quote(digest))
    }
}

#[test]
fn only_explicit_channels_can_install_updates() {
    for value in ["", "pinned", "v1.0.0", "stable\npreview"] {
        assert!(channel(value).is_none());
    }
    assert_eq!(channel("stable\r\n"), Some("stable"));
    assert_eq!(channel("preview"), Some("preview"));
}
