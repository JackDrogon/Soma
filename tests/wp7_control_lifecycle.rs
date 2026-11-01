//! Isolated lifecycle coverage for ordinary and shared control endpoints without ending their session.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn new_run_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    root.join("_ref/tmp")
        .join(format!("wp7-control-cargo-{}-{nonce}", process::id()))
}

#[test]
fn ordinary_and_shared_control_endpoints_close_without_losing_the_session() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let run_root = new_run_root();
    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "105s", "/bin/bash"])
        .arg(root.join("tests/e2e/wp7-control-lifecycle.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch WP7 control lifecycle runner");

    assert!(
        output
            .status
            .success(),
        "WP7 control lifecycle runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
