//! Raw identify-peer descriptor cleanup and server survival, including a retained-descriptor negative control.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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
    output_root.join(format!("identify-lifecycle-{label}-{}-{nonce}", process::id()))
}

fn run_identify_lifecycle(run_root: &Path, negative_control: bool) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut command = Command::new("/usr/bin/timeout");
    command
        .args(["--foreground", "--kill-after=2s", "70s", "/bin/bash"])
        .arg(root.join("tests/e2e/identify-lifecycle.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_tmux"))
        .arg("--run-root")
        .arg(run_root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS");
    if negative_control {
        command.args(["--negative-control", "retained-owned-fd"]);
    }
    command
        .output()
        .expect("failed to launch identify-lifecycle runner")
}

#[test]
fn raw_identify_peers_release_owned_descriptors_and_leave_server_live() {
    let run_root = new_run_root("cargo");
    let output = run_identify_lifecycle(&run_root, false);

    assert!(
        output
            .status
            .success(),
        "identify-lifecycle runner failed with {}\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn retained_owned_descriptor_is_a_red_negative_control() {
    use std::fs;
    let run_root = new_run_root("retained-owned-fd");
    let output = run_identify_lifecycle(&run_root, true);

    assert_eq!(
        output
            .status
            .code(),
        Some(1),
        "retained-FD negative control did not fail as designed\nrun root: {}\nstdout:\n{}\nstderr:\n{}",
        run_root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let result = fs::read_to_string(run_root.join("evidence/result.json"))
        .expect("negative control did not preserve result.json");
    assert!(result.contains("\"outcome\": \"failed\""), "{result}");
    assert!(result.contains("negative-control-retained-owned-fd-peer-eof"), "{result}");
    assert!(result.contains("descriptor or IPC peer remained owned after cleanup"), "{result}");
    assert!(result.contains("\"cleanup_ok\": true"), "{result}");
}
