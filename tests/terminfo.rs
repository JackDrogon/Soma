//! Isolated terminfo regressions for per-client capability snapshots, overrides and actual terminal output.

#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use std::path::Path;
use std::process::Command;

#[test]
fn terminfo_client_snapshots_overrides_and_terminal_output() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "100s", "/bin/bash"])
        .arg(root.join("tests/e2e/terminfo.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .expect("failed to start isolated terminfo regression");
    assert!(
        output
            .status
            .success(),
        "terminfo regression failed with {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
