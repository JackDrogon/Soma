//! Acceptance-runner regressions for immutable binary snapshots, snapshot failures and process cleanup.

#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

#[test]
fn verify_runner_uses_immutable_binary_snapshot() {
    use std::fs;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(root.join("_ref/tmp")).expect("failed to create _ref/tmp");

    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "50s", "/usr/bin/python3"])
        .arg(root.join("tests/verify_snapshot.py"))
        .current_dir(root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .expect("failed to launch verification-snapshot regression");

    assert!(
        output
            .status
            .success(),
        "verification-snapshot regression failed with {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
