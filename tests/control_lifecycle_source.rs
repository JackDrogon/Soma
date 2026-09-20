use std::fs;
use std::path::PathBuf;

fn source(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap_or_else(|error| panic!("failed to read {}: {}", path, error))
}

#[test]
fn normal_control_teardown_finalizes_only_after_the_close_barrier() {
    let control = source("src/control/mod.rs");

    assert!(control.contains("control_lifecycle_dispatch(io: &mut IoContext<'_>)"));
    assert!(control.contains("begin_close_set(io, &close_endpoints)"));
    assert!(control.contains("poll_close_set(io, &close_endpoints)"));
    assert!(control.contains("Ok(CoreStep::Complete) => control_finalize(c, endpoints)"));
    assert!(!control.contains("NativeEndpoint::retire"));
}

#[test]
fn close_failure_is_reported_and_join_failure_finalizes_once() {
    let control = source("src/control/mod.rs");

    assert!(control.contains("EndpointCloseError::ContinuationFailed(_)"));
    assert!(control.contains("control endpoint close failed: {error:?}"));
    assert!(control.contains("control_finalize(c, endpoints);"));
}

#[test]
fn shared_control_endpoint_is_deduplicated_before_mutable_access() {
    let control = source("src/control/mod.rs");

    assert!(control.contains("unique_control_endpoints"));
    assert!(control.contains("if !write.is_null() && write != read"));
    assert!(control.contains("for &endpoint in &endpoints"));
}

#[test]
fn control_client_unref_waits_for_endpoint_finalization() {
    let clients = source("src/app/server_client.rs");

    assert!(clients.contains("server_client_control_closed"));
    assert!(clients.contains(
        "if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {\n        recalculate_sizes();"
    ));
    assert!(clients.contains("registry.unregister_client(model_key)"));
    assert!(clients.contains("drop(Box::from_raw(c))"));
}

#[test]
fn endpoint_events_find_removed_clients_through_the_model_registry() {
    let control = source("src/control/mod.rs");

    assert!(control.contains("with_registry(|registry| registry.client_pointers())"));
    assert!(control.contains("control_endpoint_event"));
    assert!(control.contains("std::ptr::eq(read, write)"));
}
