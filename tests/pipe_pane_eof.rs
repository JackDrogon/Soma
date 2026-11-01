//! Regression coverage for a drained pipe-pane consumer receiving EOF after its pane exits.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, process};

fn new_run_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output_root = root.join("_ref/tmp");
    fs::create_dir_all(&output_root).expect("failed to create _ref/tmp");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    output_root.join(format!("pipe-pane-eof-cargo-{}-{nonce}", process::id()))
}

#[test]
fn drained_pipe_observes_eof_after_pane_exit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let run_root = new_run_root();
    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "30s", "/bin/bash"])
        .arg(root.join("tests/e2e/pipe-pane-eof.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch pipe-pane EOF runner");

    assert!(
        output
            .status
            .success(),
        "pipe-pane EOF runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
