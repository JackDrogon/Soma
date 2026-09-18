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

#[test]
fn internal_resource_probe_is_absent_without_its_private_cfg() {
    assert!(BUILD.contains("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)"));
    assert!(RUNTIME.contains("#[cfg(soma_internal_resource_probe)]\npub(crate) mod probe;"));
    assert!(!RUNTIME.contains("pub mod probe;"));
    assert!(cfg_guarded(CONTROL, "let probe_queue ="));
    assert!(CONTROL.contains(
        "*off = (evbuffer_get_length(bufferevent_get_output((*cs).write_event) as *const evbuffer)"
    ));

    for (source, hook) in [
        (CONTROL, "crate::runtime::probe::"),
        (WINDOW, "crate::runtime::probe::"),
        (SERVER_CLIENT, "crate::runtime::probe::"),
        (SERVER_FN, "crate::runtime::probe::"),
        (PIPE_PANE, "crate::runtime::probe::"),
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
    for source in [WINDOW, SERVER_FN, PIPE_PANE] {
        assert_eq!(
            source.matches("observe_pipe_before_free(").count(),
            source.matches("bufferevent_free((*wp).pipe_event)").count(),
            "every real pipe release boundary must be observed"
        );
    }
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

    let read = WINDOW.split_once("fn window_pane_read_callback").unwrap().1;
    assert!(read.contains("observe_pipe_enqueue"));
    let ready = WINDOW.split_once("fn window_pane_destroy_ready").unwrap().1;
    assert!(ready.contains("observe_pipe_queue"));
    let destroy = WINDOW.split_once("fn window_pane_destroy(").unwrap().1;
    assert!(destroy.contains("observe_pipe_before_free"));

    let maintenance = SERVER_CLIENT
        .split_once("fn server_client_check_pane_buffer")
        .unwrap()
        .1;
    assert!(maintenance.contains("observe_pane_maintenance"));
    assert!(
        maintenance.find("observe_pane_maintenance").unwrap()
            < maintenance
                .find("if off != 0 {\n        bufferevent_disable")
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
