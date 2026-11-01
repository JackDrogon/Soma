//! Control-client disconnect survival, owned-process cleanup and fail-closed binary snapshot checks.

#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, process};

fn new_run_root(label: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output_root = root.join("_ref/tmp");
    fs::create_dir_all(&output_root).expect("failed to create _ref/tmp");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    output_root.join(format!("control-disconnect-{label}-{}-{nonce}", process::id()))
}

#[test]
fn control_client_disconnect_preserves_server_pane_and_fresh_responses() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let run_root = new_run_root("cargo");

    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=2s", "60s", "/bin/bash"])
        .arg(root.join("tests/e2e/control-disconnect.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(&run_root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("failed to launch control-disconnect runner");

    assert!(
        output
            .status
            .success(),
        "control-disconnect runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn control_disconnect_harness_waits_for_all_owned_processes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=1s", "5s", "/usr/bin/python3", "-B"])
        .arg(root.join("tests/e2e/test_control_disconnect.py"))
        .output()
        .expect("failed to launch control-disconnect harness regression checks");
    assert!(
        output
            .status
            .success(),
        "control-disconnect harness checks failed: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn snapshot_permission_failure_prevents_runtime_checks() {
    use std::{env, fs};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let case_root = new_run_root("snapshot-failure");
    let fault_bin = case_root.join("fault-bin");
    fs::create_dir_all(&fault_bin).expect("failed to create fault-bin");
    let chmod = fault_bin.join("chmod");
    fs::write(&chmod, "#!/bin/sh\nexit 77\n").expect("failed to create chmod fault");
    fs::set_permissions(&chmod, fs::Permissions::from_mode(0o755))
        .expect("failed to make chmod fault executable");
    let mut paths = vec![fault_bin];
    paths.extend(env::split_paths(&env::var_os("PATH").expect("missing PATH")));
    let run_root = case_root.join("run");
    let output = Command::new("/usr/bin/timeout")
        .args(["--foreground", "--kill-after=1s", "5s", "/bin/bash"])
        .arg(root.join("tests/e2e/control-disconnect.sh"))
        .args(["--binary", "/bin/true", "--run-root"])
        .arg(&run_root)
        .env("PATH", env::join_paths(paths).expect("invalid PATH"))
        .output()
        .expect("failed to launch snapshot failure check");
    assert_eq!(
        output
            .status
            .code(),
        Some(2),
        "snapshot failure was not propagated: {}",
        String::from_utf8_lossy(&output.stderr),
    );
    let trace = fs::read_to_string(run_root.join("trace.log")).expect("missing snapshot failure trace");
    assert!(trace.contains("phase=snapshot-failed"));
    assert!(!trace.contains("phase=sandbox-start"));
    assert!(
        !run_root
            .join("runner.stdout")
            .exists()
    );
}
