use std::fs;
use std::path::Path;

const CMD_PIPE_PANE: &str = include_str!("../src/command/cmd_pipe_pane.rs");
const JOB: &str = include_str!("../src/process/job.rs");
const LIB: &str = include_str!("../src/lib.rs");
const PROC: &str = include_str!("../src/process/proc.rs");
const TMUX: &str = include_str!("../src/app/tmux.rs");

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
fn pipe_pane_post_fork_branch_is_only_the_private_trampoline() {
    let child = section(CMD_PIPE_PANE, "        0 =>", "        _ =>");

    for forbidden in [
        "proc_clear_signals",
        "server_proc",
        "event_",
        "bufferevent_",
        "format_",
        "log_",
        "free(",
        "execl(",
        "dup2(",
        "open(",
        "closefrom(",
    ] {
        assert!(
            !child.contains(forbidden),
            "post-fork branch still contains forbidden work `{forbidden}`:\n{child}"
        );
    }
    assert!(child.contains("pipe_pane_child_exec(&spawn_data)"));
}

#[test]
fn parent_prepares_spawn_data_and_keeps_existing_cleanup_stages() {
    let function = section(
        CMD_PIPE_PANE,
        "unsafe extern \"C\" fn cmd_pipe_pane_exec",
        "unsafe extern \"C\" fn cmd_pipe_pane_read_callback",
    );

    assert_order(
        function,
        &[
            "format_expand_time(",
            "sigfillset(&raw mut set)",
            "sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset)",
            "PipePaneSpawnData::prepare(",
            "fork() as pid_t",
        ],
    );
    assert_eq!(function.matches("free(cmd as *mut").count(), 2);
    assert_order(
        function,
        &[
            "-1 =>",
            "sigprocmask(",
            "cmdq_error(",
            "close(pipe_fd[0usize])",
            "close(pipe_fd[1usize])",
            "free(cmd as *mut",
            "0 =>",
            "_ =>",
            "sigprocmask(",
            "close(pipe_fd[1usize])",
            "(*wp).pipe_fd = pipe_fd[0usize]",
            "memcpy(",
            "setblocking(",
            "bufferevent_new(",
            "free(cmd as *mut",
        ],
    );
}

#[test]
fn trampoline_source_is_audited_and_signal_policy_has_one_truth() {
    let spawn_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/process/mod.rs");
    let spawn = fs::read_to_string(&spawn_path).expect("missing private process_spawn module");
    let trampoline = section(&spawn, "pub(crate) unsafe fn pipe_pane_child_exec", "\n}");

    for forbidden in [
        "proc_clear_signals",
        "event_",
        "runtime",
        "tokio",
        "log",
        "Vec",
        "String",
        "CString",
        "Box",
        "alloc",
        "unwrap",
        "expect",
        "panic",
        "format!",
    ] {
        assert!(
            !trampoline.contains(forbidden),
            "child trampoline contains forbidden work `{forbidden}`:\n{trampoline}"
        );
    }
    assert!(spawn.contains("command: *const c_char"));
    assert!(spawn.contains("caller-owned C buffer copied by fork"));
    assert!(spawn.contains("sa_mask: __sigset_t { __val: [0; 16] }"));
    assert!(spawn.contains("sa_flags: SA_RESTART"));
    assert!(spawn.contains("sa_handler: SIG_DFL"));
    assert_eq!(LIB.matches("mod process;").count(), 1);
    assert!(!LIB.contains("pub mod job;"));
    assert!(!LIB.contains("pub mod proc;"));

    for required in [
        "reset_dispositions()",
        "restore_mask()",
        "close(",
        "setpgid(",
        "open(",
        "dup2(",
        "closefrom(",
        "execl(",
        "_exit(",
    ] {
        assert!(
            trampoline.contains(required),
            "child trampoline omits `{required}`"
        );
    }
    let reset_dispositions = section(&spawn, "pub(crate) unsafe fn reset_dispositions", "\n}");
    assert_order(
        reset_dispositions,
        &[
            "reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND",
            "reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND",
        ],
    );
    for forbidden in [
        "event_", "runtime", "tokio", "log", "alloc", "unwrap", "expect", "panic",
    ] {
        assert!(
            !reset_dispositions.contains(forbidden),
            "signal reset contains forbidden work `{forbidden}`:\n{reset_dispositions}"
        );
    }
    let restore_mask = section(&spawn, "pub(crate) unsafe fn restore_mask", "\n}");
    assert!(restore_mask.contains("sigprocmask("));
    assert!(restore_mask.contains("SIG_SETMASK"));

    let reset = section(
        PROC,
        "pub(crate) unsafe fn reset_signal_dispositions",
        "#[unsafe(no_mangle)]",
    );
    assert!(reset.contains("sigaction(*signal, action"));
    for forbidden in [
        "event_", "runtime", "tokio", "log", "alloc", "unwrap", "expect", "panic",
    ] {
        assert!(
            !reset.contains(forbidden),
            "shared disposition reset contains forbidden work `{forbidden}`:\n{reset}"
        );
    }

    let clear = section(PROC, "fn proc_clear_signals", "fn proc_add_peer");
    assert_order(
        clear,
        &[
            "reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND",
            "event_del(&raw mut (*tp).ev_sigint)",
            "event_del(&raw mut (*tp).ev_sigwinch)",
            "if defaults != 0",
            "reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND",
        ],
    );

    assert!(PROC.contains(
        "PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[::core::ffi::c_int] = &[SIGPIPE, SIGTSTP]"
    ));
    assert!(PROC.contains(
        "SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH"
    ));
    assert!(
        !PROC.contains("PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[::core::ffi::c_int] = &[SIGTTIN")
    );
    assert!(
        !PROC.contains("PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[::core::ffi::c_int] = &[SIGTTOU")
    );
}

#[test]
fn job_post_fork_branch_is_only_the_private_trampoline() {
    let function = section(
        JOB,
        "pub unsafe extern \"C\" fn job_run",
        "pub unsafe extern \"C\" fn job_transfer",
    );
    let child = section(function, "            0 => {", "            _ => {");

    for forbidden in [
        "proc_clear_signals",
        "environ_set(",
        "environ_push(",
        "environ_free(",
        "event_",
        "bufferevent_",
        "cmd_copy_argv(",
        "log_",
        "free(",
        "setenv(",
        "execl(",
        "execvp(",
        "dup2(",
        "open(",
        "closefrom(",
    ] {
        assert!(
            !child.contains(forbidden),
            "job post-fork branch still contains forbidden work `{forbidden}`:\n{child}"
        );
    }
    assert!(child.contains("job_child_exec(&spawn_data)"));
    assert_order(
        function,
        &[
            "shell_argv0(shell, 0 as ::core::ffi::c_int)",
            "PreparedArgv::prepare(",
            "find_home_candidate()",
            "PreparedEnvironment::prepare(",
            "sigprocmask(SIG_BLOCK",
            "JobSpawnData::prepare(",
            "fork() as pid_t",
            "if pid != 0",
            "cmd_log_argv(",
            "match pid",
            "job_child_exec(&spawn_data)",
            "sigprocmask(",
            "environ_free(env)",
            "free(argv0 as *mut ::core::ffi::c_void)",
            "job = xcalloc(",
        ],
    );
    assert_eq!(function.matches("free(argv0 as *mut").count(), 2);
    assert!(!function.contains("PreparedShellArgv0::prepare("));
}

#[test]
fn shell_argv0_name_selection_is_shared_without_changing_the_c_wrapper() {
    let spawn_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/process/mod.rs");
    let spawn = fs::read_to_string(&spawn_path).expect("missing private process_spawn module");
    let lookup = section(
        TMUX,
        "pub(crate) unsafe fn shell_argv0_name",
        "#[unsafe(no_mangle)]\npub unsafe extern \"C\" fn shell_argv0",
    );
    let wrapper = section(
        TMUX,
        "pub unsafe extern \"C\" fn shell_argv0",
        "#[unsafe(no_mangle)]\npub unsafe extern \"C\" fn setblocking",
    );
    let prepared = section(
        &spawn,
        "impl PreparedShellArgv0",
        "#[derive(Clone, Copy)]\npub(crate) struct ChildArgv",
    );

    assert!(lookup.contains("strrchr(shell"));
    assert!(wrapper.contains("let name = shell_argv0_name(shell)"));
    assert!(wrapper.contains("xasprintf("));
    assert!(prepared.contains("shell_argv0_name(shell)"));
    assert!(!prepared.contains("rposition"));
    assert!(!spawn.contains("#[allow(clippy::too_many_arguments)]"));
}

#[test]
fn job_trampoline_is_all_syscalls_and_keeps_the_original_order() {
    let spawn_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/process/mod.rs");
    let spawn = fs::read_to_string(&spawn_path).expect("missing private process_spawn module");
    let trampoline = section(&spawn, "pub(crate) unsafe fn job_child_exec", "\n}");

    for forbidden in [
        "proc_clear_signals",
        "environ_set",
        "environ_push",
        "environ_free",
        "event_",
        "bufferevent_",
        "runtime",
        "tokio",
        "log",
        "Vec",
        "String",
        "CString",
        "Box",
        "alloc",
        "drop",
        "free(",
        "unwrap",
        "expect",
        "panic",
        "format!",
        "setenv(",
    ] {
        assert!(
            !trampoline.contains(forbidden),
            "job child trampoline contains forbidden work `{forbidden}`:\n{trampoline}"
        );
    }
    assert_order(
        trampoline,
        &[
            "reset_dispositions()",
            "restore_mask()",
            "chdir(",
            "install()",
            "dup2(",
            "closefrom(",
            "install()",
            "execl(",
            "execvp(",
            "_exit(1)",
        ],
    );

    assert_eq!(spawn.matches("libc_environ =").count(), 1);
    let install = section(&spawn, "pub(crate) unsafe fn install", "\n}");
    assert_order(
        install,
        &[
            "if self.prep_failed",
            "return false",
            "libc_environ =",
            "true",
        ],
    );
    for forbidden in [
        "event_",
        "bufferevent_",
        "runtime",
        "tokio",
        "log",
        "Vec",
        "String",
        "CString",
        "Box",
        "alloc",
        "drop",
        "free(",
        "unwrap",
        "expect",
        "panic",
        "format!",
    ] {
        assert!(
            !install.contains(forbidden),
            "environment install contains forbidden work `{forbidden}`:\n{install}"
        );
    }
}
