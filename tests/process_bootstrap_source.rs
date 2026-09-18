const CLIENT: &str = include_str!("../src/app/client.rs");
const PROC: &str = include_str!("../src/process/proc.rs");
const SERVER: &str = include_str!("../src/app/server.rs");
const TMUX: &str = include_str!("../src/app/tmux.rs");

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
fn process_preparation_is_state_only_and_start_keeps_logging_order() {
    let prepare = function(PROC, "fn proc_prepare(");
    for forbidden in ["event_", "soma_legacy", "runtime", "tokio"] {
        assert!(
            !prepare.contains(forbidden),
            "process preparation contains backend work `{forbidden}`:\n{prepare}"
        );
    }
    for required in [
        "xcalloc(",
        "xstrdup(name)",
        "sigprocmask(",
        "SIG_SETMASK",
        "&raw mut (*tp).original_signal_mask",
        "(*tp).peers.tqh_first",
        "(*tp).peers.tqh_last",
    ] {
        assert!(
            prepare.contains(required),
            "process preparation omits `{required}`"
        );
    }

    for removed in [
        "proc_report_legacy_backend",
        "event_get_version",
        "event_get_method",
    ] {
        assert!(
            !PROC.contains(removed),
            "process source retains `{removed}`"
        );
    }

    let start = function(PROC, "fn proc_start(");
    assert_order(
        start,
        &[
            "log_open(name)",
            "setproctitle(",
            "uname(&raw mut u)",
            "started (%ld)",
            "on %s %s %s",
            "using Rust terminfo",
            "proc_prepare(name)",
        ],
    );
}

#[test]
fn signal_disposition_preparation_is_separate_from_backend_watchers() {
    let prepare = function(PROC, "fn proc_prepare_signals(");
    assert!(prepare.contains("(*tp).signalcb = signalcb"));
    for signal in ["SIGPIPE", "SIGTSTP", "SIGTTIN", "SIGTTOU", "SIGQUIT"] {
        assert!(
            prepare.contains(&format!("sigaction({signal}")),
            "signal preparation omits {signal}"
        );
    }
    for forbidden in ["event_set(", "event_add(", "runtime", "tokio"] {
        assert!(
            !prepare.contains(forbidden),
            "signal preparation contains backend work `{forbidden}`:\n{prepare}"
        );
    }

    let activate = function(PROC, "fn proc_activate_signals(");
    assert_eq!(activate.matches("event_set(").count(), 8);
    assert_eq!(activate.matches("event_add(").count(), 8);
    assert!(!activate.contains("sigaction("));
    assert_order(
        activate,
        &[
            "ev_sigint",
            "ev_sighup",
            "ev_sigchld",
            "ev_sigcont",
            "ev_sigterm",
            "ev_sigusr1",
            "ev_sigusr2",
            "ev_sigwinch",
        ],
    );

    let compatibility_wrapper = function(PROC, "fn proc_set_signals(");
    assert_order(
        compatibility_wrapper,
        &[
            "proc_prepare_signals(tp, signalcb)",
            "proc_activate_signals(tp)",
        ],
    );
}

#[test]
fn client_and_server_keep_tokio_bootstrap_and_error_order() {
    let client = function(CLIENT, "fn client_main(");
    assert_order(
        client,
        &[
            "crate::runtime::bootstrap::block_signals()",
            "client_proc = proc_start(",
            "proc_set_original_signal_mask(",
            "proc_prepare_signals(",
            "client_flags =",
            "client_connect(socket_path, client_flags)",
            "crate::runtime::backend::start()",
            "proc_activate_signals(client_proc as *mut crate::process::proc::tmuxproc)",
            "client_signal(SIGCHLD)",
            "crate::runtime::bootstrap::restore_signals()",
            "proc_add_peer(",
        ],
    );
    let connect_failure = client
        .split_once("if fd == -1")
        .expect("missing client connect failure")
        .1
        .split_once("return 1 as")
        .expect("missing client connect failure return")
        .0;
    assert_order(
        connect_failure,
        &[
            "crate::runtime::bootstrap::restore_signals()",
            "if *__errno_location() == ECONNREFUSED",
            "error connecting to %s (%s)",
        ],
    );

    let server = function(SERVER, "fn server_start(");
    assert_order(
        server,
        &[
            "proc_fork_and_daemon(&raw mut fd)",
            "proc_clear_signals(client, 0",
            "crate::runtime::backend::start()",
            "server_proc = proc_start(",
            "proc_set_original_signal_mask(",
            "proc_prepare_signals(",
            "proc_activate_signals(server_proc as *mut crate::process::proc::tmuxproc)",
            "server_signal(SIGCHLD)",
            "crate::runtime::bootstrap::restore_signals()",
            "tty_create_log()",
            "server_create_socket(",
            "server_client_create(fd)",
            "unlink(lockfile)",
            "free(lockfile",
            "close(lockfd)",
            "server_add_accept(",
            "proc_loop(",
        ],
    );

    let entry = function(TMUX, "unsafe fn main_0(");
    assert_order(
        entry,
        &[
            "client_main(argc, argv, flags, feat)",
            "crate::runtime::backend::shutdown()",
            "exit(retval)",
        ],
    );

    for removed in ["event_reinit", "osdep_event_init", "selected_backend"] {
        assert!(
            !client.contains(removed),
            "client bootstrap retains `{removed}`"
        );
        assert!(
            !server.contains(removed),
            "server bootstrap retains `{removed}`"
        );
        assert!(
            !entry.contains(removed),
            "main bootstrap retains `{removed}`"
        );
    }
}

#[test]
fn self_exec_restores_the_saved_mask_without_changing_exec_failure_flow() {
    let exec = function(CLIENT, "fn client_exec(");
    assert_order(
        exec,
        &[
            "shell_argv0(",
            "setenv(",
            "proc_clear_signals(client_proc, 1",
            "proc_restore_signal_mask(client_proc as *mut crate::process::proc::tmuxproc)",
            "setblocking(STDIN_FILENO",
            "setblocking(STDOUT_FILENO",
            "setblocking(STDERR_FILENO",
            "closefrom(STDERR_FILENO + 1",
            "execl(",
            "fatal(b\"execl failed",
        ],
    );

    let restore = function(PROC, "fn proc_restore_signal_mask(");
    assert_order(
        restore,
        &[
            "sigprocmask(",
            "SIG_SETMASK",
            "&raw mut (*tp).original_signal_mask",
        ],
    );
    for forbidden in ["sigemptyset", "sigfillset", "event_", "runtime", "tokio"] {
        assert!(
            !restore.contains(forbidden),
            "saved-mask restoration contains forbidden work `{forbidden}`:\n{restore}"
        );
    }
}
