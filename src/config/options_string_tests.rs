//! Rendering options as text, against real `options` objects.
//!
//! [`super::options_to_string`] and [`super::options_default_to_string`] now
//! hand out an owned value, so these cases cover what the text itself has to
//! keep: every scalar type, the signed range C printed with `%lld`, the numeric
//! and named spellings of a flag, array joining and the empty value a missing or
//! unusable key renders as, raw non-UTF-8 bytes, and the command boundary where
//! a C printer still produces the text.
//!
//! The allocation cases at the end prove the owned value keeps C's policy: a
//! refused reservation ends the process under the diagnostic of the branch that
//! asked for it, and nothing partial is returned.

use std::ffi::{CStr, CString};

use crate::app::log::{log_add_level, log_open};
use crate::app::server::server_message_tests::global_options_guard;
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

const CHILD_ENV: &str = "SOMA_OPTIONS_STRING_ALLOC_CHILD";
const CHILD_TEST: &str = "config::options::options_string_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-options-string-";
const PROCEEDED: &str = "proceeded";

/// The value the copy path is armed against: long enough that its reservation
/// is not a size the fixture or the log also asks for.
const COPY_VALUE_LEN: usize = 4099;

/// A table entry of one type, owned by the test rather than the options table.
fn table_entry(name: &'static CStr, r#type: options_table_type) -> options_table_entry {
    let mut table: options_table_entry = unsafe { ::core::mem::zeroed() };
    table.name = name.as_ptr();
    table.r#type = r#type;
    table
}

/// One entry holding `number`, rendered both ways C could ask for it.
fn number_entry_text(
    r#type: options_table_type,
    number: ::core::ffi::c_longlong,
) -> (CString, CString) {
    let _guard = global_options_guard();
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        let table = table_entry(c"test-number", r#type);
        let o = options_empty(oo, &raw const table);
        (*o).value.number = number;
        let plain = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
        let numeric = options_to_string(o, ::core::ptr::null(), 1 as ::core::ffi::c_int);
        options_free(oo);
        (plain, numeric)
    }
}

/// One string entry holding `value`, rendered as text.
fn string_entry_text(value: &[u8]) -> CString {
    let _guard = global_options_guard();
    let stored = CString::new(value).expect("stored value has no interior NUL");
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        let table = table_entry(c"test-string", options_table_type::OPTIONS_TABLE_STRING);
        let o = options_empty(oo, &raw const table);
        (*o).value.string = xstrdup(stored.as_ptr());
        let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
        options_free(oo);
        text
    }
}

/// A string array holding `elements` in the given key order, plus whatever the
/// body asks it for.
fn with_string_array(elements: &[(&CStr, &CStr)], body: impl FnOnce(*mut options_entry)) {
    let _guard = global_options_guard();
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        let mut table = table_entry(c"test-array", options_table_type::OPTIONS_TABLE_STRING);
        table.flags = OPTIONS_TABLE_IS_ARRAY;
        let o = options_empty(oo, &raw const table);
        for (key, value) in elements {
            let rc = options_array_set(
                o,
                key.as_ptr(),
                value.as_ptr(),
                0 as ::core::ffi::c_int,
                ::core::ptr::null_mut(),
            );
            assert_eq!(rc, 0, "options_array_set {} failed", key.to_string_lossy());
        }
        body(o);
        options_free(oo);
    }
}

#[test]
fn scalar_types_render_the_way_c_printed_them() {
    assert_eq!(string_entry_text(b"hello").as_bytes(), b"hello");
    assert_eq!(string_entry_text(b"").as_bytes(), b"");

    let (plain, numeric) = number_entry_text(options_table_type::OPTIONS_TABLE_NUMBER, 42);
    assert_eq!(plain.as_bytes(), b"42");
    assert_eq!(
        numeric.as_bytes(),
        b"42",
        "a number ignores the numeric request"
    );

    let (colour, _) = number_entry_text(options_table_type::OPTIONS_TABLE_COLOUR, 1);
    assert_eq!(colour.as_bytes(), b"red");
}

#[test]
fn numbers_keep_the_whole_signed_range() {
    for number in [
        ::core::ffi::c_longlong::MIN,
        -1,
        0,
        ::core::ffi::c_longlong::MAX,
    ] {
        let (plain, _) = number_entry_text(options_table_type::OPTIONS_TABLE_NUMBER, number);
        assert_eq!(
            plain.as_bytes(),
            number.to_string().as_bytes(),
            "number {number} did not survive"
        );
    }
}

/// A flag is `on`/`off` by name and the stored number when the caller asks for
/// it numerically, which is what the format tree reads.
#[test]
fn flags_keep_both_spellings() {
    let (off, off_numeric) = number_entry_text(options_table_type::OPTIONS_TABLE_FLAG, 0);
    assert_eq!(off.as_bytes(), b"off");
    assert_eq!(off_numeric.as_bytes(), b"0");

    let (on, on_numeric) = number_entry_text(options_table_type::OPTIONS_TABLE_FLAG, 1);
    assert_eq!(on.as_bytes(), b"on");
    assert_eq!(on_numeric.as_bytes(), b"1");
}

#[test]
fn choices_and_keys_render_their_names() {
    let _guard = global_options_guard();
    unsafe {
        let mut choices: [*const ::core::ffi::c_char; 3] =
            [c"first".as_ptr(), c"second".as_ptr(), ::core::ptr::null()];
        let oo = options_create(::core::ptr::null_mut());
        let mut table = table_entry(c"test-choice", options_table_type::OPTIONS_TABLE_CHOICE);
        table.choices = choices.as_mut_ptr();
        let o = options_empty(oo, &raw const table);
        (*o).value.number = 1;
        let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
        assert_eq!(text.as_bytes(), b"second");
        options_free(oo);

        let oo = options_create(::core::ptr::null_mut());
        let table = table_entry(c"test-key", options_table_type::OPTIONS_TABLE_KEY);
        let o = options_empty(oo, &raw const table);
        (*o).value.number = 'a' as ::core::ffi::c_longlong;
        let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
        assert_eq!(
            text.as_bytes(),
            CStr::from_ptr(key_string_lookup_key('a' as key_code, 0)).to_bytes(),
            "a key renders through the same lookup C used"
        );
        options_free(oo);
    }
}

/// Raw bytes survive: an option value is not required to be UTF-8, and the
/// owned value ends where the stored C string ended.
#[test]
fn non_utf8_values_are_kept_byte_for_byte() {
    let raw: &[u8] = &[0xff, 0xfe, b'x', 0x80];
    assert_eq!(string_entry_text(raw).as_bytes(), raw);
}

#[test]
fn defaults_render_every_type() {
    let _guard = global_options_guard();
    unsafe {
        let mut string = table_entry(c"d-string", options_table_type::OPTIONS_TABLE_STRING);
        string.default_str = c"a default".as_ptr();
        assert_eq!(
            options_default_to_string(&raw const string).as_bytes(),
            b"a default"
        );

        // A command default is its configured text, not a parsed list.
        let mut command = table_entry(c"d-command", options_table_type::OPTIONS_TABLE_COMMAND);
        command.default_str = c"display-message hi".as_ptr();
        assert_eq!(
            options_default_to_string(&raw const command).as_bytes(),
            b"display-message hi"
        );

        let mut number = table_entry(c"d-number", options_table_type::OPTIONS_TABLE_NUMBER);
        number.default_num = ::core::ffi::c_longlong::MIN;
        assert_eq!(
            options_default_to_string(&raw const number).as_bytes(),
            ::core::ffi::c_longlong::MIN.to_string().as_bytes()
        );

        let mut flag = table_entry(c"d-flag", options_table_type::OPTIONS_TABLE_FLAG);
        flag.default_num = 1;
        assert_eq!(options_default_to_string(&raw const flag).as_bytes(), b"on");
        flag.default_num = 0;
        assert_eq!(
            options_default_to_string(&raw const flag).as_bytes(),
            b"off"
        );

        let mut colour = table_entry(c"d-colour", options_table_type::OPTIONS_TABLE_COLOUR);
        colour.default_num = 1;
        assert_eq!(
            options_default_to_string(&raw const colour).as_bytes(),
            b"red"
        );

        let mut choices: [*const ::core::ffi::c_char; 3] =
            [c"first".as_ptr(), c"second".as_ptr(), ::core::ptr::null()];
        let mut choice = table_entry(c"d-choice", options_table_type::OPTIONS_TABLE_CHOICE);
        choice.choices = choices.as_mut_ptr();
        choice.default_num = 0;
        assert_eq!(
            options_default_to_string(&raw const choice).as_bytes(),
            b"first"
        );

        let mut key = table_entry(c"d-key", options_table_type::OPTIONS_TABLE_KEY);
        key.default_num = 'a' as ::core::ffi::c_longlong;
        assert_eq!(
            options_default_to_string(&raw const key).as_bytes(),
            CStr::from_ptr(key_string_lookup_key('a' as key_code, 0)).to_bytes()
        );
    }
}

/// A command option's text still comes from the C printer, which is copied at
/// that boundary rather than handed on.
#[test]
fn command_options_print_through_the_c_printer() {
    let _guard = global_options_guard();
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        let mut table = table_entry(c"test-command", options_table_type::OPTIONS_TABLE_COMMAND);
        table.default_str = c"display-message hi".as_ptr();
        let o = options_default(oo, &raw const table);
        assert!(!o.is_null(), "options_default must yield a command entry");

        let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
        let printed = cmd_list_print((*o).value.cmdlist, 0 as ::core::ffi::c_int);
        assert_eq!(
            text.as_bytes(),
            CStr::from_ptr(printed).to_bytes(),
            "the owned value must be the printer's text"
        );
        free(printed as *mut ::core::ffi::c_void);
        options_free(oo);
    }
}

#[test]
fn arrays_join_elements_with_one_space_in_key_order() {
    with_string_array(
        &[(c"0", c"zero"), (c"2", c"two"), (c"1", c"one")],
        |o| unsafe {
            let joined = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
            assert_eq!(joined.as_bytes(), b"zero one two");
        },
    );
}

/// An element that renders as nothing still takes its place in the join, so the
/// separators keep counting the elements.
#[test]
fn empty_elements_keep_their_place_in_the_join() {
    with_string_array(&[(c"0", c""), (c"1", c"one"), (c"2", c"")], |o| unsafe {
        let joined = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
        assert_eq!(joined.as_bytes(), b" one ");
    });
}

#[test]
fn empty_array_and_unusable_keys_render_as_the_empty_value() {
    with_string_array(&[], |o| unsafe {
        assert_eq!(
            options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int).as_bytes(),
            b"",
            "an array with no elements has no text"
        );
        assert_eq!(
            options_to_string(o, c"0".as_ptr(), 0 as ::core::ffi::c_int).as_bytes(),
            b"",
            "a missing key has no text"
        );
        assert_eq!(
            options_to_string(o, c"".as_ptr(), 0 as ::core::ffi::c_int).as_bytes(),
            b"",
            "an unusable key has no text"
        );
    });

    with_string_array(&[(c"0", c"zero")], |o| unsafe {
        assert_eq!(
            options_to_string(o, c"0".as_ptr(), 0 as ::core::ffi::c_int).as_bytes(),
            b"zero",
            "a present key still renders its element"
        );
    });
}

/// The reservation the armed case refuses, taken from the same allocator the
/// writer uses rather than from the requested length.
fn reservation_size(bytes: usize) -> usize {
    let mut probe = Vec::<u8>::new();
    probe.try_reserve(bytes).expect("probe reserve");
    probe.capacity()
}

fn terminated_reservation_size(bytes: usize) -> usize {
    let mut probe = Vec::<u8>::new();
    probe.try_reserve_exact(bytes + 1).expect("probe reserve");
    probe.capacity()
}

#[test]
fn copy_allocation_failure_exits_like_xstrdup() {
    // The copied branches are the ones C reached through `xstrdup`.
    prove_fatal(
        "options-string-copy",
        reservation_size(COPY_VALUE_LEN),
        "fatal: Cannot allocate memory: xstrdup",
    );
}

#[test]
fn number_allocation_failure_exits_like_xvasprintf() {
    // The formatted branches are the ones C reached through `xasprintf`.
    prove_fatal(
        "options-string-number",
        reservation_size(::core::ffi::c_longlong::MIN.to_string().len()),
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

#[test]
fn array_join_allocation_failure_exits_like_xvasprintf() {
    prove_fatal(
        "options-string-array",
        terminated_reservation_size(ARRAY_JOIN_LEN),
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// Negative control: the same child and the same payloads with only the refused
/// reservation removed, so the fatal exits above are attributable to the
/// injected failure rather than to the fixture.
#[test]
fn rendering_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("options-string-control");

    let output = run_child(
        &run_root,
        CHILD_ENV,
        CHILD_TEST,
        reservation_size(COPY_VALUE_LEN),
        None,
    );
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
        "control child never rendered the options",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean options-string allocation directory");
}

fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
    );
    assert_timestamped_fatal(&log, expected_fatal);
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{case} proceeded after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean options-string allocation directory");
}

/// Elements chosen so the joined length is distinctive, and so the join's own
/// buffer is the reservation the array case refuses.
const ARRAY_ELEMENT: &CStr = c"0123456789012345678901234567890123456789012345678901234567890123";
const ARRAY_JOIN_LEN: usize = 64 * 3 + 2;

/// Same real options for the injected failures and the control. Arm after the
/// log and the fixtures are in place so the one-shot refusal hits a rendering
/// reservation rather than setup.
#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"options-string".as_ptr());
    }
    // The payload itself is as long as the refused reservation, so it is built
    // before arming: only a rendering allocation may meet the injected failure.
    let payload = vec![b'v'; COPY_VALUE_LEN];
    arm_interposer();

    let copied = string_entry_text(&payload);
    assert_eq!(copied.as_bytes().len(), COPY_VALUE_LEN);

    let (number, _) = number_entry_text(
        options_table_type::OPTIONS_TABLE_NUMBER,
        ::core::ffi::c_longlong::MIN,
    );
    assert_eq!(
        number.as_bytes(),
        ::core::ffi::c_longlong::MIN.to_string().as_bytes()
    );

    with_string_array(
        &[
            (c"0", ARRAY_ELEMENT),
            (c"1", ARRAY_ELEMENT),
            (c"2", ARRAY_ELEMENT),
        ],
        |o| unsafe {
            let joined = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
            assert_eq!(joined.as_bytes().len(), ARRAY_JOIN_LEN);
        },
    );

    std::fs::write(PROCEEDED, b"1").expect("failed to record options-string progress");
}
