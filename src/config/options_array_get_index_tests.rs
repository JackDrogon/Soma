//! Numeric-index lookup for array options, against real `options` objects.
//!
//! [`super::options_array_get_index`] builds a `"%u"` key and then uses
//! [`super::options_array_get`], so these cases cover the index contract and
//! the array behaviour that path must not change: canonical decimal keys,
//! holes, missing items, and a non-array entry.

use core::ffi::c_char;
use std::ffi::{CStr, CString};

use crate::app::log::{log_add_level, log_open};
use crate::app::server::server_message_tests::{global_options_guard, try_global_options_guard};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};
use crate::platform::bytes::try_build_c_string;
use crate::platform::libc_bindings::snprintf;

use super::*;

const CHILD_ENV: &str = "SOMA_OPTIONS_ARRAY_GET_INDEX_ALLOC_CHILD";
const CHILD_TEST: &str = "config::options::options_array_get_index_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-options-array-get-index-";
const PROCEEDED: &str = "proceeded";
const MAX_INDEX: u_int = UINT_MAX;

fn with_string_array(body: impl FnOnce(*mut options_entry)) {
    let _guard = global_options_guard();
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        assert!(!oo.is_null(), "options_create must yield an object");
        let mut table: options_table_entry = ::core::mem::zeroed();
        table.name = c"test-array".as_ptr();
        table.r#type = options_table_type::OPTIONS_TABLE_STRING;
        table.flags = OPTIONS_TABLE_IS_ARRAY;
        let o = options_empty(oo, &raw const table);
        assert!(!o.is_null(), "options_empty must yield an array entry");
        body(o);
        options_free(oo);
    }
}

#[test]
fn array_fixtures_hold_the_canonical_global_options_guard() {
    with_string_array(|_| {
        assert!(
            try_global_options_guard().is_none(),
            "array fixture did not hold the shared global-options guard"
        );
    });
}

unsafe fn set_at(o: *mut options_entry, key: &CStr, value: &CStr) {
    let rc = options_array_set(
        o,
        key.as_ptr(),
        value.as_ptr(),
        0 as ::core::ffi::c_int,
        ::core::ptr::null_mut(),
    );
    assert_eq!(rc, 0, "options_array_set {} failed", key.to_string_lossy());
}

unsafe fn string_at(item: *mut options_array_item) -> &'static [u8] {
    assert!(!item.is_null(), "expected an array item");
    CStr::from_ptr(options_array_item_string(item)).to_bytes()
}

fn c_percent_u(index: u_int) -> Vec<u8> {
    let mut buf = [0 as c_char; 32];
    let written = unsafe { snprintf(buf.as_mut_ptr(), buf.len(), c"%u".as_ptr(), index) };
    assert!(
        written > 0 && (written as usize) < buf.len(),
        "C %u for {index} did not fit"
    );
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes().to_vec()
}

/// `u32` Display is the canonical `"%u"` key: digits only, no leading zeros.
#[test]
fn decimal_key_matches_c_percent_u_and_is_only_digits() {
    for index in [0 as u_int, 1, 10, MAX_INDEX] {
        let key = try_build_c_string(|writer| write!(writer, "{index}")).expect("key must fit");
        let expected = c_percent_u(index);
        assert_eq!(&key[..key.len() - 1], expected.as_slice(), "index {index}");
        assert_eq!(*key.last().expect("NUL terminator"), 0, "index {index}");
        assert!(
            expected.iter().all(|byte| byte.is_ascii_digit()),
            "index {index} key {expected:?} is not all digits"
        );
    }
}

#[test]
fn index_zero_and_max_return_the_stored_values() {
    with_string_array(|o| unsafe {
        set_at(o, c"0", c"zero");
        set_at(o, c"4294967295", c"max");

        assert_eq!(string_at(options_array_get_index(o, 0)), b"zero");
        assert_eq!(string_at(options_array_get_index(o, MAX_INDEX)), b"max");
    });
}

#[test]
fn missing_and_hole_return_null() {
    with_string_array(|o| unsafe {
        set_at(o, c"0", c"zero");
        set_at(o, c"2", c"two");

        assert!(
            options_array_get_index(o, 1).is_null(),
            "a hole must not invent an item"
        );
        assert!(
            options_array_get_index(o, 3).is_null(),
            "a missing index must not invent an item"
        );
        assert_eq!(string_at(options_array_get_index(o, 0)), b"zero");
        assert_eq!(string_at(options_array_get_index(o, 2)), b"two");
    });
}

#[test]
fn non_array_entry_returns_null() {
    let _guard = global_options_guard();
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        let mut table: options_table_entry = ::core::mem::zeroed();
        table.name = c"not-array".as_ptr();
        table.r#type = options_table_type::OPTIONS_TABLE_STRING;
        let o = options_empty(oo, &raw const table);
        assert!(
            options_array_get_index(o, 0).is_null(),
            "a non-array entry must not be read as an array"
        );
        options_free(oo);
    }
}

/// Numeric keys are stored under `"%u"`. An item set as `"00"` is the same
/// item [`options_array_get_index`] finds at 0, and the same pointer
/// [`options_array_get`] returns for the canonical key.
#[test]
fn numeric_keys_are_canonical_percent_u() {
    with_string_array(|o| unsafe {
        set_at(o, c"00", c"canonical-zero");
        set_at(o, c"0000000001", c"canonical-one");

        let zero = options_array_get_index(o, 0);
        let one = options_array_get_index(o, 1);
        assert_eq!(string_at(zero), b"canonical-zero");
        assert_eq!(string_at(one), b"canonical-one");

        let via_get_zero = options_array_get(o, c"0".as_ptr());
        let via_get_one = options_array_get(o, c"1".as_ptr());
        assert_eq!(zero, via_get_zero, "index 0 must be the canonical item");
        assert_eq!(one, via_get_one, "index 1 must be the canonical item");

        for index in [0 as u_int, 1, MAX_INDEX] {
            let key = CString::new(c_percent_u(index)).expect("%u key is digits");
            let via_get = options_array_get(o, key.as_ptr());
            let via_index = options_array_get_index(o, index);
            assert_eq!(via_get, via_index, "index {index} diverged from %u get");
        }
    });
}

#[test]
fn parent_pointer_is_untouched() {
    let _guard = global_options_guard();
    unsafe {
        let parent = options_create(::core::ptr::null_mut());
        let oo = options_create(parent);
        let mut table: options_table_entry = ::core::mem::zeroed();
        table.name = c"test-array".as_ptr();
        table.r#type = options_table_type::OPTIONS_TABLE_STRING;
        table.flags = OPTIONS_TABLE_IS_ARRAY;
        let o = options_empty(oo, &raw const table);
        set_at(o, c"0", c"child");

        assert_eq!((*oo).parent, parent);
        assert_eq!(string_at(options_array_get_index(o, 0)), b"child");
        assert_eq!((*oo).parent, parent, "lookup must not rewrite parent");
        assert!((*o).owner == oo, "lookup must not rewrite array owner");

        options_free(oo);
        options_free(parent);
    }
}

/// Missing stays a null handle. A stored null string and a stored number 0
/// are payloads on an existing item, not sentinels for absence.
#[test]
fn accessors_keep_missing_null_string_and_number_zero_distinct() {
    let _guard = global_options_guard();
    unsafe {
        let oo = options_create(::core::ptr::null_mut());
        let mut table: options_table_entry = ::core::mem::zeroed();
        table.name = c"test-array".as_ptr();
        table.r#type = options_table_type::OPTIONS_TABLE_STRING;
        table.flags = OPTIONS_TABLE_IS_ARRAY;
        let o = options_empty(oo, &raw const table);

        assert!(
            options_array_get(o, c"".as_ptr()).is_null(),
            "a bad key must stay missing"
        );

        let fresh = options_array_new(o, c"fresh".as_ptr());
        assert_eq!(options_array_get(o, c"fresh".as_ptr()), fresh);
        assert!(
            options_array_item_string(fresh).is_null(),
            "a stored null string is not a missing item"
        );
        assert!(
            options_array_item_command(fresh).is_null(),
            "a stored null command list is not a missing item"
        );

        let raw = CString::from_vec_with_nul(vec![0xff, b'k', 0]).expect("raw key has one NUL");
        set_at(o, raw.as_c_str(), c"raw");
        assert_eq!(string_at(options_array_get(o, raw.as_ptr())), b"raw");

        options_free(oo);

        let oo = options_create(::core::ptr::null_mut());
        table.name = c"colour-array".as_ptr();
        table.r#type = options_table_type::OPTIONS_TABLE_COLOUR;
        let o = options_empty(oo, &raw const table);
        set_at(o, c"0", c"0");
        let zero = options_array_get_index(o, 0);
        assert!(!zero.is_null());
        assert_eq!(options_array_item_number(zero), 0);
        assert!(
            options_array_get_index(o, 1).is_null(),
            "a missing index must stay a null handle, not number 0"
        );
        options_free(oo);
    }
}

fn writer_malloc_size(index: u_int) -> usize {
    let digits = index.to_string().len();
    let mut probe = Vec::<u8>::new();
    probe
        .try_reserve(digits)
        .expect("probe reserve for the decimal key");
    probe.capacity()
}

fn nul_malloc_size(index: u_int) -> usize {
    let n = index.to_string().len() + 1;
    let mut probe = Vec::<u8>::new();
    probe
        .try_reserve_exact(n)
        .expect("probe reserve for the terminated key");
    probe.capacity()
}

#[test]
fn writer_allocation_failure_exits_like_fatal() {
    // `xvasprintf` is what the fixed C tmux reported for this same failure.
    prove_fatal(
        "options-index-writer",
        writer_malloc_size(MAX_INDEX),
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

#[test]
fn nul_buffer_allocation_failure_exits_like_fatal() {
    let writer = writer_malloc_size(MAX_INDEX);
    let nul = nul_malloc_size(MAX_INDEX);
    assert_ne!(
        writer, nul,
        "writer and NUL-buffer reservations must be distinct stages"
    );
    prove_fatal(
        "options-index-nul",
        nul,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// Negative control: the same child and the same payload with only the refused
/// reservation removed. The item is then found, so the fatal exits above are
/// attributable to the injected failure rather than to the fixture.
#[test]
fn lookup_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("options-index-control");

    let output = run_child(
        &run_root,
        CHILD_ENV,
        CHILD_TEST,
        writer_malloc_size(MAX_INDEX),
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
        "control child never returned the stored item",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean options_array_get_index allocation directory");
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
        .expect("failed to clean options_array_get_index allocation directory");
}

/// Same real array for the injected failures and the control. Arm after log
/// and fixture setup so the one-shot refusal hits the key reservation, not
/// setup. Tiny 10/11-byte stages can match later log allocations; the
/// interposer refuses only the first armed match, so fatal can still write.
#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"options-array-get-index".as_ptr());
    }

    with_string_array(|o| unsafe {
        set_at(o, c"4294967295", c"present");
        arm_interposer();
        let ov = options_array_get_index(o, MAX_INDEX);
        assert_eq!(string_at(ov), b"present");
        std::fs::write(PROCEEDED, b"1").expect("failed to record get_index allocation progress");
    });
}
