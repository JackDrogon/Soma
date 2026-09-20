const TTY: &str = include_str!("../src/terminal/tty.rs");
const TTY_DRIVER: &str = include_str!("../src/terminal/tty_driver.rs");
const TTY_KEYS: &str = include_str!("../src/terminal/tty_keys.rs");
const SERVER_CLIENT: &str = include_str!("../src/app/server_client.rs");
const SERVER: &str = include_str!("../src/app/server.rs");
const DRIVER: &str = include_str!("../src/app/driver.rs");
const IO: &str = include_str!("../src/runtime/io.rs");
const INPUT: &str = include_str!("../src/terminal/input.rs");

fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    source
        .split_once(start)
        .unwrap_or_else(|| panic!("missing section start: {start}"))
        .1
        .split_once(end)
        .unwrap_or_else(|| panic!("missing section end: {end}"))
        .0
}

fn assert_order(source: &str, terms: &[&str]) {
    let mut offset = 0;
    for term in terms {
        let found = source[offset..]
            .find(term)
            .unwrap_or_else(|| panic!("missing ordered term: {term}"));
        offset += found + term.len();
    }
}

#[test]
fn tty_fd_has_one_owned_root_and_one_active_registration() {
    assert!(SERVER_CLIENT.contains("UnregisteredResource::Fd(descriptor)"));
    assert!(TTY.contains("try_lease_pollable(resource)"));
    assert!(TTY.contains("IoTaskKind::TtyActive"));
    assert!(IO.contains("AsyncFd::new(FdLease(Rc::clone(descriptor)))"));
    assert!(!TTY.contains("event_in: event"));
    assert!(!TTY.contains("event_out: event"));
    assert!(!TTY.contains("fn tty_raw"));
}

#[test]
fn restore_order_and_join_barrier_are_explicit() {
    let restore = section(
        TTY_DRIVER,
        "async fn restore",
        "pub(crate) fn set_nonblocking",
    );
    assert_order(
        restore,
        &[
            "tty_get_winsize",
            "tcsetattr(",
            "expand(",
            "write_restore",
            "set_nonblocking(self.resource.as_fd(), false)",
        ],
    );
    assert_eq!(restore.matches("return;").count(), 2);

    let drive = section(TTY, "fn tty_drive", "fn tty_output_len");
    assert_order(
        drive,
        &[
            "resources().has_task(source)",
            "IoTaskKind::TtyRestore",
            "finish_quiesce(resource)",
            "tty_finish_close(tty)",
        ],
    );
    assert!(DRIVER.contains("tracked TTY restoration task failed"));
}

#[test]
fn key_deadline_stays_in_synchronous_core() {
    assert!(TTY_KEYS.contains("tty_arm_deadline("));
    assert!(TTY_KEYS.contains("DeadlineKind::TtyKey"));
    assert!(!TTY_KEYS.contains("soma_event_add"));
    assert!(TTY.contains("while tty_keys_next(tty) != 0 {}"));
    assert!(!TTY_DRIVER.contains("tty_keys_next"));
}

#[test]
fn input_parser_deadlines_are_driver_owned_and_revision_checked() {
    assert!(INPUT.contains("DeadlineKind::InputGround"));
    assert!(INPUT.contains("DeadlineKind::InputRequest"));
    assert!(INPUT.contains("DeadlineOwner::Input"));
    assert!(INPUT.contains("Some(due.revision)"));
    assert!(DRIVER.contains("input_deadlines: InputDeadlineContexts"));
    assert!(SERVER_CLIENT.contains("input_sync_deadlines(ictx, contexts, deadlines)"));
    assert!(SERVER_CLIENT.contains("input_handle_deadline(due, input_deadlines, deadlines)"));
    let client_loop = section(
        SERVER_CLIENT,
        "fn server_client_loop",
        "fn server_client_check_window_resize",
    );
    assert_order(
        client_loop,
        &[
            "server_client_sync_input_deadlines(driver);",
            "input_handle_deadline",
            "server_client_sync_input_deadlines(driver);",
        ],
    );
    assert!(!INPUT.contains("INPUT_DEADLINE_REGISTRY"));
    assert!(!INPUT.contains("NEXT_INPUT_DEADLINE_OWNER"));
    assert!(!INPUT.contains("LazyLock"));
    assert!(!INPUT.contains("Mutex<InputDeadline"));
    assert!(!INPUT.contains("AtomicU64"));
    assert!(!INPUT.contains("thread_local!"));
    assert!(!INPUT.contains("OnceCell"));
    assert!(!INPUT.contains("*mut IoContext"));
    assert!(!INPUT.contains("soma_event_add"));
    assert!(!INPUT.contains("request_timer: event"));
    assert!(!INPUT.contains("ground_timer: event"));
}

#[test]
fn client_and_tty_parent_calls_do_not_use_internal_foreign_declarations() {
    fn rust_sources(directory: &std::path::Path, paths: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("failed to read source directory") {
            let path = entry.expect("failed to read source entry").path();
            if path.is_dir() {
                rust_sources(&path, paths);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                paths.push(path);
            }
        }
    }

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    rust_sources(&root, &mut paths);
    for path in paths {
        let source = std::fs::read_to_string(&path).expect("failed to read Rust source");
        if !path.ends_with("app/server_client.rs") {
            assert!(
                !source.contains("unsafe fn server_client_"),
                "{} still calls native client state through self-FFI",
                path.display(),
            );
        }
        if !path.ends_with("terminal/tty.rs") {
            assert!(
                !source.contains("unsafe fn tty_stop_tty("),
                "{} still calls TTY parent teardown through self-FFI",
                path.display(),
            );
        }
        assert!(
            !source.contains("allow(improper_ctypes"),
            "{} suppresses native-state FFI diagnostics",
            path.display(),
        );
    }
}

#[test]
fn raw_retry_is_bounded_and_only_eagain_waits() {
    let raw = section(TTY_DRIVER, "async fn write_restore", "fn errno_to_io");
    assert!(raw.contains("0..TTY_RAW_ATTEMPTS"));
    assert!(raw.contains("Err(Errno::EAGAIN) => sleep(TTY_RAW_RETRY_DELAY).await"));
    assert!(raw.contains("Err(_) => break"));
    assert!(!raw.contains("timeout"));
}

#[test]
fn client_parent_uses_rust_allocation_and_drop() {
    let create = section(
        SERVER_CLIENT,
        "fn server_client_create_inner",
        "fn server_client_open",
    );
    assert!(create.contains("Box::<MaybeUninit<client>>::new"));
    assert!(!create.contains("xcalloc("));
    let free = section(
        SERVER_CLIENT,
        "fn server_client_free",
        "fn server_client_suspend",
    );
    assert!(free.contains("drop(Box::from_raw(c))"));
    assert!(!free.contains("free(c as"));
}

#[test]
fn redraw_output_is_submitted_before_the_role_waits_again() {
    let client_loop = section(
        SERVER_CLIENT,
        "fn server_client_loop",
        "fn server_client_check_window_resize",
    );
    assert_order(
        client_loop,
        &[
            "tty_drive(&raw mut (*c).tty, driver)",
            "server_client_check_redraw(c);",
            "server_client_reset_state(c);",
            "tty_submit_output(&raw mut (*c).tty);",
        ],
    );
}

#[test]
fn theme_colours_are_resolved_after_native_tty_start() {
    let drive = section(TTY, "fn tty_drive", "fn tty_output_len");
    assert_order(
        drive,
        &[
            "tty_start_tty_core(tty);",
            "server_client_update_theme_colours((*tty).client);",
        ],
    );

    let open = section(
        SERVER_CLIENT,
        "fn server_client_open",
        "fn server_client_attached_lost",
    );
    assert!(!open.contains("server_client_update_theme_colours"));
}

#[test]
fn terminal_exit_ack_waits_for_restore_but_control_exit_is_immediate() {
    let dispatch = section(
        SERVER_CLIENT,
        "fn server_client_dispatch(",
        "fn server_client_dispatch_command",
    );
    let exiting = section(dispatch, "205 =>", "216 | 215 =>");
    assert_order(
        exiting,
        &[
            "CLIENT_TERMINAL",
            "tty_close(&raw mut (*c).tty)",
            "msgtype::MSG_EXITED",
        ],
    );

    let drive = section(TTY, "fn tty_drive", "fn tty_output_len");
    assert_order(
        drive,
        &[
            "finish_quiesce(resource)",
            "tty_finish_close(tty)",
            "TtyDriveOutcome::Closed { notify_peer }",
        ],
    );
}

#[test]
fn tty_input_commands_are_queued_before_server_command_drain() {
    let server_loop = section(SERVER, "fn server_loop", "fn server_send_exit");
    assert_order(
        server_loop,
        &[
            "server_client_dispatch_tty(driver);",
            "cmdq_next(::core::ptr::null_mut::<client>(), &mut driver.io_context())",
            "server_client_loop(driver);",
        ],
    );

    let client_loop = section(
        SERVER_CLIENT,
        "fn server_client_loop",
        "fn server_client_check_window_resize",
    );
    assert!(!client_loop.contains("dispatch_tty_turn"));
}
