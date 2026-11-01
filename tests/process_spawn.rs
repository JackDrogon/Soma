//! Isolated pane and job spawning contracts for raw arguments, environments, working directories and PTYs.

#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn real_cli_preserves_pane_and_job_spawn_contracts() {
    use std::{fs, process};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output_root = root.join("_ref/tmp");
    fs::create_dir_all(&output_root).expect("failed to create _ref/tmp");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    let run_root = output_root.join(format!("wp3-process-regress-{}-{nonce}", process::id()));

    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "45s", "/bin/bash"])
        .arg(root.join("tests/e2e/process-spawn.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch focused process-spawn runner");

    assert!(
        output
            .status
            .success(),
        "focused process-spawn runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
