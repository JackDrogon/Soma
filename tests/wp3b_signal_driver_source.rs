const CLIENT: &str = include_str!("../src/app/client.rs");
const DRIVER: &str = include_str!("../src/app/driver.rs");
const PROC: &str = include_str!("../src/process/proc.rs");
const REACTOR: &str = include_str!("../src/runtime/reactor.rs");
const SERVER: &str = include_str!("../src/app/server.rs");
const SIGNAL: &str = include_str!("../src/runtime/signal.rs");

fn function<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing function: {signature}"));
    let body_start = source[start..]
        .find('{')
        .map(|offset| start + offset)
        .unwrap_or_else(|| panic!("missing function body: {signature}"));
    let mut depth = 0usize;

    for (offset, character) in source[body_start..].char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..body_start + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unterminated function: {signature}");
}

fn assert_order(source: &str, fragments: &[&str]) {
    let mut offset = 0;
    for fragment in fragments {
        let relative = source[offset..]
            .find(fragment)
            .unwrap_or_else(|| panic!("missing ordered fragment: {fragment}"));
        offset += relative + fragment.len();
    }
}

#[test]
fn production_signal_receivers_are_owned_and_dispatched_by_role_driver() {
    assert!(SIGNAL.contains("pub(crate) struct RoleSignalReceivers"));
    assert!(DRIVER.contains("signals: RoleSignalReceivers"));
    assert!(DRIVER.contains("const SIGNAL_DISPATCH_QUANTUM"));

    let wait = function(DRIVER, "fn wait_for_progress(");
    assert!(wait.contains("poll_progress"));
    assert!(wait.contains("legacy.wait_for_progress"));

    let loop_body = function(PROC, "async unsafe fn proc_loop<F>(");
    assert_order(
        loop_body,
        &[
            "driver.wait_for_progress().await",
            "proc_dispatch_signals(tp, driver)",
            "driver.dispatch_legacy_turn()",
        ],
    );
    let dispatch = function(PROC, "fn proc_dispatch_signals(");
    assert!(dispatch.contains("driver.dispatch_signal_turn("));
}

#[test]
fn production_per_signal_event_registration_is_retired() {
    for removed in [
        "proc_signal_cb",
        "proc_activate_signals",
        "proc_set_signals",
    ] {
        assert!(!PROC.contains(removed), "process source retains {removed}");
    }
    for role in [CLIENT, SERVER] {
        assert!(!role.contains("proc_activate_signals("));
    }

    assert!(REACTOR.contains("install_role_signals_for_test"));
    assert!(!REACTOR.contains("pub(super) fn install_role_signals(&self)"));
}

#[test]
fn disposition_groups_remain_separate_from_role_dispatch_order() {
    assert!(PROC.contains(
        "PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[::core::ffi::c_int] = &[SIGPIPE, SIGTSTP]"
    ));
    assert!(PROC.contains(
        "SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH"
    ));
    assert!(
        SIGNAL.contains("SIGHUP, SIGINT, SIGUSR1, SIGUSR2, SIGTERM, SIGCHLD, SIGCONT, SIGWINCH")
    );
}

#[test]
fn sigchld_dispatches_only_to_each_roles_nonblocking_reaper() {
    let client_signal = function(CLIENT, "fn client_signal(");
    assert!(client_signal.contains("waitpid(WAIT_ANY, &raw mut status, WNOHANG)"));

    let server_signal = function(SERVER, "fn server_signal(");
    assert!(server_signal.contains("SIGCHLD =>"));
    assert!(server_signal.contains("server_child_signal(io)"));
    assert!(!server_signal.contains("waitpid("));

    let server_reaper = function(SERVER, "fn server_child_signal(");
    assert!(server_reaper.contains("waitpid(WAIT_ANY, &raw mut status, WNOHANG | WUNTRACED)"));
    assert!(!PROC.contains("waitpid("));
}
