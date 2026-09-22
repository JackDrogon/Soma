//! Ownership and read order of the entries a caller adds to a format tree.
//!
//! These entries used to be `malloc` blocks in a red-black tree with C-owned
//! key and value strings; they are now owned by the tree itself. The checks
//! here are the behaviour that had to survive that move: the raw byte order of
//! the keys, which producer wins when a key is added twice, when a lazy
//! callback runs and what its result caches as, and which entries `format_each`
//! and `format_merge` are allowed to see.

use core::ffi::c_char;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::ffi::{CStr, CString};
use std::sync::Once;

use super::*;

/// One entry exactly as the tree stores it: raw key bytes, the value if one is
/// resolved, the timestamp, and whether a lazy callback is still attached.
type Stored = (Vec<u8>, Option<Vec<u8>>, time_t, bool);

/// One `(key, value)` pair as `format_each` reported it. A value C passed as
/// NULL stays apart from an empty string.
type Reported = (Vec<u8>, Option<Vec<u8>>);

/// A lazy value together with the number of times a tree has asked for it.
///
/// A [`StringCallback`] carries no argument, so each test that counts its
/// callback needs its own source and its own shim below.
struct LazySource {
    calls: AtomicUsize,
    /// `None` is the callback that yields no value at all.
    value: Option<&'static CStr>,
}

impl LazySource {
    const fn new(value: Option<&'static CStr>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            value,
        }
    }

    /// Produces the value a real callback would return.
    fn produce(&self) -> Option<CString> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.value.map(CString::from)
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

static STRING_SOURCE: LazySource = LazySource::new(Some(c"lazy value"));
static NULL_SOURCE: LazySource = LazySource::new(None);
static EMPTY_SOURCE: LazySource = LazySource::new(Some(c""));
/// Its own source, so the test that counts `STRING_SOURCE` is not disturbed by
/// this one running beside it.
static EACH_SOURCE: LazySource = LazySource::new(Some(c"lazy value"));
static MERGE_SOURCE: LazySource = LazySource::new(Some(c"never merged"));
static REPLACED_SOURCE: LazySource = LazySource::new(Some(c"replaced"));

unsafe fn string_source_cb(_ft: *mut format_tree) -> Option<CString> {
    STRING_SOURCE.produce()
}

unsafe fn null_source_cb(_ft: *mut format_tree) -> Option<CString> {
    NULL_SOURCE.produce()
}

unsafe fn empty_source_cb(_ft: *mut format_tree) -> Option<CString> {
    EMPTY_SOURCE.produce()
}

unsafe fn each_source_cb(_ft: *mut format_tree) -> Option<CString> {
    EACH_SOURCE.produce()
}

unsafe fn merge_source_cb(_ft: *mut format_tree) -> Option<CString> {
    MERGE_SOURCE.produce()
}

unsafe fn replaced_source_cb(_ft: *mut format_tree) -> Option<CString> {
    REPLACED_SOURCE.produce()
}

/// Walks the whole tree and keeps every pair in the order it was reported.
unsafe fn collect(ft: *mut format_tree) -> Vec<Reported> {
    let mut collected: Vec<Reported> = Vec::new();
    unsafe {
        format_each(ft, |key, value| {
            collected.push((
                key.to_bytes().to_vec(),
                value.map(|value| value.to_bytes().to_vec()),
            ));
        });
    }
    collected
}

/// Makes the builtin table safe to run against a bare tree.
///
/// The table runs before the tree's own entries and reads server globals
/// directly. `socket_path` is the only one a tree with no client, session or
/// window still reaches, and a running server always had it set by the time any
/// format was expanded.
///
/// Nothing else is installed here on purpose: the option sets and the
/// environment are owned by scoped guards in other modules, and leaving one of
/// them behind would break them. A single-key read, which consults those, is
/// covered by the upstream regression suite against a real server instead.
fn arm_builtin_table() {
    static ARMED: Once = Once::new();
    ARMED.call_once(|| unsafe {
        crate::app::tmux::socket_path = c"/nonexistent/soma-format-entry-tests".as_ptr();
    });
}

/// A tree with no client, session, window or item, so nothing but the entries
/// under test can answer a read.
unsafe fn tree() -> *mut format_tree {
    unsafe { format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0) }
}

unsafe fn stored(ft: *mut format_tree) -> Vec<Stored> {
    unsafe { &(*ft).entries }
        .iter()
        .map(|entry| {
            (
                entry.key.as_bytes().to_vec(),
                entry.value.as_ref().map(|value| value.as_bytes().to_vec()),
                entry.time,
                entry.cb.is_some(),
            )
        })
        .collect()
}

/// Adds a plain string value through the entry point the callers use.
unsafe fn add_value(ft: *mut format_tree, key: &[u8], value: &[u8]) {
    unsafe {
        format_add(ft, key.as_ptr().cast::<c_char>(), |message| {
            message.c_str(value.as_ptr().cast::<c_char>())
        })
    };
}

unsafe fn add_time(ft: *mut format_tree, key: &[u8], seconds: time_t) {
    unsafe { format_add_time(ft, key.as_ptr().cast::<c_char>(), seconds) };
}

unsafe fn add_lazy(ft: *mut format_tree, key: &[u8], cb: StringCallback) {
    unsafe { format_add_cb(ft, key.as_ptr().cast::<c_char>(), cb) };
}

/// `strcmp` ordered the C tree by unsigned bytes, so a key is neither folded
/// nor required to be UTF-8, and a byte above 0x7f sorts last.
#[test]
fn entries_are_ordered_by_raw_key_bytes() {
    unsafe {
        let ft = tree();
        add_value(ft, b"beta\0", b"2\0");
        add_value(ft, b"\x80high\0", b"3\0");
        add_value(ft, b"Beta\0", b"1\0");
        add_value(ft, b"alpha\0", b"0\0");

        let keys: Vec<Vec<u8>> = stored(ft).into_iter().map(|entry| entry.0).collect();
        assert_eq!(
            keys,
            vec![
                b"Beta".to_vec(),
                b"alpha".to_vec(),
                b"beta".to_vec(),
                b"\x80high".to_vec(),
            ]
        );
        format_free(ft);
    }
}

/// A value is kept as the bytes it arrived as, including bytes that are not
/// valid UTF-8.
#[test]
fn a_value_keeps_its_raw_bytes() {
    unsafe {
        let ft = tree();
        add_value(ft, b"raw\0", b"\xff\xfe ok\0");

        assert_eq!(
            stored(ft),
            vec![(b"raw".to_vec(), Some(b"\xff\xfe ok".to_vec()), 0, false)]
        );
        format_free(ft);
    }
}

/// A lazy value is computed on the first read and cached, so the callback runs
/// once however often the tree is read.
#[test]
fn a_lazy_entry_is_computed_once_and_cached() {
    unsafe {
        let ft = tree();
        add_lazy(ft, b"lazy\0", string_source_cb);
        assert_eq!(
            stored(ft),
            vec![(b"lazy".to_vec(), None, 0, true)],
            "adding must not compute the value"
        );
        assert_eq!(STRING_SOURCE.calls(), 0);

        format_entry_resolve(ft, 0);
        format_entry_resolve(ft, 0);

        assert_eq!(STRING_SOURCE.calls(), 1);
        assert_eq!(
            stored(ft),
            vec![(b"lazy".to_vec(), Some(b"lazy value".to_vec()), 0, true)],
            "the callback stays attached, the cache answers"
        );
        format_free(ft);
    }
}

/// A callback that yields NULL caches the empty string, which is what stops it
/// from running again.
#[test]
fn a_null_lazy_result_caches_as_the_empty_string() {
    unsafe {
        let ft = tree();
        add_lazy(ft, b"empty\0", null_source_cb);

        format_entry_resolve(ft, 0);
        format_entry_resolve(ft, 0);

        assert_eq!(NULL_SOURCE.calls(), 1);
        assert_eq!(
            stored(ft),
            vec![(b"empty".to_vec(), Some(Vec::new()), 0, true)]
        );
        format_free(ft);
    }
}

/// Adding a key twice replaces the whole entry, whichever producer is on each
/// side: no value, timestamp or cached lazy result survives the replacement.
#[test]
fn adding_a_key_twice_replaces_every_part_of_the_entry() {
    unsafe {
        let ft = tree();

        add_lazy(ft, b"key\0", replaced_source_cb);
        format_entry_resolve(ft, 0);
        assert_eq!(REPLACED_SOURCE.calls(), 1);
        add_value(ft, b"key\0", b"plain\0");
        assert_eq!(
            stored(ft),
            vec![(b"key".to_vec(), Some(b"plain".to_vec()), 0, false)],
            "a value drops both the callback and its cached result"
        );

        add_time(ft, b"key\0", 1234);
        assert_eq!(
            stored(ft),
            vec![(b"key".to_vec(), None, 1234, false)],
            "a timestamp drops the value"
        );

        add_lazy(ft, b"key\0", replaced_source_cb);
        assert_eq!(
            stored(ft),
            vec![(b"key".to_vec(), None, 0, true)],
            "a lazy entry drops the timestamp"
        );
        assert_eq!(REPLACED_SOURCE.calls(), 1, "replacing must not compute");

        format_free(ft);
    }
}

/// A timestamp of zero is stored as it arrived. It is historically dangerous —
/// every later read takes the value branch and finds no value at all — but
/// normalising it here would change behaviour, so it is frozen instead.
#[test]
fn a_zero_timestamp_is_stored_without_a_value() {
    unsafe {
        let ft = tree();
        add_time(ft, b"never\0", 0);

        assert_eq!(stored(ft), vec![(b"never".to_vec(), None, 0, false)]);
        format_free(ft);
    }
}

/// Only values already resolved to a string move between trees: an unresolved
/// callback is not computed for the merge, and a timestamp does not travel.
#[test]
fn merge_copies_only_resolved_values() {
    unsafe {
        let from = tree();
        add_value(from, b"copied\0", b"yes\0");
        add_lazy(from, b"lazy\0", merge_source_cb);
        add_time(from, b"stamp\0", 99);
        add_time(from, b"zero\0", 0);

        let ft = tree();
        format_merge(ft, from);

        assert_eq!(
            stored(ft),
            vec![(b"copied".to_vec(), Some(b"yes".to_vec()), 0, false)]
        );
        assert_eq!(MERGE_SOURCE.calls(), 0);
        assert_eq!(
            stored(from).len(),
            4,
            "the source tree is only read by a merge"
        );

        format_free(ft);
        format_free(from);
    }
}

/// `format_each` reports the builtin table first and the tree's own entries
/// after it, in key order. A key both segments carry is reported twice, and the
/// tree's entry never replaces the builtin one.
#[test]
fn each_reports_the_builtin_table_before_the_tree_entries() {
    arm_builtin_table();
    unsafe {
        let ft = tree();
        add_value(ft, b"host\0", b"mine\0");
        add_value(ft, b"zzz_own\0", b"last\0");
        add_lazy(ft, b"aaa_lazy\0", each_source_cb);

        let collected = collect(ft);

        let own = collected
            .iter()
            .position(|(key, _)| key == b"aaa_lazy")
            .expect("the tree's own segment must be reported");
        let builtin_host = collected
            .iter()
            .position(|(key, _)| key == b"host")
            .expect("the builtin table must be reported");
        assert!(
            builtin_host < own,
            "the builtin table comes before the tree's entries"
        );
        assert_ne!(
            collected[builtin_host].1,
            Some(b"mine".to_vec()),
            "a tree entry must not replace the builtin value"
        );
        assert_eq!(
            collected[own..],
            [
                (b"aaa_lazy".to_vec(), Some(b"lazy value".to_vec())),
                (b"host".to_vec(), Some(b"mine".to_vec())),
                (b"zzz_own".to_vec(), Some(b"last".to_vec())),
            ]
        );

        format_free(ft);
    }
}

/// A zero timestamp reaches the `format_each` callback as NULL, the way the C
/// entry with no value did.
#[test]
fn each_reports_a_valueless_entry_as_null() {
    arm_builtin_table();
    unsafe {
        let ft = tree();
        add_time(ft, b"zzz_never\0", 0);
        add_time(ft, b"zzz_stamp\0", 4242);

        let collected = collect(ft);

        let own = collected
            .iter()
            .position(|(key, _)| key == b"zzz_never")
            .expect("the tree's own segment must be reported");
        assert_eq!(
            collected[own..],
            [
                (b"zzz_never".to_vec(), None),
                (b"zzz_stamp".to_vec(), Some(b"4242".to_vec())),
            ]
        );

        format_free(ft);
    }
}

/// A callback that yields an empty value is a value, not an absence: it caches
/// and it reaches `format_each` as an empty string rather than as NULL.
#[test]
fn an_empty_lazy_result_is_a_value_and_still_runs_once() {
    arm_builtin_table();
    unsafe {
        let ft = tree();
        add_lazy(ft, b"zzz_empty\0", empty_source_cb);

        let mut collected = collect(ft);
        collected.extend(collect(ft));

        assert_eq!(EMPTY_SOURCE.calls(), 1);
        assert_eq!(
            collected
                .iter()
                .filter(|(key, _)| key == b"zzz_empty")
                .collect::<Vec<_>>(),
            vec![
                &(b"zzz_empty".to_vec(), Some(Vec::new())),
                &(b"zzz_empty".to_vec(), Some(Vec::new())),
            ]
        );
        format_free(ft);
    }
}

/// A builtin timestamp of zero is still a timestamp for `format_each`, which
/// prints it as `0` the way C printed the seconds of its `timeval`.
#[test]
fn each_reports_a_zero_builtin_timestamp_as_zero() {
    arm_builtin_table();
    unsafe {
        assert_eq!(
            (&raw const start_time).read().tv_sec,
            0,
            "no server has set the start time"
        );

        let ft = tree();
        let collected = collect(ft);

        assert!(
            collected.contains(&(b"start_time".to_vec(), Some(b"0".to_vec()))),
            "a zero builtin timestamp is reported, not skipped"
        );
        format_free(ft);
    }
}

/// A builtin that answers nothing is absent from the read, so the tree's own
/// entry under the same key is the only one reported. This is the precedence a
/// single-key read relies on to stop before the environment.
#[test]
fn a_builtin_that_answers_nothing_reports_only_the_tree_entry() {
    arm_builtin_table();
    unsafe {
        let ft = tree();
        // No pane is attached, so `pane_title` is a builtin with no answer.
        add_value(ft, b"pane_title\0", b"mine\0");

        let collected = collect(ft);

        assert_eq!(
            collected
                .iter()
                .filter(|(key, _)| key == b"pane_title")
                .collect::<Vec<_>>(),
            vec![&(b"pane_title".to_vec(), Some(b"mine".to_vec()))],
            "the builtin contributes nothing and the tree entry stands alone"
        );
        format_free(ft);
    }
}

/// An ordinary string builtin answers with its own value.
#[test]
fn an_ordinary_string_builtin_reports_its_value() {
    arm_builtin_table();
    unsafe {
        let ft = tree();

        let collected = collect(ft);

        assert!(collected.contains(&(
            b"socket_path".to_vec(),
            Some(c"/nonexistent/soma-format-entry-tests".to_bytes().to_vec()),
        )));
        format_free(ft);
    }
}

/// A bounded byte field has no terminator of its own: the length is the bound,
/// and an embedded NUL still ends the value the way `%.*s` did.
#[test]
fn a_bounded_field_stops_at_its_length_or_at_an_embedded_nul() {
    // 32 bytes of grid cell storage, of which only the first three are the
    // character; the rest is whatever the previous cell left behind.
    let mut data = [0xffu8; 32];
    data[..3].copy_from_slice(&[0xe2, 0x82, 0xac]);
    assert_eq!(bounded_value(&data, 3).as_bytes(), &[0xe2, 0x82, 0xac]);

    let mut truncated = [0xffu8; 32];
    truncated[..3].copy_from_slice(b"a\0b");
    assert_eq!(bounded_value(&truncated, 3).as_bytes(), b"a");

    assert_eq!(bounded_value(&data, 0).as_bytes(), b"");
}
