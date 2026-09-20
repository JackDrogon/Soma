use std::fs;
use std::path::PathBuf;

fn source(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap_or_else(|error| panic!("failed to read {}: {}", path, error))
}

#[test]
fn control_encode_scheduling_is_client_local() {
    let control = source("src/control/mod.rs");

    assert!(!control.contains("PENDING_ENCODE"));
    assert!(!control.contains("client_control_resource"));
    assert!(control.contains("(*cs).encode_requested = 1;"));
    assert!(control.contains("let next = (*c).entry.tqe_next;"));
    assert!(control.contains("ModelLink::Control(key)"));
}

#[test]
fn clients_register_a_generational_model_key_for_their_box_lifetime() {
    let clients = source("src/app/server_client.rs");
    let io = source("src/runtime/io.rs");

    assert!(clients.contains("model_handle: Option<ModelHandle>"));
    assert!(clients.contains("model_key: Option<ClientKey>"));
    assert!(clients.contains("try_register_client"));
    assert!(clients.contains("unregister_client"));
    assert!(io.contains("Control(ClientKey)"));
    assert!(!io.contains("Control(ResourceId)"));
}
