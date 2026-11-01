//! Regression coverage for notifying eligible control clients after skipping an unrelated client's session.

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
    output_root.join(format!("control-notify-skip-cargo-{}-{nonce}", process::id()))
}

#[test]
fn skipped_control_client_does_not_stop_later_notifications() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let run_root = new_run_root();

    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "60s", "/bin/bash"])
        .arg(root.join("tests/e2e/control-notify-skip.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch control-notify-skip runner");

    assert!(
        output
            .status
            .success(),
        "control-notify-skip runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
