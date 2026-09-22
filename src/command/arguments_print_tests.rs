//! The exact bytes a set of arguments prints as.
//!
//! `args_print` is the half of the command round trip that the parser has to be
//! able to read back, so every case here pins the serialization rather than a
//! shape: flag grouping and repeats, the `--` that closes an optional value,
//! the separators between argument values, and the escaping each value keeps.
//!
//! Cases build a real `struct args` through the public entry points, because
//! what is printed depends on the tree order and on the value list the parser
//! would have produced.
//!
//! The flag trees use unsynchronized process-wide maps keyed by each `args`
//! address. Distinct keys separate the trees logically, but concurrent access
//! would still race on those maps. Every case that builds arguments takes
//! [`ARGS_TREE_LOCK`] to prevent that data race.
//!
//! Allocation failure ends the process, so it goes through the shared
//! [`crate::platform::alloc_failure_harness`] instead of being observed here.

use std::ffi::{CStr, CString};
use std::sync::{Mutex, MutexGuard};

use crate::app::log::{log_add_level, log_open};
use crate::command::cmd::{cmd_list_new, cmd_list_print};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

static ARGS_TREE_LOCK: Mutex<()> = Mutex::new(());

/// Exclusive use of the flag tree. A poisoned lock would only hide the failure
/// that poisoned it, so the guard is taken either way.
fn owned_args_tree() -> MutexGuard<'static, ()> {
    ARGS_TREE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The printed arguments, as the bytes a caller reads through the returned C
/// string. The result is released here, on the caller's side of the contract.
unsafe fn printed(args: *mut args) -> Vec<u8> {
    let result = args_print(args);
    let bytes = CStr::from_ptr(result).to_bytes().to_vec();
    free(result as *mut ::core::ffi::c_void);
    bytes
}

/// One string value, owned by whoever it is handed to.
unsafe fn string_value(text: &CStr) -> *mut args_value {
    let value = xcalloc(1 as size_t, ::core::mem::size_of::<args_value>()) as *mut args_value;
    (*value).r#type = args_type::ARGS_STRING;
    (*value).c2rust_unnamed.string = xstrdup(text.as_ptr());
    value
}

/// Fills the argument vector, the part that follows the flags.
unsafe fn set_vector(args: *mut args, items: &[&CStr]) {
    let mut argv: Vec<*mut ::core::ffi::c_char> = items
        .iter()
        .map(|item| item.as_ptr() as *mut ::core::ffi::c_char)
        .collect();
    (*args).values = args_from_vector(argv.len() as ::core::ffi::c_int, argv.as_mut_ptr());
    (*args).count = argv.len() as u_int;
}

/// The bytes a single argument prints as, which is the whole message when
/// there are no flags. The caller holds [`ARGS_TREE_LOCK`].
fn printed_argument(text: &CStr) -> Vec<u8> {
    unsafe {
        let args = args_create();
        set_vector(args, &[text]);
        let bytes = printed(args);
        args_free(args);
        bytes
    }
}

#[test]
fn no_arguments_print_as_nothing() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        assert_eq!(printed(args), b"");
        args_free(args);
    }
}

/// Flags without values share one `-` group, and a flag given more than once
/// is printed that many times so `-vvv` survives the round trip.
#[test]
fn valueless_flags_share_one_group_and_keep_their_repeats() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        args_set(args, b'a', ::core::ptr::null_mut::<args_value>(), 0);
        args_set(args, b'v', ::core::ptr::null_mut::<args_value>(), 0);
        args_set(args, b'v', ::core::ptr::null_mut::<args_value>(), 0);
        args_set(args, b'v', ::core::ptr::null_mut::<args_value>(), 0);

        assert_eq!(printed(args), b"-avvv");

        args_free(args);
    }
}

/// A flag is repeated in front of each of its values, which is the only form
/// the parser reads back as the same list.
#[test]
fn a_flag_with_several_values_is_repeated_before_each() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        args_set(args, b't', string_value(c"first"), 0);
        args_set(args, b't', string_value(c"second"), 0);

        assert_eq!(printed(args), b"-t first -t second");

        args_free(args);
    }
}

/// The valueless group comes first whatever the flag letters are, so a flag
/// with a value never lands inside it.
#[test]
fn valued_flags_follow_the_valueless_group() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        // 'a' sorts before 't' and 'z' after it, so neither order is incidental.
        args_set(args, b'z', ::core::ptr::null_mut::<args_value>(), 0);
        args_set(args, b'a', ::core::ptr::null_mut::<args_value>(), 0);
        args_set(args, b't', string_value(c"target"), 0);

        assert_eq!(printed(args), b"-az -t target");

        args_free(args);
    }
}

/// A flag whose value is optional prints bare, and an argument after it would
/// otherwise be read as that value, so `--` closes it.
#[test]
fn a_trailing_optional_value_flag_is_closed_with_a_separator() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        args_set(
            args,
            b'p',
            ::core::ptr::null_mut::<args_value>(),
            ARGS_ENTRY_OPTIONAL_VALUE,
        );
        set_vector(args, &[c"argument"]);

        assert_eq!(printed(args), b"-p -- argument");

        args_free(args);
    }
}

/// `--` follows the last entry printed, not the last optional one, so a valued
/// flag after it leaves nothing open to close.
#[test]
fn a_valued_flag_after_the_optional_one_needs_no_separator() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        args_set(
            args,
            b'p',
            ::core::ptr::null_mut::<args_value>(),
            ARGS_ENTRY_OPTIONAL_VALUE,
        );
        args_set(args, b't', string_value(c"target"), 0);
        set_vector(args, &[c"argument"]);

        assert_eq!(printed(args), b"-p -t target argument");

        args_free(args);
    }
}

/// A value of no type contributes nothing but is still separated from its
/// neighbours, which leaves the run of spaces the C string had.
#[test]
fn a_value_without_a_type_prints_only_its_separator() {
    let _tree = owned_args_tree();
    unsafe {
        let args = args_create();
        set_vector(args, &[c"before", c"ignored", c"after"]);
        let middle = (*args).values.offset(1);
        args_free_value(middle);
        (*middle).r#type = args_type::ARGS_NONE;

        assert_eq!(printed(args), b"before  after");

        args_free(args);
    }
}

/// A nested command list prints as the braced form the parser accepts, around
/// exactly the bytes `cmd_list_print` produced for it.
#[test]
fn a_command_list_value_prints_inside_braces() {
    let _tree = owned_args_tree();
    unsafe {
        // An empty list is the one whose inner text needs no parser to produce,
        // which leaves the braces and their separators as the whole message.
        let cmdlist = cmd_list_new();
        let value = xcalloc(1 as size_t, ::core::mem::size_of::<args_value>()) as *mut args_value;
        (*value).r#type = args_type::ARGS_COMMANDS;
        (*value).c2rust_unnamed.cmdlist = cmdlist;

        let args = args_create();
        (*args).values = value;
        (*args).count = 1 as u_int;

        let inner = cmd_list_print(cmdlist, 0 as ::core::ffi::c_int);
        let mut expected = b"{ ".to_vec();
        expected.extend_from_slice(CStr::from_ptr(inner).to_bytes());
        expected.extend_from_slice(b" }");
        free(inner as *mut ::core::ffi::c_void);

        assert_eq!(expected, b"{  }");
        assert_eq!(printed(args), expected);

        args_free(args);
    }
}

/// Each escaping rule is `args_escape`'s; these cases pin which of them the
/// values a real command carries actually meet on the way through
/// `args_print`.
#[test]
fn arguments_keep_the_escaping_the_parser_reads_back() {
    let _tree = owned_args_tree();

    // An empty argument would vanish without quotes.
    assert_eq!(printed_argument(c""), b"''");
    // A lone `~` would be a home directory to the parser.
    assert_eq!(printed_argument(c"~"), b"\\~");
    // A space forces quoting, and double quotes are tried first.
    assert_eq!(printed_argument(c"echo hi"), b"\"echo hi\"");
    // `%` and `#` are in the double-quoted set too, so a pane target and a
    // status format are quoted even though neither holds a space.
    assert_eq!(printed_argument(c"%1"), b"\"%1\"");
    assert_eq!(printed_argument(c"#[fg=red]#S"), b"\"#[fg=red]#S\"");
    // Only an argument that holds a `"` and none of the double-quoted set
    // falls through to single quotes.
    assert_eq!(printed_argument(c"say\"hi\""), b"'say\"hi\"'");
    // A `"` together with a space is double quoted after all, with the inner
    // quotes escaped.
    assert_eq!(printed_argument(c"say \"hi\""), b"\"say \\\"hi\\\"\"");
    // A plain word needs nothing, including one that looks like a flag: the
    // parser stops reading flags at the first argument anyway.
    assert_eq!(printed_argument(c"plain"), b"plain");
    assert_eq!(printed_argument(c"-x"), b"-x");
}

/// The message is bytes, not text: whatever `args_escape` produces is appended
/// unchanged, with no UTF-8 round trip in between.
#[test]
fn an_argument_is_appended_as_the_bytes_it_escapes_to() {
    let _tree = owned_args_tree();
    let raw = CString::new(*b"caf\xe9 au lait").expect("no NUL in the raw argument");

    let escaped = unsafe {
        let escaped = args_escape(raw.as_ptr());
        let bytes = CStr::from_ptr(escaped).to_bytes().to_vec();
        free(escaped as *mut ::core::ffi::c_void);
        bytes
    };

    assert_eq!(printed_argument(&raw), escaped);
}

/// Length of the single argument the child prints. It is odd and unusual so no
/// unrelated allocation in the child matches the message reservation, and it is
/// plain text so its escape has the same length and the message buffer's first
/// reservation is exactly this many bytes.
const MESSAGE_SIZE: usize = 6151;

const CHILD_ENV: &str = "SOMA_ARGS_PRINT_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "command::arguments::arguments_print_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-args-print-allocation-";
const PROCEEDED: &str = "proceeded";

/// A refused message allocation ends the process the way `xvasprintf` did when
/// it grew this string, rather than returning a half-printed argument list or
/// aborting in the allocator.
#[test]
fn message_allocation_failure_exits_like_fatal() {
    let run_root = new_run_root("args-print");
    let preload = compile_interposer(&run_root);

    let output = run_child(
        &run_root,
        CHILD_ENV,
        CHILD_TEST,
        MESSAGE_SIZE,
        Some(&preload),
    );
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "aborted in the allocator instead of exiting like fatal:\n{stderr}",
    );
    // `xvasprintf` is what the fixed C tmux reported for this same failure.
    assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "a half-printed argument list was still returned",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean args-print allocation failure directory");
}

/// Negative control: the same child and the same argument with only the refused
/// reservation removed, so the fatal above is attributable to the injected
/// failure rather than to the payload or the harness.
#[test]
fn printing_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("args-print-control");

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "control child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "control child never printed its argument",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean args-print allocation control directory");
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let _tree = owned_args_tree();
    // `fatal` reports to the log file rather than to a standard stream.
    unsafe {
        log_add_level();
        log_open(c"args-print-allocation".as_ptr());
    }

    // The whole fixture is built before arming, so only the message buffer's
    // own reservation can match the refused size.
    let text = CString::new(vec![b'x'; MESSAGE_SIZE]).expect("no NUL in the argument");
    let args = unsafe {
        let args = args_create();
        set_vector(args, &[&text]);
        args
    };

    arm_interposer();
    let message = unsafe { printed(args) };

    assert_eq!(message, text.as_bytes(), "the argument did not print whole");
    unsafe { args_free(args) };
    std::fs::write(PROCEEDED, b"1").expect("failed to record args-print progress");
}
