//! What the two list callbacks join, and how they end when a growth is refused.
//!
//! `pane_start_command_list` and `config_files` used to grow a C scratch buffer
//! per item. The joined bytes, the separators and the trailing-comma rule are
//! the user-visible contract of the fixed C baseline, so they are compared as
//! raw bytes here, including arguments and file names no UTF-8 reader would
//! accept.
//!
//! A refused growth ends the process, so those cases re-run this binary as a
//! child under the shared [`crate::platform::alloc_failure_harness`]: it refuses
//! exactly the size C's `xrealloc` asked for at that step, and the child's log
//! shows whether the process still ended under C's own diagnostic.

use std::ffi::{CStr, CString};
use std::mem::MaybeUninit;

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

const CHILD_ENV: &str = "SOMA_FORMAT_SCRATCH_ALLOC_FAILURE_CHILD";
const LOG_PREFIX: &str = "tmux-format-scratch-allocation-";
const PROCEEDED: &str = "proceeded";

/// A single config file name. Its growth asks for a size no other allocation
/// harness in this crate uses, so nothing else can match by accident.
const CONFIG_NAME_LEN: usize = 7349;
/// What C asked for at that step: the name, its comma and the terminator.
const CONFIG_FAIL_SIZE: usize = CONFIG_NAME_LEN + 2;

/// The second pane argument, quoted into `ARGUMENT_LEN + 2` bytes.
const ARGUMENT_LEN: usize = 7350;
/// What C asked for at that step: `'a'`, the separating space, the quoted
/// argument and the terminator.
const ARGUMENT_FAIL_SIZE: usize = 3 + 1 + (ARGUMENT_LEN + 2) + 1;

// -- the joined bytes ------------------------------------------------------

#[test]
fn a_pane_without_a_start_command_has_no_value() {
    unsafe {
        let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0);
        let value = format_cb_start_command_list(ft);
        format_free(ft);
        assert!(value.is_none(), "a tree without a pane produced a value");
    }
}

/// C returned an empty string rather than nothing, so the key stays present.
#[test]
fn a_pane_with_no_arguments_joins_to_an_empty_value() {
    assert_eq!(start_command_list(&[]), Some(Vec::new()));
}

#[test]
fn arguments_are_quoted_and_separated_by_one_space() {
    assert_eq!(start_command_list(&[b"a"]), Some(b"'a'".to_vec()));
    assert_eq!(
        start_command_list(&[b"a", b"b c", b""]),
        Some(b"'a' 'b c' ''".to_vec()),
    );
}

/// The quoting rules are C's and unchanged: an apostrophe closes the quoting,
/// escapes itself and reopens it, and every other byte is copied as it is.
#[test]
fn arguments_keep_their_raw_bytes_inside_the_quoting() {
    assert_eq!(start_command_list(&[b"it's"]), Some(br"'it'\''s'".to_vec()));
    assert_eq!(start_command_list(&[br"a\b"]), Some(br"'a\b'".to_vec()));
    assert_eq!(
        start_command_list(&[b"one\ntwo", b"\xff\xfe"]),
        Some(b"'one\ntwo' '\xff\xfe'".to_vec()),
    );
}

#[test]
fn no_config_file_joins_to_an_empty_value() {
    if !isolated_config_case("format::scratch_tests::no_config_file_joins_to_an_empty_value") {
        return;
    }
    assert_eq!(config_files(&[]), Some(Vec::new()));
}

#[test]
fn config_files_are_separated_by_a_comma_without_a_trailing_one() {
    if !isolated_config_case(
        "format::scratch_tests::config_files_are_separated_by_a_comma_without_a_trailing_one",
    ) {
        return;
    }
    assert_eq!(
        config_files(&[b"/etc/tmux.conf"]),
        Some(b"/etc/tmux.conf".to_vec()),
    );
    assert_eq!(
        config_files(&[b"/etc/tmux.conf", b"/home/.tmux.conf"]),
        Some(b"/etc/tmux.conf,/home/.tmux.conf".to_vec()),
    );
}

/// A name may be empty, hold a comma of its own or not be UTF-8 at all. C only
/// joined bytes, so none of that is normalised away and the comma stays
/// ambiguous.
#[test]
fn config_file_names_keep_their_raw_bytes() {
    if !isolated_config_case("format::scratch_tests::config_file_names_keep_their_raw_bytes") {
        return;
    }
    assert_eq!(config_files(&[b""]), Some(Vec::new()));
    assert_eq!(config_files(&[b"", b"/a"]), Some(b",/a".to_vec()));
    assert_eq!(config_files(&[b"/a,b", b"/c"]), Some(b"/a,b,/c".to_vec()));
    assert_eq!(
        config_files(&[b"/etc/\xff\xfe.conf"]),
        Some(b"/etc/\xff\xfe.conf".to_vec()),
    );
}

// -- a refused growth ------------------------------------------------------

#[test]
fn a_refused_config_file_growth_exits_like_fatal() {
    prove_fatal(
        "format-scratch-config-files",
        "format::scratch_tests::config_files_allocation_child",
        CONFIG_FAIL_SIZE,
    );
}

#[test]
fn a_refused_config_file_final_conversion_exits_like_fatal() {
    prove_fatal(
        "format-scratch-config-final",
        "format::scratch_tests::config_files_allocation_child",
        CONFIG_NAME_LEN + 1,
    );
}

/// The separator is part of the size C asked for, so failing the second
/// argument's growth also pins that accounting.
#[test]
fn a_refused_argument_growth_exits_like_fatal() {
    prove_fatal(
        "format-scratch-start-command-list",
        "format::scratch_tests::start_command_list_allocation_child",
        ARGUMENT_FAIL_SIZE,
    );
}

#[test]
fn joining_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("format-scratch-proceeds");

    let output = run_child(
        &run_root,
        CHILD_ENV,
        "format::scratch_tests::config_files_allocation_child",
        CONFIG_FAIL_SIZE,
        None,
    );
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "proceeds child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "proceeds child never finished joining",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean format scratch directory");
}

fn prove_fatal(case: &str, child_test: &str, fail_size: usize) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "{case} refused growth did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
    );
    assert_timestamped_fatal(
        &log,
        &format!("fatal: Cannot allocate memory: xreallocarray: allocating {fail_size} bytes"),
    );
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{case} finished joining after a refused growth",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean format scratch directory");
}

#[test]
fn config_files_allocation_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();

    let name = vec![b'x'; CONFIG_NAME_LEN];
    let value = config_files_armed(&[&name]);
    assert_eq!(
        value.as_deref().map(CStr::to_bytes),
        Some(name.as_slice()),
        "the child joined something other than its one file name",
    );

    mark_proceeded();
}

#[test]
fn start_command_list_allocation_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();

    let argument = vec![b'x'; ARGUMENT_LEN];
    let value = start_command_list_armed(&[b"a", &argument]);
    assert!(
        value.is_some(),
        "the child joined no value for two arguments",
    );

    mark_proceeded();
}

// -- fixtures --------------------------------------------------------------

// Other modules walk the builtin table without acquiring a fixture lock. Run
// config-list fixtures alone so those readers cannot see temporary pointers.
fn isolated_config_case(test: &str) -> bool {
    if std::env::var_os(CHILD_ENV).is_some() {
        return true;
    }
    let run_root = new_run_root(test.rsplit("::").next().expect("named test"));
    let output = run_child(&run_root, CHILD_ENV, test, 0, None);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed;"),
        "isolated config case {test} failed: {}\nstdout:\n{stdout}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
    );
    std::fs::remove_dir_all(run_root).expect("failed to clean config fixture directory");
    false
}

fn config_files(names: &[&[u8]]) -> Option<Vec<u8>> {
    joined_bytes(read_config_files(names, false))
}

fn config_files_armed(names: &[&[u8]]) -> Option<CString> {
    read_config_files(names, true)
}

/// Publishes `names` as the config file list for one read of the callback, then
/// puts the list back.
fn read_config_files(names: &[&[u8]], arm: bool) -> Option<CString> {
    assert!(
        std::env::var_os(CHILD_ENV).is_some(),
        "config fixture requires an isolated child",
    );

    let owned: Vec<CString> = names.iter().map(|name| c_string(name)).collect();
    let mut table: Vec<*mut ::core::ffi::c_char> =
        owned.iter().map(|name| name.as_ptr().cast_mut()).collect();

    unsafe {
        cfg_files = table.as_mut_ptr();
        cfg_nfiles = table.len() as u_int;
        let value = with_tree(|ft| {
            // Armed as late as possible, so only the callback's own growth can
            // match the refused size.
            if arm {
                arm_interposer();
            }
            format_cb_config_files(ft)
        });
        cfg_files = ::core::ptr::null_mut();
        cfg_nfiles = 0;
        value
    }
}

fn start_command_list(arguments: &[&[u8]]) -> Option<Vec<u8>> {
    joined_bytes(read_start_command_list(arguments, false))
}

fn start_command_list_armed(arguments: &[&[u8]]) -> Option<CString> {
    read_start_command_list(arguments, true)
}

fn read_start_command_list(arguments: &[&[u8]], arm: bool) -> Option<CString> {
    let owned: Vec<CString> = arguments
        .iter()
        .map(|argument| c_string(argument))
        .collect();
    let mut argv: Vec<*mut ::core::ffi::c_char> = owned
        .iter()
        .map(|argument| argument.as_ptr().cast_mut())
        .collect();

    // Only the two fields the callback reads are written. Dropping the
    // MaybeUninit allocation releases storage without dropping a partial pane.
    let mut storage = Box::new(MaybeUninit::<window_pane>::uninit());
    let wp = storage.as_mut_ptr().cast::<window_pane>();
    unsafe {
        ::core::ptr::write(&raw mut (*wp).argc, argv.len() as ::core::ffi::c_int);
        ::core::ptr::write(&raw mut (*wp).argv, argv.as_mut_ptr());
        let value = with_tree(|ft| {
            (*ft).wp = wp;
            // Armed as late as possible, so only the callback's own growth can
            // match the refused size.
            if arm {
                arm_interposer();
            }
            format_cb_start_command_list(ft)
        });
        value
    }
}

/// One tree for one callback read. The tree has no client, item or jobs: these
/// two callbacks read nothing else from it.
unsafe fn with_tree(read: impl FnOnce(*mut format_tree) -> Option<CString>) -> Option<CString> {
    let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0);
    let value = read(ft);
    format_free(ft);
    value
}

fn joined_bytes(value: Option<CString>) -> Option<Vec<u8>> {
    value.map(|value| value.into_bytes())
}

fn c_string(bytes: &[u8]) -> CString {
    CString::new(bytes).expect("test names and arguments carry no NUL")
}

fn open_child_log() {
    unsafe {
        log_add_level();
        log_open(c"format-scratch-allocation".as_ptr());
    }
}

fn mark_proceeded() {
    std::fs::write(PROCEEDED, b"1").expect("failed to record format scratch progress");
}
