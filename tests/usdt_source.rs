const TRACE: &str = include_str!("../src/runtime/trace.rs");
const JOB: &str = include_str!("../src/process/job.rs");
const PROCESS_SPAWN: &str = include_str!("../src/process/mod.rs");
const PROCESS_SPAWN_PANE: &str = include_str!("../src/process/pane.rs");
const SERVER: &str = include_str!("../src/app/server.rs");
const SIGNAL: &str = include_str!("../src/runtime/signal.rs");

fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let start = source
        .find(start)
        .unwrap_or_else(|| panic!("missing start marker: {start}"));
    let tail = &source[start..];
    let end = tail
        .find(end)
        .unwrap_or_else(|| panic!("missing end marker: {end}"));
    &tail[..end]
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
fn provider_keeps_the_stable_scalar_contract() {
    for declaration in [
        "fn runtime__start(role: u8)",
        "fn runtime__ready(role: u8)",
        "fn runtime__stop()",
        "fn runtime__stopped()",
        "fn wait__start(mode: u8)",
        "fn wait__done(outcome: u8)",
        "fn dispatch__start(token: u64, fd: i32, events: i16)",
        "fn dispatch__done(token: u64)",
        "fn fd__register(fd: i32, kind: u8, status: i32)",
        "fn buffer__read(token: u64, fd: i32, result: i64, errno: i32)",
        "fn buffer__write(token: u64, fd: i32, result: i64, errno: i32)",
        "fn spawn__start(kind: u8)",
        "fn spawn__parent(kind: u8, pid: i32, error: i32)",
    ] {
        assert!(TRACE.contains(declaration), "missing probe: {declaration}");
    }
}

#[test]
fn child_trampolines_and_signal_handler_have_no_probes() {
    for (path, source) in [
        ("src/process/mod.rs", PROCESS_SPAWN),
        ("src/process/pane.rs", PROCESS_SPAWN_PANE),
        ("src/runtime/signal.rs", SIGNAL),
    ] {
        assert!(
            !source.contains("crate::runtime::trace"),
            "USDT call must not enter {path}",
        );
    }
}

#[test]
fn server_runtime_probes_bracket_driver_signal_initialization() {
    let server_start = section(
        SERVER,
        "pub unsafe extern \"C\" fn server_start(",
        "async unsafe fn server_role_main(",
    );
    assert_order(
        server_start,
        &[
            "proc_fork_and_daemon(&raw mut fd)",
            "proc_clear_signals(client, 0",
            "run_role(|| server_role_main(",
        ],
    );
    let server_role = section(
        SERVER,
        "async unsafe fn server_role_main(",
        "unsafe fn server_loop(",
    );
    assert_order(
        server_role,
        &[
            "crate::runtime::trace::probes::runtime__start!",
            "RoleDriver::start()",
            "proc_prepare_signals(",
            "crate::runtime::bootstrap::restore_signals()",
            "crate::runtime::trace::probes::runtime__ready!",
            "server_create_socket(",
            "listener.install(",
        ],
    );
}

#[test]
fn failed_job_fork_snapshots_errno_before_the_lazy_probe() {
    let failure_probe = section(
        JOB,
        "#[cfg(feature = \"usdt-probes\")]\n        if pid == -1 {",
        "        if pid != 0 {",
    );
    assert_order(
        failure_probe,
        &[
            "let spawn_error = *__errno_location();",
            "crate::runtime::trace::probes::spawn__parent!",
            "spawn_error",
        ],
    );
    assert_eq!(failure_probe.matches("__errno_location()").count(), 1);
    assert!(!failure_probe.contains("unsafe { *__errno_location() }"));
}
