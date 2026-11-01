//! Isolated CLI bootstrap contracts for self-exec, signal state and server startup failure handling.

#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn current_bootstrap_satisfies_the_fixed_behavior_contracts() {
    use std::{fs, process};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output_root = root.join("_ref/tmp");
    fs::create_dir_all(&output_root).expect("failed to create _ref/tmp");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    let run_root = output_root.join(format!("wp3-bootstrap-selfcontained-{}-{nonce}", process::id()));

    let output = Command::new("/usr/bin/timeout")
        .args([
            "--foreground",
            "--kill-after=2s",
            "150s",
            "/usr/bin/env",
            "-u",
            "RUSTFLAGS",
            "-u",
            "CARGO_ENCODED_RUSTFLAGS",
            "/usr/bin/prlimit",
            "--core=0",
            "--",
            "/bin/bash",
        ])
        .arg(root.join("tests/e2e/bootstrap.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch focused bootstrap runner");

    assert!(
        output
            .status
            .success(),
        "focused bootstrap runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let report = fs::read_to_string(run_root.join("evidence/result.json"))
        .expect("failed to read focused bootstrap result");
    assert!(
        report.contains("\"order\": [\n    \"current\"\n  ]"),
        "current-only bootstrap report has an unexpected order:\n{report}"
    );
    assert!(
        !report.contains("\"baseline\""),
        "default bootstrap report unexpectedly contains a baseline:\n{report}"
    );
}
