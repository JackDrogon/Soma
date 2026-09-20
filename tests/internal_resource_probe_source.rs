const BUILD: &str = include_str!("../build.rs");
const RUNTIME: &str = include_str!("../src/runtime/mod.rs");
const PROBE: &str = include_str!("../src/runtime/probe.rs");
const BACKEND: &str = include_str!("../src/runtime/backend.rs");
const REACTOR: &str = include_str!("../src/runtime/reactor.rs");
const CONTROL: &str = include_str!("../src/control/mod.rs");
const WINDOW: &str = include_str!("../src/mux/window.rs");
const SERVER_CLIENT: &str = include_str!("../src/app/server_client.rs");
const SERVER_FN: &str = include_str!("../src/app/server_fn.rs");
const PIPE_PANE: &str = include_str!("../src/command/cmd_pipe_pane.rs");

fn cfg_guarded(source: &str, needle: &str) -> bool {
    let offset = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing source hook: {needle}"));
    source[..offset]
        .lines()
        .rev()
        .take(3)
        .any(|line| line.trim() == "#[cfg(soma_internal_resource_probe)]")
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

fn assert_canonical_pipe_release_observation() {
    let release = section(
        WINDOW,
        "unsafe fn window_pane_finish_close_set",
        "unsafe fn window_pane_lifecycle_step",
    );
    assert_eq!(
        WINDOW.matches("drop(Box::from_raw(close.pipe))").count(),
        1,
        "pipe endpoints must have one authoritative release boundary"
    );
    assert_eq!(
        WINDOW.matches("observe_pipe_before_free(").count(),
        1,
        "the authoritative pipe release must have one observation"
    );
    assert!(cfg_guarded(release, "observe_pipe_before_free("));
    assert_order(
        release,
        &[
            "if !close.pipe.is_null() && close.pipe != close.pane",
            "observe_pipe_before_free(",
            "window_pane_pipe_queue(wp)",
            "(*wp).pipe_endpoint = EndpointHandle::NULL;",
            "(*wp).pipe_fd = -1;",
            "drop(Box::from_raw(close.pipe));",
        ],
    );
}

#[test]
fn internal_resource_probe_is_absent_without_its_private_cfg() {
    assert!(BUILD.contains("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)"));
    assert!(RUNTIME.contains("#[cfg(soma_internal_resource_probe)]\npub(crate) mod probe;"));
    assert!(!RUNTIME.contains("pub mod probe;"));
    assert!(cfg_guarded(
        CONTROL,
        "let probe_queue = control_write_queue(cs);"
    ));
    assert!(CONTROL.contains("*off = (control_write_queue(cs) >= CONTROL_BUFFER_LOW as size_t)"));

    for (source, hook) in [
        (CONTROL, "crate::runtime::probe::"),
        (WINDOW, "crate::runtime::probe::"),
        (SERVER_CLIENT, "crate::runtime::probe::"),
    ] {
        assert!(
            cfg_guarded(source, hook),
            "probe hook lacks a direct cfg guard"
        );
    }
}

#[test]
fn probe_state_is_rust_owned_bounded_and_backend_snapshots_keep_full_categories() {
    assert!(PROBE.contains("thread_local!"));
    assert!(PROBE.contains("const MAX_TRACE_EVENTS:"));
    assert!(PROBE.contains("dropped_events"));
    assert!(!PROBE.contains("legacy_"));
    assert!(PROBE.contains("tokio_objects"));
    assert!(PROBE.contains("tokio_reserved"));
    assert!(PROBE.contains("tokio_buffers"));
    assert!(PROBE.contains("tokio_buffered_ios"));
    assert!(PROBE.contains("host_events"));
    assert!(PROBE.contains("host_registrations"));
    assert!(PROBE.contains("host_ready"));

    assert!(BACKEND.contains("tokio_objects: objects.len()"));
    assert!(BACKEND.contains("Object::Reserved =>"));
    assert!(BACKEND.contains("Object::Buffer(_) =>"));
    assert!(BACKEND.contains("Object::BufferedIo(_) =>"));
    assert!(REACTOR.contains("core.registrations.len()"));
    assert!(PROBE.contains("crate::runtime::backend::resource_snapshot()"));
    assert!(PROBE.contains("kind=resource schema=2"));
    assert!(PROBE.contains("schema=2 kind=shutdown"));
}

#[test]
fn observations_cover_real_queue_mutations_and_final_maintenance_decision() {
    assert_canonical_pipe_release_observation();
    assert!(!SERVER_FN.contains("observe_pipe_before_free("));
    assert!(!PIPE_PANE.contains("observe_pipe_before_free("));

    let server_destroy = section(
        SERVER_FN,
        "pub unsafe extern \"C\" fn server_destroy_pane(",
        "pub(crate) unsafe fn server_destroy_pane_after_close(",
    );
    assert_order(
        server_destroy,
        &[
            "window_pane_request_server_destroy(wp, notify != 0)",
            "PaneLifecycleResult::Ready => server_destroy_pane_after_close(wp, notify)",
        ],
    );

    let window_finish = section(
        WINDOW,
        "unsafe fn window_finish_close_set",
        "unsafe fn window_has_pending_pane_lifecycle",
    );
    assert!(window_finish.contains("window_pane_finish_close_set(pane, owner.close);"));
    let dispatch = section(
        WINDOW,
        "pub(crate) unsafe fn window_pane_lifecycle_dispatch",
        "#[unsafe(no_mangle)]\npub unsafe extern \"C\" fn window_pane_set_event",
    );
    assert_order(
        dispatch,
        &[
            "if completion.release_endpoints",
            "window_pane_finish_close_set(completion.pane, completion.close);",
            "match completion.action",
            "PaneCloseAction::ServerDestroy { notify }",
            "server_destroy_pane_after_close(",
        ],
    );

    for function in [
        "fn control_write_line",
        "fn control_flush_all_blocks",
        "fn control_write_data",
        "fn control_pane_offset",
    ] {
        let section = CONTROL.split_once(function).unwrap().1;
        assert!(
            section.contains("crate::runtime::probe::"),
            "missing hook in {function}"
        );
    }

    let read = WINDOW.split_once("fn window_pane_read_turn").unwrap().1;
    assert_order(
        read,
        &[
            "let probe_pipe_before = window_pane_pipe_queue(wp);",
            "pipe.write(",
            "observe_pipe_enqueue(",
            "probe_pipe_before,",
            "window_pane_pipe_queue(wp),",
            "window_pane_update_used_data(",
        ],
    );
    let ready = WINDOW.split_once("fn window_pane_destroy_ready").unwrap().1;
    assert_order(
        ready,
        &[
            "observe_pipe_queue(",
            "window_pane_pipe_queue(wp),",
            "window_pane_pipe_queue(wp) != 0",
        ],
    );
    let maintenance = SERVER_CLIENT
        .split_once("fn server_client_check_pane_buffer")
        .unwrap()
        .1;
    assert!(maintenance.contains("observe_pane_maintenance"));
    assert!(
        maintenance.find("observe_pane_maintenance").unwrap()
            < maintenance
                .find("if off != 0 {\n        window_pane_set_read_enabled(wp, false)")
                .unwrap()
    );
}

#[test]
fn control_pressure_observation_is_explicitly_bound_and_reasoned() {
    assert!(PROBE.contains("kind=summary schema=2"));
    assert!(PROBE.contains("control reset requires pane and client pid"));
    assert!(PROBE.contains("control_target_pane="));
    assert!(PROBE.contains("control_target_client_pid="));
    assert!(PROBE.contains("ControlDecisionReason::QueueThreshold"));
    assert!(PROBE.contains("attached_clients == 1"));
    assert!(PROBE.contains("state.control.threshold_off.is_some()"));
    assert!(CONTROL.contains("ControlDecisionReason::NoOutput"));
    assert!(CONTROL.contains("ControlDecisionReason::Paused"));
    assert!(CONTROL.contains("ControlDecisionReason::PaneOff"));
    assert!(CONTROL.contains("ControlDecisionReason::QueueThreshold"));
    assert!(CONTROL.contains("(*c).pid"));
}
