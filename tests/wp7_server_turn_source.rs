const SERVER: &str = include_str!("../src/app/server.rs");

fn server_loop() -> &'static str {
    let start = SERVER.find("unsafe fn server_loop(").unwrap();
    let end = SERVER[start..]
        .find("unsafe extern \"C\" fn server_send_exit")
        .unwrap();
    &SERVER[start..start + end]
}

fn position(source: &str, needle: &str) -> usize {
    source
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"))
}

#[test]
fn server_turn_maintains_new_work_before_any_return() {
    let source = server_loop();
    let endpoint_dispatch = position(source, "endpoint_dispatch(driver);");
    let command_drain = position(
        source,
        "cmdq_next(::core::ptr::null_mut::<client>(), &mut driver.io_context())",
    );
    let client_loop = position(source, "server_client_loop(driver);");
    let post_client = &source[client_loop..];
    let pane_maintain = client_loop
        + position(
            post_client,
            "window_pane_lifecycle_dispatch(&mut driver.io_context());",
        );
    let control_maintain = position(
        source,
        "control_lifecycle_dispatch(&mut driver.io_context());",
    );
    let control_dispatch = position(source, "control_dispatch();");

    assert!(endpoint_dispatch < command_drain);
    assert!(command_drain < client_loop);
    assert!(client_loop < pane_maintain);
    assert!(pane_maintain < control_maintain);
    assert!(control_maintain < control_dispatch);
    assert!(!source.contains("endpoint_maintain("));
    let completion_drain = position(source, "if file_fire_pending_done() {");
    let core_wake = position(source, "driver.io_context().request_core_turn();");
    assert!(control_dispatch < completion_drain);
    assert!(completion_drain < core_wake);
    assert!(
        source
            .match_indices("return ")
            .all(|(index, _)| core_wake < index)
    );
    assert!(
        source
            .match_indices("return ")
            .all(|(index, _)| control_dispatch < index)
    );
}
