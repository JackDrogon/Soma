use std::fs;
use std::path::Path;

const SPAWN: &str = include_str!("../src/mux/spawn.rs");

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

fn assert_pane_import(source: &str) {
    let mut members = section(source, "use crate::process::pane::{", "};")
        .strip_prefix("use crate::process::pane::{")
        .expect("missing pane import prefix")
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>();
    members.sort_unstable();
    assert_eq!(members, ["PaneSpawnData", "pane_child_exec"]);
}

#[test]
fn pane_parent_prepares_exec_data_before_fork_without_changing_cwd_rules() {
    let pane = section(
        SPAWN,
        "pub unsafe extern \"C\" fn spawn_pane",
        "unsafe extern \"C\" fn spawn_editor_free",
    );

    assert_pane_import(SPAWN);
    assert_order(
        pane,
        &[
            "sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset)",
            "if (*sc).flags & SPAWN_EMPTY != 0",
            "PreparedEnvironment::prepare(",
            "PreparedShellArgv0::prepare(",
            "PreparedArgv::prepare(",
            "getcwd(",
            "if chdir((*new_wp).cwd)",
            "else if !home.is_null() && chdir(home)",
            "else if chdir(b\"/\\0\".as_ptr()",
            ".variant(",
            "fdforkpty(",
            "if (*new_wp).pid == -1",
            "sigprocmask(",
            "environ_free(child)",
            "if (*new_wp).pid != 0",
            "if !actual_cwd.is_null()",
            "chdir(&raw mut path",
            "home.is_null() || chdir(home)",
            "chdir(b\"/\\0\".as_ptr()",
            "pane_child_exec(&pane_spawn_data)",
        ],
    );
    assert_eq!(pane.matches("fdforkpty(").count(), 1);

    let preparation = section(
        pane,
        "        let prepared_environment = PreparedEnvironment::prepare(",
        "        (*new_wp).pid = fdforkpty(",
    );
    assert_order(
        preparation,
        &[
            "PreparedEnvironment::prepare(",
            ".ok()",
            "PreparedShellArgv0::prepare(",
            "ChildCString::failed((*new_wp).shell)",
            "PreparedArgv::prepare(",
            ".unwrap_or_else(ChildArgv::failed)",
            ".variant(pwd).ok()",
            ".unwrap_or_else(ChildEnvp::failed)",
            "PreparedExec::prepare_path_for(",
            "PreparedExec::prepare(",
            "let pane_spawn_data = PaneSpawnData",
        ],
    );
    assert!(
        !preparation.contains("libc_bindings::environ"),
        "pane parent preparation must not replace libc environ:\n{preparation}"
    );
}

#[test]
fn pane_post_fork_branch_is_only_the_private_trampoline() {
    let pane = section(
        SPAWN,
        "pub unsafe extern \"C\" fn spawn_pane",
        "unsafe extern \"C\" fn spawn_editor_free",
    );
    let fork_result = section(
        pane,
        "        if (*new_wp).pid != 0",
        "    (*new_wp).flags &= !PANE_EXITED",
    );
    let child = section(fork_result, "        } else {", "\n        }\n    }");

    assert!(child.contains("pane_child_exec(&pane_spawn_data)"));
    for forbidden in [
        "proc_clear_signals",
        "server_proc",
        "environ_set(",
        "environ_push(",
        "cmd_copy_argv(",
        "options_get_",
        "log_",
        "free(",
        "execvp(",
        "execl(",
        "tcgetattr(",
        "tcsetattr(",
        "closefrom(",
    ] {
        assert!(
            !child.contains(forbidden),
            "post-fork pane branch still contains forbidden work `{forbidden}`:\n{child}"
        );
    }
}

#[test]
fn pane_trampoline_is_pod_only_and_keeps_the_fixed_child_order() {
    let helper_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/process/pane.rs");
    let helper = fs::read_to_string(helper_path).expect("missing private pane spawn helper");
    let trampoline = section(&helper, "pub(crate) unsafe fn pane_child_exec", "\n}");

    assert!(helper.contains("#![deny(unused_must_use)]"));
    assert!(helper.contains("#[derive(Clone, Copy)]"));
    for forbidden in [
        "proc_clear_signals",
        "environ_set",
        "environ_push",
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
        "chdir(",
    ] {
        assert!(
            !trampoline.contains(forbidden),
            "pane child trampoline contains forbidden work `{forbidden}`:\n{trampoline}"
        );
    }
    assert_order(
        trampoline,
        &[
            "tcgetattr(",
            "now.c_cc = session_cc",
            "now.c_cc[VERASE as usize] = spawn.backspace",
            "now.c_iflag |= IUTF8",
            "tcsetattr(",
            "reset_dispositions()",
            "closefrom(",
            "restore_mask()",
            "exec_in_child()",
            "_exit(1)",
        ],
    );
}
