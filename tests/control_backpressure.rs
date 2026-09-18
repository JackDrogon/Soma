#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn new_run_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    root.join("_ref/tmp").join(format!(
        "control-backpressure-cargo-{}-{nonce}",
        std::process::id()
    ))
}

#[test]
fn control_slow_reader_pauses_recovers_and_preserves_other_clients() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let run_root = new_run_root();
    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "70s", "/bin/bash"])
        .arg(root.join("tests/e2e/control-backpressure.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch control-backpressure runner");

    assert!(
        output.status.success(),
        "control-backpressure runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn control_backpressure_harness_rejects_false_evidence() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new("/usr/bin/timeout")
        .args([
            "--foreground",
            "--kill-after=1s",
            "10s",
            "/usr/bin/python3",
            "-B",
        ])
        .arg(root.join("tests/e2e/test_control_backpressure.py"))
        .output()
        .expect("failed to launch backpressure harness regression checks");
    assert!(
        output.status.success(),
        "backpressure harness checks failed: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
