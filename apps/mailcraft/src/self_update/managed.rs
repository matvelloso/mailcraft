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
        let f = ps_quote(&file.to_string_lossy());
        format!(
            "$ok = $false; try {{ & {{\n{script}\n}} {} {f} {}; $ok = $true }} catch {{ Write-Output $_ }}; \
             if ($ok) {{ Remove-Item -LiteralPath {f} -ErrorAction SilentlyContinue }}",
            ps_quote(track),
            ps_quote(digest),
        )
    } else {
        let script = include_str!("../../../../packaging/fork/install.sh");
        let f = sh_quote(file);
        format!("/bin/sh -c {} sh {} {f} {} || exit 1; rm -f {f}", sh_quote(script), sh_quote(track), sh_quote(digest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_channels_can_install_updates() {
        for value in ["", "pinned", "v1.0.0", "stable\npreview"] {
            assert!(channel(value).is_none());
        }
        assert_eq!(channel("stable\r\n"), Some("stable"));
        assert_eq!(channel("preview"), Some("preview"));
    }

    #[test]
    fn managed_step_verifies_digest_and_cleans_up_archive() {
        let archive = Path::new("/tmp/mailcraft-v0.47.0-linux-x64.tar.gz");
        let sum = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
        let cmd = step(archive, sum, "stable");
        assert!(cmd.contains("'stable'"), "{cmd}");
        assert!(cmd.contains(sum), "{cmd}");
        if cfg!(windows) {
            assert!(cmd.contains("Remove-Item -LiteralPath"), "{cmd}");
        } else {
            assert!(cmd.contains("|| exit 1; rm -f '/tmp/mailcraft-v0.47.0-linux-x64.tar.gz'"), "{cmd}");
        }
    }
}
