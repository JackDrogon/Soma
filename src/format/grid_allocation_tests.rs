//! Exit behaviour of the grid string producers when one reservation is refused.
//!
//! [`super::format_grid_line`] and [`super::format_grid_hyperlink`] used to end
//! the process under `xreallocarray` or `xstrdup`. A refused allocation still
//! has to do that: exit 1, with that allocator's diagnostic, rather than abort
//! inside the allocator or return no value and drop bytes already collected.
//! Each case re-runs this binary as a child under the shared allocation
//! interposer, which refuses exactly one reservation after the grid, the
//! session options and the hyperlinks have already been built.

use std::ffi::CString;
use std::sync::MutexGuard;

use crate::app::log::{log_add_level, log_open};
use crate::app::server::server_message_tests::global_options_guard;
use crate::app::tmux::global_s_options;
use crate::config::options::{options_create, options_default, options_free, options_search};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};
use crate::terminal::grid::{grid_create, grid_default_cell, grid_destroy, grid_set_cell};
use crate::terminal::hyperlinks::{hyperlinks_free, hyperlinks_init, hyperlinks_put};

use super::*;

/// One-byte cells in the line whose growth is refused. The 2049th cell is the
/// step where an empty `Vec<u8>` next asks the allocator for a whole new
/// capacity; that capacity is the reservation the interposer refuses, and it is
/// not the byte count the diagnostic quotes.
const LINE_CELLS: usize = 2049;

/// The terminated copy of that line. No embedded NUL, so this is the native
/// buffer plus the terminator, not a second copy of the old cell array.
const FINAL_FAIL_SIZE: usize = LINE_CELLS + 1;

/// A URI short enough for `hyperlinks_put` and odd enough that its copy is not
/// the line's reservation. The refused size is that copy, NUL included.
const URI_LEN: usize = 997;
const HYPERLINK_FAIL_SIZE: usize = URI_LEN + 1;

const CHILD_ENV: &str = "SOMA_FORMAT_GRID_ALLOC_FAILURE_CHILD";
const LINE_CHILD: &str = "format::grid_allocation_tests::line_allocation_child";
const HYPERLINK_CHILD: &str = "format::grid_allocation_tests::hyperlink_allocation_child";
const LOG_PREFIX: &str = "tmux-format-grid-allocation-";
const PROCEEDED: &str = "proceeded";
const VALUE: &str = "value";

#[test]
fn a_refused_grid_growth_exits_like_fatal() {
    let (fail_size, logical) = line_growth_reservation();
    prove_fatal(
        "format-grid-growth",
        LINE_CHILD,
        fail_size,
        &format!("fatal: Cannot allocate memory: xreallocarray: allocating {logical} bytes"),
    );
}

#[test]
fn a_refused_grid_cstring_exits_like_fatal() {
    prove_fatal(
        "format-grid-cstring",
        LINE_CHILD,
        FINAL_FAIL_SIZE,
        &format!(
            "fatal: Cannot allocate memory: xreallocarray: allocating {FINAL_FAIL_SIZE} bytes"
        ),
    );
}

#[test]
fn a_refused_hyperlink_copy_exits_like_fatal() {
    prove_fatal(
        "format-grid-hyperlink",
        HYPERLINK_CHILD,
        HYPERLINK_FAIL_SIZE,
        "fatal: Cannot allocate memory: xstrdup",
    );
}

/// The same children and the same payloads, with nothing refused. The line
/// keeps its raw byte, and a zero-size cell or an embedded NUL still ends the
/// value without removing it.
#[test]
fn grid_producers_proceed_without_the_injected_failure() {
    prove_proceeds("format-grid-line-proceeds", LINE_CHILD, line_bytes());
    prove_proceeds(
        "format-grid-hyperlink-proceeds",
        HYPERLINK_CHILD,
        vec![b'h'; URI_LEN],
    );
}

fn prove_fatal(case: &str, child_test: &str, fail_size: usize, expected_fatal: &str) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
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
        "{case} finished the producer after a refused allocation",
    );
    assert!(
        !run_root.join(VALUE).exists(),
        "{case} returned a value after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean grid allocation directory");
}

fn prove_proceeds(case: &str, child_test: &str, expected: Vec<u8>) {
    let run_root = new_run_root(case);

    let output = run_child(&run_root, CHILD_ENV, child_test, 0, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{case} child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "{case} child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "{case} child never finished the producer",
    );
    let value = std::fs::read(run_root.join(VALUE)).expect("failed to read produced value");
    assert_eq!(
        value, expected,
        "{case} dropped or rewrote the produced bytes"
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean grid allocation directory");
}

/// The allocator's reservation at the last growth of [`line_bytes`], and the
/// byte count `xreallocarray`'s diagnostic quotes there. The two differ because
/// the buffer reserves a whole capacity.
fn line_growth_reservation() -> (usize, usize) {
    let mut probe = Vec::<u8>::new();
    let mut malloc_size = 0;
    let mut logical = 0;
    for _ in 0..LINE_CELLS {
        let before = probe.capacity();
        probe
            .try_reserve(1)
            .expect("probe reserve for the line growth");
        if probe.capacity() != before {
            malloc_size = probe.capacity();
            logical = probe.len() + 1;
        }
        probe.push(b'a');
    }
    assert_ne!(
        malloc_size, FINAL_FAIL_SIZE,
        "the growth reservation is the same size as the final copy",
    );
    assert_ne!(
        malloc_size, HYPERLINK_FAIL_SIZE,
        "the growth reservation is the same size as the hyperlink copy",
    );
    (malloc_size, logical)
}

fn line_bytes() -> Vec<u8> {
    let mut bytes = vec![b'a'; LINE_CELLS - 1];
    bytes.push(0xff);
    bytes
}

#[test]
fn line_allocation_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();
    let _prepared = Prepared::new();

    let gd = unsafe { grid_create(LINE_CELLS as u_int, 1, 0) };
    for (x, byte) in line_bytes().into_iter().enumerate() {
        put_cell(gd, x as u_int, &[byte], 1);
    }
    // The screen's links are not read here. Building them first keeps their
    // allocations off the reservation under test.
    let links = unsafe { hyperlinks_init() };

    arm_interposer();
    let value = unsafe { format_grid_line(gd, 0) };
    let bytes = value.expect("a line of cells has a value").into_bytes();
    assert_eq!(bytes, line_bytes(), "the line producer dropped raw bytes");
    std::fs::write(VALUE, &bytes).expect("failed to record the line value");

    assert_size_zero_sentinel_and_first_nul();

    unsafe {
        hyperlinks_free(links);
        grid_destroy(gd);
    }
    std::fs::write(PROCEEDED, b"1").expect("failed to record line progress");
}

#[test]
fn hyperlink_allocation_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();
    let _prepared = Prepared::new();

    let gd = unsafe { grid_create(4, 1, 0) };
    let mut screen: screen = unsafe { ::core::mem::zeroed() };
    let uri = CString::new(vec![b'h'; URI_LEN]).expect("the URI has no NUL");
    unsafe {
        screen.hyperlinks = hyperlinks_init();
        let inner = hyperlinks_put(screen.hyperlinks, uri.as_ptr(), c"id".as_ptr());
        assert!(inner != 0, "hyperlinks_put rejected the URI");
        let mut gc = grid_default_cell;
        gc.data.data[0] = b'a';
        gc.link = inner;
        grid_set_cell(gd, 0, 0, &raw const gc);
    }

    arm_interposer();
    let value = unsafe { format_grid_hyperlink(gd, 0, 0, &raw mut screen) };
    let bytes = value.expect("the linked cell has a hyperlink").into_bytes();
    assert_eq!(
        bytes,
        vec![b'h'; URI_LEN],
        "the hyperlink copy dropped bytes"
    );
    std::fs::write(VALUE, &bytes).expect("failed to record the hyperlink");

    unsafe {
        hyperlinks_free(screen.hyperlinks);
        grid_destroy(gd);
    }
    std::fs::write(PROCEEDED, b"1").expect("failed to record hyperlink progress");
}

fn assert_size_zero_sentinel_and_first_nul() {
    let gd = unsafe { grid_create(8, 1, 0) };
    put_cell(gd, 0, b"", 2);
    put_cell(gd, 1, b"c", 1);
    let leading = unsafe { format_grid_line(gd, 0) };
    assert_eq!(
        leading.map(|value| value.into_bytes()),
        Some(Vec::new()),
        "a leading zero-size cell removed the value",
    );
    unsafe { grid_destroy(gd) };

    let gd = unsafe { grid_create(8, 1, 0) };
    put_cell(gd, 0, b"a", 1);
    put_cell(gd, 1, b"b", 1);
    put_cell(gd, 2, b"\0", 1);
    put_cell(gd, 3, b"d", 1);
    let cut = unsafe { format_grid_line(gd, 0) };
    assert_eq!(
        cut.map(|value| value.into_bytes()),
        Some(b"ab".to_vec()),
        "an embedded NUL did not end what a reader sees",
    );
    unsafe { grid_destroy(gd) };
}

fn put_cell(gd: *mut grid, x: u_int, bytes: &[u8], width: u_char) {
    unsafe {
        let mut gc = grid_default_cell;
        gc.data.data[..bytes.len()].copy_from_slice(bytes);
        gc.data.have = bytes.len() as u_char;
        gc.data.size = gc.data.have;
        gc.data.width = width;
        grid_set_cell(gd, x, 0, &raw const gc);
    }
}

fn open_child_log() {
    unsafe {
        log_add_level();
        log_open(c"format-grid-allocation".as_ptr());
    }
}

struct Prepared {
    _options: MutexGuard<'static, ()>,
}

impl Prepared {
    fn new() -> Self {
        let guard = global_options_guard();
        unsafe {
            assert!(
                global_s_options.is_null(),
                "another test left session options behind",
            );
            global_s_options = options_create(::core::ptr::null_mut());
            let entry = options_search(c"word-separators".as_ptr());
            assert!(!entry.is_null(), "word-separators is not a known option");
            assert!(
                !options_default(global_s_options, entry).is_null(),
                "word-separators has no default",
            );
        }
        Self { _options: guard }
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        unsafe {
            options_free(global_s_options);
            global_s_options = ::core::ptr::null_mut();
        }
    }
}
