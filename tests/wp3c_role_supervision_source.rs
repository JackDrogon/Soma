const CLIENT: &str = include_str!("../src/app/client.rs");
const DRIVER: &str = include_str!("../src/app/driver.rs");
const IO: &str = include_str!("../src/runtime/io.rs");
const PROC: &str = include_str!("../src/process/proc.rs");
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
fn io_state_owns_the_joinset_and_io_resources_owns_task_metadata() {
    assert!(DRIVER.contains("tasks: JoinSet<IoTaskExit>"));
    assert!(IO.contains("tasks: Vec<(TaskId, TaskMetadata)>"));
    assert!(!DRIVER.contains("Vec<(TaskId, TaskMetadata)>"));

    let spawn = function(DRIVER, "fn try_spawn_io_task<F>(");
    assert_order(
        spawn,
        &[
            "resources.try_reserve_task(metadata)",
            "tasks.spawn_local(future)",
            "track_reserved_task(handle.id(), metadata)",
        ],
    );
}

#[test]
fn join_wait_has_an_empty_set_guard_and_bounded_independent_reaping() {
    let wait = function(DRIVER, "fn wait_for_progress(");
    assert_order(
        wait,
        &[
            "let has_tasks = !io.tasks.is_empty()",
            "let task = if has_tasks",
            "io.poll_task_completion(context)",
        ],
    );
    for independent in [
        "signals.poll_progress(context)",
        "legacy.wait_for_progress()",
        "io.deadlines.poll_ready(context)",
        "io.poll_data(context)",
    ] {
        assert!(wait.contains(independent), "wait omits {independent}");
    }

    let reap = function(DRIVER, "fn reap_completed_bounded(");
    assert!(reap.contains("reaped < limit && !self.tasks.is_empty()"));
    assert!(reap.contains("try_join_next_with_id()"));
}

#[test]
fn panic_cancel_stale_fences_and_continuations_have_explicit_terminal_paths() {
    let join = function(DRIVER, "fn observe_join(");
    for required in [
        "error.is_cancelled()",
        "error.is_panic()",
        "ObservedTaskExit::Stale",
        "ContinuationFailure::ProtocolViolation",
        "settle_continuations",
    ] {
        assert!(join.contains(required), "join handling omits {required}");
    }
    assert!(
        !join.contains("spawn"),
        "task failure transparently restarts work"
    );
    assert!(IO.contains("flow.observe_exit(exit)"));
    assert!(IO.contains("entry.residuals = residuals"));
}

#[test]
fn client_and_server_close_inside_the_async_role_before_runtime_drop() {
    let client = function(CLIENT, "async unsafe fn client_role_main(");
    assert_order(
        client,
        &[
            "proc_loop(client_proc, &mut driver, |driver| {",
            "proc_shutdown(client_proc, &mut driver).await",
            "driver.shutdown().await",
            "client_finish(saved_tio)",
            "crate::runtime::backend::shutdown()",
        ],
    );
    let finish = function(CLIENT, "unsafe fn client_finish(");
    assert_order(finish, &["control_wait_exit(STDIN_FILENO)", "tcsetattr("]);

    let server = function(SERVER, "async unsafe fn server_role_main(");
    assert_order(
        server,
        &[
            "proc_loop(",
            "proc_shutdown(server_proc, &mut driver).await",
            "job_kill_all(&mut driver.io_context())",
            "prompt_save_history()",
            "driver.shutdown().await",
            "crate::runtime::backend::shutdown()",
        ],
    );

    let shutdown = function(PROC, "async unsafe fn proc_shutdown(");
    assert!(shutdown.contains("proc_flush_peer_inner(peer, driver, false).await"));
    assert!(!client.contains("block_on("));
    assert!(!server.contains("block_on("));
    assert!(!shutdown.contains("block_on("));
}
