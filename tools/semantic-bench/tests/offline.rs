//! Failure signals for a host that must retain its keyword search.
use anyhow::Result;
use std::{fs, process::Command};
const BIN: &str = env!("CARGO_BIN_EXE_mailcraft-semantic-bench");

#[test]
fn absent_model_reports_fallback_and_failed_install_publishes_nothing() -> Result<()> {
    let root = std::env::temp_dir().join(format!("mailcraft-offline-{}", std::process::id()));
    fs::create_dir(&root)?;
    let dest = root.join("bundle");
    let absent = Command::new(BIN).arg(&dest).output()?;
    assert!(!absent.status.success());
    let result: serde_json::Value = serde_json::from_slice(&absent.stdout)?;
    assert_eq!(result["fallback"], "keyword");
    assert_eq!(result["semantic_available"], false);
    let install = Command::new(BIN).arg("install").arg(&root).arg(&dest).output()?;
    assert!(!install.status.success());
    assert!(!dest.exists());
    fs::remove_dir(root)?;
    Ok(())
}
