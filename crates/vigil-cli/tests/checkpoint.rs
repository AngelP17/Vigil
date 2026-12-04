use std::path::Path;
use std::process::{Command, Output};
use vigil_core::ForgeStore;

fn run(dir: &Path, args: &[&str]) -> anyhow::Result<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_vigil"))
        .arg("--db-path")
        .arg(dir)
        .args(args)
        .output()?)
}

#[test]
fn telemetry_checkpoint_cli_detects_incomplete_history() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let original_dir = dir.path().join("original");
    let incomplete_dir = dir.path().join("incomplete");
    let checkpoint = dir.path().join("retained.json");
    let checkpoint_file = checkpoint.to_str().expect("test path is UTF-8");
    {
        let original = ForgeStore::new(&original_dir)?;
        let incomplete = ForgeStore::new(&incomplete_dir)?;
        original.put("press", 10.0, 1)?;
        original.put("press", 20.0, 2)?;
        incomplete.put("press", 10.0, 1)?;
    }
    let capture = run(
        &original_dir,
        &["checkpoint-telemetry", "-s", "press", "-o", checkpoint_file],
    )?;
    assert!(capture.status.success(), "{capture:?}");
    let recapture = run(
        &original_dir,
        &["checkpoint-telemetry", "-s", "press", "-o", checkpoint_file],
    )?;
    assert!(!recapture.status.success(), "{recapture:?}");

    let legacy = run(&incomplete_dir, &["verify", "-s", "press"])?;
    assert!(legacy.status.success(), "{legacy:?}");
    let args = ["verify", "-s", "press", "--checkpoint", checkpoint_file];
    let matching = run(&original_dir, &args)?;
    assert!(matching.status.success(), "{matching:?}");
    let incomplete = run(&incomplete_dir, &args)?;
    assert!(!incomplete.status.success(), "{incomplete:?}");
    Ok(())
}
