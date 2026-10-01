use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::test_support::{LazySource, arm_builtin_table, tree};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Stored = (Vec<u8>, Option<Vec<u8>>, i64, bool);
    static STRING_SOURCE: LazySource = LazySource::new(Some(b"lazy value"));
    static NULL_SOURCE: LazySource = LazySource::new(None);
    static REPLACED_SOURCE: LazySource = LazySource::new(Some(b"replaced"));
    static METHOD_SOURCE: LazySource = LazySource::new(Some(b"method value"));
    static SHIFTING_SOURCE: LazySource = LazySource::new(Some(b"shifted value"));
    static REENTRANT_INNER_CALLS: AtomicUsize = AtomicUsize::new(0);
    static REENTRANT_OUTER_CALLS: AtomicUsize = AtomicUsize::new(0);
    static REENTRANT_JOB_CALLS: AtomicUsize = AtomicUsize::new(0);
    static REENTRANT_EVENTS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

    fn string_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        STRING_SOURCE.produce()
    }
    fn null_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        NULL_SOURCE.produce()
    }
    fn replaced_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        REPLACED_SOURCE.produce()
    }
    fn method_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        METHOD_SOURCE.produce()
    }
    fn nul_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        Some(BString::from(b"before\0after"))
    }
    fn shifting_source_cb(tree: &mut FormatTree) -> Option<BString> {
        tree.add(b"aaa_inserted", |message| message.bytes(b"inserted value"));
        SHIFTING_SOURCE.produce()
    }

    fn reentrant_inner_cb(_tree: &mut FormatTree) -> Option<BString> {
        REENTRANT_INNER_CALLS.fetch_add(1, Ordering::SeqCst);
        REENTRANT_EVENTS
            .lock()
            .expect("reentrant format event log poisoned")
            .push("inner");
        Some(BString::from(b"inner-value"))
    }

    fn reentrant_outer_cb(tree: &mut FormatTree) -> Option<BString> {
        REENTRANT_OUTER_CALLS.fetch_add(1, Ordering::SeqCst);
        REENTRANT_EVENTS
            .lock()
            .expect("reentrant format event log poisoned")
            .push("outer-start");
        let nested = tree.expand(b"#{reentrant_inner}");
        REENTRANT_EVENTS
            .lock()
            .expect("reentrant format event log poisoned")
            .push("outer-end");
        let mut value = b"outer:".to_vec();
        value.extend_from_slice(&nested);
        Some(value.into())
    }

    fn reentrant_job_cb(tree: &mut FormatTree) -> Option<BString> {
        REENTRANT_JOB_CALLS.fetch_add(1, Ordering::SeqCst);
        REENTRANT_EVENTS
            .lock()
            .expect("reentrant format event log poisoned")
            .push("job-start");
        let output = tree.expand(b"#(printf reentrant-format-job)");
        assert!(output.is_empty(), "a newly queued format job has no output yet");
        REENTRANT_EVENTS
            .lock()
            .expect("reentrant format event log poisoned")
            .push("job-end");
        Some(BString::from(b"job-value"))
    }

    fn stored(tree: &FormatTree) -> Vec<Stored> {
        tree.stored_entries()
            .iter()
            .map(|entry| {
                (
                    entry
                        .key
                        .as_bytes()
                        .to_vec(),
                    entry
                        .value
                        .as_ref()
                        .map(|value| {
                            value
                                .as_bytes()
                                .to_vec()
                        }),
                    entry.time,
                    entry
                        .callback
                        .is_some(),
                )
            })
            .collect()
    }

    #[test]
    fn entries_are_ordered_by_raw_key_bytes() {
        let core = crate::app::core::test_core();
        let mut tree = tree(&core);
        tree.add(b"beta\0", |message| message.bytes(b"2\0"));
        tree.add(b"\x80high\0", |message| message.bytes(b"3\0"));
        tree.add(b"Beta\0", |message| message.bytes(b"1\0"));
        tree.add(b"alpha\0", |message| message.bytes(b"0\0"));
        let keys: Vec<Vec<u8>> = stored(&tree)
            .into_iter()
            .map(|entry| entry.0)
            .collect();
        assert_eq!(keys, vec![b"Beta".to_vec(), b"alpha".to_vec(), b"beta".to_vec(), b"\x80high".to_vec()]);
    }

    #[test]
    fn a_value_keeps_its_raw_bytes() {
        let core = crate::app::core::test_core();
        let mut tree = tree(&core);
        tree.add(b"raw\0", |message| message.bytes(b"\xff\xfe ok\0"));
        assert_eq!(stored(&tree), vec![(b"raw".to_vec(), Some(b"\xff\xfe ok".to_vec()), 0, false)]);
    }

    #[test]
    fn lazy_entries_cache_once_and_relook_up_after_callback_reordering() {
        let core = crate::app::core::test_core();
        let mut tree = tree(&core);
        tree.add_callback(b"lazy\0", string_source_cb);
        assert_eq!(stored(&tree), vec![(b"lazy".to_vec(), None, 0, true)], "adding must not compute the value");
        assert_eq!(STRING_SOURCE.calls(), 0);
        tree.resolve_entry(b"lazy");
        tree.resolve_entry(b"lazy");
        assert_eq!(STRING_SOURCE.calls(), 1);
        assert_eq!(
            stored(&tree),
            vec![(b"lazy".to_vec(), Some(b"lazy value".to_vec()), 0, true)],
            "the callback stays attached, the cache answers"
        );
        tree.add_callback(b"shifted", shifting_source_cb);
        assert_eq!(tree.get(b"shifted"), Some(BString::from(b"shifted value")));
        assert_eq!(tree.get(b"aaa_inserted"), Some(BString::from(b"inserted value")));
        assert_eq!(SHIFTING_SOURCE.calls(), 1);
    }

    #[test]
    fn lazy_callbacks_reenter_expansion_and_job_lookup_once_before_caching() {
        REENTRANT_INNER_CALLS.store(0, Ordering::SeqCst);
        REENTRANT_OUTER_CALLS.store(0, Ordering::SeqCst);
        REENTRANT_JOB_CALLS.store(0, Ordering::SeqCst);
        REENTRANT_EVENTS
            .lock()
            .expect("reentrant format event log poisoned")
            .clear();
        let core = arm_builtin_table();
        let mut tree = FormatTree::new(&core, None, None, 77, 0);
        tree.add_callback(b"reentrant_inner", reentrant_inner_cb);
        tree.add_callback(b"reentrant_outer", reentrant_outer_cb);
        tree.add_callback(b"reentrant_job", reentrant_job_cb);
        let format = b"#{reentrant_outer}|#{reentrant_job}|#{reentrant_outer}|#{reentrant_job}";
        assert_eq!(tree.expand(format), b"outer:inner-value|job-value|outer:inner-value|job-value");
        assert_eq!(tree.expand(format), b"outer:inner-value|job-value|outer:inner-value|job-value");
        assert_eq!(REENTRANT_INNER_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(REENTRANT_OUTER_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(REENTRANT_JOB_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(
            REENTRANT_EVENTS
                .lock()
                .expect("reentrant format event log poisoned")
                .as_slice(),
            ["outer-start", "inner", "outer-end", "job-start", "job-end"]
        );
        assert_eq!(
            core.with_registry(|registry| registry
                .format_job_keys_all()
                .count()),
            1
        );
    }

    #[test]
    fn a_null_lazy_result_caches_as_the_empty_string() {
        let core = crate::app::core::test_core();
        let mut tree = tree(&core);
        tree.add_callback(b"empty\0", null_source_cb);
        tree.resolve_entry(b"empty");
        tree.resolve_entry(b"empty");
        assert_eq!(NULL_SOURCE.calls(), 1);
        assert_eq!(stored(&tree), vec![(b"empty".to_vec(), Some(Vec::new()), 0, true)]);
    }

    #[test]
    fn adding_a_key_twice_replaces_every_part_of_the_entry() {
        let core = crate::app::core::test_core();
        let mut tree = tree(&core);
        tree.add_callback(b"key\0", replaced_source_cb);
        tree.resolve_entry(b"key");
        assert_eq!(REPLACED_SOURCE.calls(), 1);
        tree.add(b"key\0", |message| message.bytes(b"plain\0"));
        assert_eq!(
            stored(&tree),
            vec![(b"key".to_vec(), Some(b"plain".to_vec()), 0, false)],
            "a value drops both the callback and its cached result"
        );
        tree.add_time(b"key\0", 1234);
        assert_eq!(stored(&tree), vec![(b"key".to_vec(), None, 1234, false)], "a timestamp drops the value");
        tree.add_callback(b"key\0", replaced_source_cb);
        assert_eq!(stored(&tree), vec![(b"key".to_vec(), None, 0, true)], "a lazy entry drops the timestamp");
        assert_eq!(REPLACED_SOURCE.calls(), 1, "replacing must not compute");
    }

    #[test]
    fn a_zero_timestamp_is_stored_without_a_value() {
        let core = crate::app::core::test_core();
        let mut tree = tree(&core);
        tree.add_time(b"never\0", 0);
        assert_eq!(stored(&tree), vec![(b"never".to_vec(), None, 0, false)]);
    }

    #[test]
    fn byte_methods_cover_owned_values_lookup_iteration_callbacks_and_merge() {
        let core = arm_builtin_table();
        let mut source = tree(&core);
        source.add_owned(b"merged", BString::from(b"copied".as_slice()));
        let mut tree = tree(&core);
        tree.add(b"built", |message| message.bytes(b"raw\xff\0ignored"));
        tree.add_owned(b"\xffkey\0ignored", BString::from(b"\xfevalue\0ignored".as_slice()));
        tree.add_owned(b"empty", BString::from(b"".as_slice()));
        tree.add_owned(b"", BString::from(b"nameless".as_slice()));
        tree.add_time(b"stamp", 42);
        tree.add_callback(b"lazy", method_source_cb);
        tree.add_callback(b"lazy_nul", nul_source_cb);
        tree.merge(&source);
        assert_eq!(
            tree.get(b"built")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"raw\xff".as_slice())
        );
        assert_eq!(
            tree.get(b"\xffkey\0different tail")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"\xfevalue".as_slice())
        );
        assert_eq!(
            tree.get(b"empty")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"".as_slice())
        );
        assert_eq!(
            tree.get(b"")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"nameless".as_slice())
        );
        assert_eq!(
            tree.get(b"stamp")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"42".as_slice())
        );
        assert_eq!(
            tree.get(b"lazy")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"method value".as_slice())
        );
        assert_eq!(METHOD_SOURCE.calls(), 1);
        assert_eq!(
            tree.get(b"lazy_nul")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"before".as_slice())
        );
        assert!(
            tree.get(b"missing")
                .is_none()
        );
        let mut iterated = None;
        tree.each(|key, value| {
            if &key[..] == b"\xffkey" {
                iterated = value.map(|value| value.to_vec());
            }
        });
        assert_eq!(iterated, Some(b"\xfevalue".to_vec()));
        assert_eq!(
            tree.get(b"merged")
                .as_ref()
                .map(|value| value.as_slice()),
            Some(b"copied".as_slice())
        );
    }

    mod allocation {
        //! The value is built before the entry is touched; refused allocation remains fatal.
        use super::*;
        use crate::app::log::{log_add_level, log_open};
        use crate::format::test_support::assert_child_started;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        const MESSAGE_SIZE: usize = 6187;
        const CHILD_ENV: &str = "SOMA_FORMAT_ADD_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "format::entries::tests::allocation::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-format-add-allocation-";
        const PROCEEDED: &str = "proceeded";
        const KEY: &[u8] = b"kept\0";
        const EXISTING: &[u8] = b"default\0";

        #[test]
        fn value_allocation_failure_exits_like_fatal() {
            prove_fatal("format-add-value", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        #[test]
        fn adding_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("format-add-proceeds");
            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            assert_child_started(&output);
            let log = child_log(&run_root, LOG_PREFIX);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                !log.contains("fatal:"),
                "proceeds child reported a fatal without an injected failure:\n{log}"
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "proceeds child never finished format_tree::add"
            );
            std::fs::remove_dir_all(&run_root).expect("failed to clean format-add allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);
            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            assert_child_started(&output);
            let log = child_log(&run_root, LOG_PREFIX);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}"
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished format_tree::add after a refused allocation"
            );
            std::fs::remove_dir_all(&run_root).expect("failed to clean format-add allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"format-add-allocation");
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            tree.add(KEY, |message| message.bytes(EXISTING));
            arm_interposer();
            tree.add(KEY, |message| message.bytes(&text));
            std::fs::write(PROCEEDED, b"1").expect("failed to record format-add allocation progress");
        }
    }
}

/// One entry a caller added to a tree.
///
/// The three producers stay apart the way C kept them: a non-zero `time` is a
/// timestamp, a callback is a value computed on the first read, and anything else is
/// already a string. `value` doubles as that lazy read's cache, so a callback
/// runs at most once per tree, and `None` is not the same as an empty string.
pub(super) struct FormatEntry {
    pub(super) key: BString,
    pub(super) value: Option<BString>,
    pub(super) time: i64,
    pub(super) callback: Option<EntryCallback>,
}

/// Produces one format value, or `None` where C returned NULL.
pub type StringCallback = fn(&mut FormatTree) -> Option<BString>;

pub(super) type BuiltinStringCallback = fn(&mut FormatTree) -> Option<BString>;

#[derive(Clone, Copy)]
pub(super) enum EntryCallback {
    Bytes(StringCallback),
}

/// Produces one format timestamp, or `None` where C returned NULL.
///
/// Only the builtin table has these. The seconds come back by value, so the
/// per-callback `static timeval` C needed in order to hand out a pointer is
/// gone.
pub(super) type TimeCallback = fn(&mut FormatTree) -> Option<i64>;

/// Where `key` sits among `entries`, or where it would be inserted.
///
/// The order is the raw byte order `strcmp` gave the C tree, so keys are
/// compared without any encoding assumption.
pub(super) fn format_entry_position(entries: &[FormatEntry], key: &[u8]) -> Result<usize, usize> {
    entries.binary_search_by(|entry| {
        entry
            .key
            .as_slice()
            .cmp(key)
    })
}

pub(super) fn owned_format_value(mut bytes: Vec<u8>) -> BString {
    let visible = c_string_bytes(&bytes).len();
    bytes.truncate(visible);
    bytes.into()
}
