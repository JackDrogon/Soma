use std::path::Path;
use std::process::Command;
use std::time::Duration;

use tokio::time::timeout;

use super::{RoleDriver, run_role};

const CORE_TURN_CHILD_ENV: &str = "SOMA_WP7_CORE_TURN_CHILD";
const CORE_TURN_CHILD_TEST: &str =
    "app::driver::core_turn_tests::requested_core_turn_is_consumed_once_child";

fn run_isolated_child(environment: &str, test: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let status = Command::new("/usr/bin/timeout")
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
        .status()
        .expect("failed to launch isolated core-turn child");
    assert!(
        status.success(),
        "isolated core-turn child failed: {status}"
    );
}

#[test]
fn requested_core_turn_is_consumed_once() {
    run_isolated_child(CORE_TURN_CHILD_ENV, CORE_TURN_CHILD_TEST);
}

#[test]
fn requested_core_turn_is_consumed_once_child() {
    if std::env::var_os(CORE_TURN_CHILD_ENV).is_none() {
        return;
    }

    run_role(|| async {
        let mut driver = RoleDriver::start().expect("failed to start role driver");
        driver.io_context().request_core_turn();

        timeout(Duration::from_millis(20), driver.wait_for_progress())
            .await
            .expect("requested core turn did not wake the owner")
            .expect("requested core turn failed");
        assert!(
            timeout(Duration::from_millis(20), driver.wait_for_progress())
                .await
                .is_err(),
            "core turn request was not consumed"
        );

        driver
            .shutdown()
            .await
            .expect("failed to shut down role driver");
        crate::runtime::backend::shutdown();
    })
    .expect("failed to create core-turn test runtime");
}
