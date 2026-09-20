const CLIENT: &str = include_str!("../src/app/client.rs");
const DRIVER: &str = include_str!("../src/app/driver.rs");
const PROC: &str = include_str!("../src/process/proc.rs");
const REACTOR: &str = include_str!("../src/runtime/reactor.rs");
const SERVER: &str = include_str!("../src/app/server.rs");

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
fn production_role_runner_has_the_only_outer_block_on() {
    let run_role = function(DRIVER, "fn run_role<R>(");
    assert_eq!(run_role.matches(".block_on(").count(), 1);
    assert!(run_role.contains("local.run_until(role_main())"));

    let production_host = function(REACTOR, "fn new_for_role(");
    assert!(!production_host.contains("build_current_thread"));
    assert!(!production_host.contains("Runtime"));

    let production_wait = function(REACTOR, "async fn wait_for_progress(");
    assert!(!production_wait.contains("block_on"));
    assert!(production_wait.contains("wait_batch(&self.core, mode).await"));
}

#[test]
fn final_client_and_server_roles_enter_the_outer_runner_after_fork_boundaries() {
    let client = function(CLIENT, "fn client_main(");
    assert_order(
        client,
        &[
            "client_connect(socket_path, client_flags)",
            "if fd == -1",
            "run_role(|| client_role_main(",
        ],
    );

    let server = function(SERVER, "fn server_start(");
    assert_order(
        server,
        &[
            "proc_fork_and_daemon(&raw mut fd)",
            "proc_clear_signals(client, 0",
            "run_role(|| server_role_main(",
        ],
    );
}

#[test]
fn identify_flush_is_an_async_barrier_before_command_and_normal_loop() {
    let role = function(CLIENT, "async unsafe fn client_role_main(");
    assert_order(
        role,
        &[
            "client_send_identify(",
            "proc_flush_peer(client_peer, &mut driver).await",
            "if msg.0 == msgtype::MSG_COMMAND.0",
            "proc_send(",
            "proc_loop(client_proc, &mut driver, |driver| {",
        ],
    );
}

#[test]
fn proc_loop_awaits_then_dispatches_a_bounded_legacy_turn_before_maintenance() {
    let proc_loop = function(PROC, "async unsafe fn proc_loop<F>(");
    assert!(!proc_loop.contains("event_loop("));
    assert_order(
        proc_loop,
        &[
            "if (*tp.cast::<Process>()).exit != 0",
            "driver.wait_for_progress().await",
            "proc_dispatch_peer_events(tp, driver)",
            "driver.dispatch_legacy_turn()",
            "driver.dispatch_io_turn()",
            "(*tp.cast::<Process>()).exit",
            "loopcb(driver)",
        ],
    );

    assert!(DRIVER.contains("const LEGACY_DISPATCH_QUANTUM"));
    assert!(DRIVER.contains("LegacyTail"));
}
