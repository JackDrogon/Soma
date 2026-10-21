//! Test fixtures of the crate roots that compile the whole source tree (`src/unit.rs` for `soma-unit`,
//! `benches/parser.rs` for the parser bench) rather than of any one context.

use std::path::Path;
use std::process::Command;

/// Starts a process-role fixture without exposing protocol details to non-endpoint tests.
pub(crate) fn started_process(name: &[u8], mask: nix::sys::signal::SigSet) -> crate::process::Process {
    crate::process::Process::start(b"", name, mask, soma_tmux_ipc::PROTOCOL_VERSION)
}

/// The repository root, where tests place run directories (`_ref/tmp`) and find fixtures: the nearest ancestor of
/// the compiling package's manifest that holds the workspace lockfile (`soma-unit`'s manifest is `tests/unit/`).
pub(crate) fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| {
            dir.join("Cargo.lock")
                .is_file()
        })
        .expect("no Cargo.lock above the package manifest")
}

/// Runs one named test in a fresh namespace and rejects selectors that execute no tests.
pub(crate) fn run_isolated_child(environment: &str, test: &str) {
    let root = crate::test_support::repo_root();
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let output = Command::new("/usr/bin/timeout")
        .args([
            "--signal=TERM",
            "--kill-after=2s",
            "10s",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/",
            "/",
            "--tmpfs",
            "/tmp",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--clearenv",
            "--setenv",
            "PATH",
            "/bin:/usr/bin",
            "--setenv",
            environment,
            "1",
            "--chdir",
        ])
        .arg(root)
        .arg(executable)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .output()
        .expect("failed to launch isolated fused peer child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output
            .status
            .success(),
        "isolated fused peer child failed: {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(
        stdout.contains("running 1 test"),
        "isolated fused peer child did not report running 1 test\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
