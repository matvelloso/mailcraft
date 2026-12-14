//! Explicit staging of an offline bundle or an opt-in download. Normal runs never fetch.
use crate::model::Encoder;
use anyhow::{Context, Result, ensure};
use std::{fs, io::Read, path::Path, process::Command};

pub fn install(source: &Path, dest: &Path) -> Result<()> {
    ensure!(!dest.try_exists()?, "destination already exists");
    let manifest = crate::model::manifest()?;
    let model = manifest["model"].as_str().context("model missing")?;
    let rev = manifest["revision"].as_str().context("revision missing")?;
    let stage = dest.with_file_name(format!(".mc-e5-stage-{}", std::process::id()));
    fs::create_dir(&stage)?;
    let result = (|| -> Result<()> {
        for name in ["config.json", "tokenizer.json", "model.safetensors"] {
            let limit = manifest["files"][name]["size"].as_u64().context("size missing")?;
            let to = stage.join(name);
            if source == Path::new("--download") {
                let url = format!("https://huggingface.co/{model}/resolve/{rev}/{name}");
                let status = Command::new("curl")
                    .args(["-q", "-fsSL", "--proto", "=https", "--retry", "2", "--max-filesize"])
                    .arg(limit.to_string())
                    .arg("-o")
                    .arg(to)
                    .arg(url)
                    .status()
                    .context("curl is required for download")?;
                ensure!(status.success(), "download failed for {name}");
            } else {
                let mut file = fs::File::open(source.join(name))?.take(limit + 1);
                let mut output = fs::File::create_new(to)?;
                ensure!(std::io::copy(&mut file, &mut output)? == limit, "unexpected size for {name}");
            }
        }
        // Publish only after all three hashes and independent reference vectors agree.
        Encoder::load(&stage)?.parity()?;
        fs::rename(&stage, dest)?;
        Ok(())
    })();
    if result.is_err() {
        for name in ["config.json", "tokenizer.json", "model.safetensors"] {
            let _ = fs::remove_file(stage.join(name));
        }
        let _ = fs::remove_dir(stage);
    }
    result
}
