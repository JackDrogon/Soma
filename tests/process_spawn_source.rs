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
    let exec = section(
        CMD_PIPE_PANE,
        "unsafe extern \"C\" fn cmd_pipe_pane_exec",
        "pub(crate) struct OwnedPipePaneRequest",
    );
    assert_order(
        exec,
        &[
            "let old_fd = (*wp).pipe_fd;",
            "format_expand_time(",
            "CStr::from_ptr(formatted).to_owned()",
            "free(formatted.cast());",
            "prepare_pipe_pane_request(item, wp, command, out, r#in)",
            "if old_fd != -1",
            "cmdq_defer_completion(item)",
            "window_pane_request_pipe_command(wp, request)",
            "CMD_RETURN_WAIT",
            "commit_pipe_pane_request_now(request, wp, io)",
        ],
    );
    assert!(!exec.contains("fork()"));
    assert!(!exec.contains("pipe_pane_child_exec"));
    assert!(CMD_PIPE_PANE.contains("command: Option<CString>"));

    let spawn = section(
        CMD_PIPE_PANE,
        "unsafe fn run_pipe_pane_request",
        "pub(crate) unsafe fn commit_pipe_pane_request_now",
    );
    assert_order(
        spawn,
        &[
            "let Some(command) = request.command.as_ref()",
            "socketpair(",
            "PreparedArgv::prepare(",
            "PreparedExec::prepare_path_for(",
            "PreparedExec::prepare(",
            "sigfillset(&raw mut set)",
            "sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset)",
            "PipePaneSpawnData::prepare(",
            "fork() as pid_t",
        ],
    );
    assert_order(
        spawn,
        &[
            "-1 =>",
            "sigprocmask(",
            "cmdq_error(",
            "close(pipe_fd[0usize])",
            "close(pipe_fd[1usize])",
            "0 =>",
            "pipe_pane_child_exec(&spawn_data)",
            "_ =>",
            "sigprocmask(",
            "close(pipe_fd[1usize])",
            "(*wp).pipe_fd = pipe_fd[0usize]",
            "memcpy(",
            "(*wp).pipe_endpoint = EndpointHandle::new(NativeEndpoint::create(",
            "OwnedFd::from_raw_fd((*wp).pipe_fd)",
            "ModelLink::Pane((*wp).id)",
            ".open(io)",
            "CMD_RETURN_NORMAL",
        ],
    );

    let immediate_commit = section(
        CMD_PIPE_PANE,
        "pub(crate) unsafe fn commit_pipe_pane_request_now",
        "pub(crate) unsafe fn commit_pipe_pane_request(",
    );
    assert!(immediate_commit.contains("run_pipe_pane_request(&request, wp, io)"));
    let deferred_commit = section(
        CMD_PIPE_PANE,
        "pub(crate) unsafe fn commit_pipe_pane_request(",
        "pub(crate) unsafe fn complete_pipe_pane_request(",
    );
    assert_order(
        deferred_commit,
        &[
            "run_pipe_pane_request(&request, wp, io)",
            "drop(request)",
            "cmdq_complete_pending(item, retval, io)",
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
    assert!(spawn.contains("exec: ChildExec"));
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
        "exec_in_child()",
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
            "if defaults != 0",
            "reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND",
        ],
    );
    assert!(!clear.contains("event_"));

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
    let function = section(JOB, "pub unsafe fn job_run", "pub unsafe fn job_transfer");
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
            "PreparedExec::prepare_path_for(",
            "PreparedExec::prepare(",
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
            "Box::new(job {",
            "job = io.jobs.insert(native_job)",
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
            "dup2(",
            "closefrom(",
            "exec_in_child()",
            "_exit(1)",
        ],
    );
}
