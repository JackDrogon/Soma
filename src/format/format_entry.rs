use super::FormatTree;
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

/// One entry a caller added to a tree.
///
/// The three producers stay apart the way C kept them: a non-zero `time` is a
/// timestamp, a callback is a value computed on the first read, and anything else is
/// already a string. `value` doubles as that lazy read's cache, so a callback
/// runs at most once per tree, and `None` is not the same as an empty string.
/// Mirrors tmux's `struct format_entry`, with owned key and cached value bytes.
pub(super) struct FormatEntry {
    key: BString,
    value: Option<BString>,
    time: i64,
    callback: Option<StringCallback>,
}

impl FormatEntry {
    /// Takes ownership of the value and producer metadata, truncating the copied key at its first NUL.
    /// Construction does not invoke callbacks; the tree determines when the entry is resolved.
    pub(super) fn new(key: &[u8], value: Option<BString>, time: i64, callback: Option<StringCallback>) -> Self {
        Self {
            key: BString::from(c_string_bytes(key)),
            value,
            time,
            callback,
        }
    }

    /// NUL-truncated byte identity used to order this tree's caller entries.
    pub(super) fn key(&self) -> &BString {
        &self.key
    }

    /// Resolved bytes, including cached empty results; `None` means no string value is resolved.
    pub(super) fn value(&self) -> Option<&BString> {
        self.value
            .as_ref()
    }

    /// Unix seconds for a timestamp producer; zero means this entry is not a timestamp.
    pub(super) fn time(&self) -> i64 {
        self.time
    }

    /// Cached values suppress their producer, including an empty result from a NULL callback.
    pub(super) fn pending_callback(&self) -> Option<StringCallback> {
        if self
            .value
            .is_some()
        {
            return None;
        }
        self.callback
    }

    /// Stores a completed lazy result, truncating at NUL and caching `None` as an empty value.
    /// The stored `Some` prevents the producer from running again on subsequent reads.
    pub(super) fn cache(&mut self, value: Option<BString>) {
        self.value = Some(owned_format_value(
            value
                .unwrap_or_default()
                .into(),
        ));
    }
}

/// Produces one format value, or `None` where C returned NULL.
/// A caller entry caches the result; the callback may mutate or recursively expand its tree.
pub type StringCallback = fn(&mut FormatTree) -> Option<BString>;

/// Where `key` sits among `entries`, or where it would be inserted.
///
/// The order is the raw byte order `strcmp` gave the C tree, so keys are
/// compared without any encoding assumption.
pub(super) fn format_entry_position(entries: &[FormatEntry], key: &[u8]) -> std::result::Result<usize, usize> {
    entries.binary_search_by(|entry| {
        entry
            .key
            .as_slice()
            .cmp(key)
    })
}

/// Consumes an assembled value and removes everything from its first NUL onward.
/// Keeps tmux's C-string boundary without interpreting the preceding bytes as UTF-8.
pub(super) fn owned_format_value(mut bytes: Vec<u8>) -> BString {
    let visible = c_string_bytes(&bytes).len();
    bytes.truncate(visible);
    bytes.into()
}

#[cfg(test)]
mod tests {
    use super::{BString, FormatTree};
    use crate::format::test_support::{LazySource, arm_builtin_table, tree};
    use crate::format::{FormatFlags, FormatTag};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    fn resolved(tree: &FormatTree) -> Vec<(Vec<u8>, Vec<u8>)> {
        tree.resolved_entries()
            .map(|(key, value)| (key.to_vec(), value.to_vec()))
            .collect()
    }

    /// C window-copy.c:1108 and format.c:4657 resolve cursor text from the current mode once, then cache it.
    #[test]
    fn copy_cursor_lazy_reads_the_replacement_mode_only_on_its_first_lookup() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::language::Args;
        use crate::ui::mode::copy::mode::window_copy_add;
        use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let pane = fixture.pane();
        let mut arguments = Args::default();
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            Some(pane),
            &WINDOW_COPY_MODE,
            None,
            None,
            Some(&mut arguments)
        ));
        let mut tree = tree(core);
        tree.defaults_by_key(None, None, None, Some(pane));
        assert!(tree.has_entry(b"copy_cursor_line"));
        assert!(
            !resolved(&tree)
                .iter()
                .any(|(key, _)| key == b"copy_cursor_line")
        );

        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_VIEW_MODE,
            None,
            None,
            None
        ));
        window_copy_add(core.ui_borrow(), pane, false, |message| message.bytes(b"replacement"));
        assert_eq!(tree.get(b"copy_cursor_line"), Some(b"replacement".into()));
        window_copy_add(core.ui_borrow(), pane, false, |message| message.bytes(b"later"));
        assert_eq!(tree.get(b"copy_cursor_line"), Some(b"replacement".into()));
        assert_eq!(tree.expand(b"#{pane_mode}"), b"view-mode");
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
    }

    #[test]
    fn entries_are_ordered_by_raw_key_bytes() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        tree.add(b"beta\0", |message| message.bytes(b"2\0"));
        tree.add(b"\x80high\0", |message| message.bytes(b"3\0"));
        tree.add(b"Beta\0", |message| message.bytes(b"1\0"));
        tree.add(b"alpha\0", |message| message.bytes(b"0\0"));
        let keys: Vec<Vec<u8>> = resolved(&tree)
            .into_iter()
            .map(|entry| entry.0)
            .collect();
        assert_eq!(keys, vec![b"Beta".to_vec(), b"alpha".to_vec(), b"beta".to_vec(), b"\x80high".to_vec()]);
    }

    #[test]
    fn a_value_keeps_its_raw_bytes() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        tree.add(b"raw\0", |message| message.bytes(b"\xff\xfe ok\0"));
        assert_eq!(resolved(&tree), vec![(b"raw".to_vec(), b"\xff\xfe ok".to_vec())]);
    }

    #[test]
    fn lazy_entries_cache_once_and_relook_up_after_callback_reordering() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        tree.add_callback(b"lazy\0", string_source_cb);
        assert!(tree.has_entry(b"lazy"), "the unresolved entry must exist");
        assert!(resolved(&tree).is_empty(), "adding must not compute the value");
        assert_eq!(STRING_SOURCE.calls(), 0);
        tree.resolve_entry(b"lazy");
        tree.resolve_entry(b"lazy");
        assert_eq!(STRING_SOURCE.calls(), 1);
        assert_eq!(
            resolved(&tree),
            vec![(b"lazy".to_vec(), b"lazy value".to_vec())],
            "the cache answers without another callback"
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
        let mut tree = FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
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
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| jobs
                    .format_job_keys_all()
                    .count()),
            1
        );
    }

    #[test]
    fn a_null_lazy_result_caches_as_the_empty_string() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        tree.add_callback(b"empty\0", null_source_cb);
        tree.resolve_entry(b"empty");
        tree.resolve_entry(b"empty");
        assert_eq!(NULL_SOURCE.calls(), 1);
        assert_eq!(resolved(&tree), vec![(b"empty".to_vec(), Vec::new())]);
    }

    #[test]
    fn adding_a_key_twice_replaces_every_part_of_the_entry() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        tree.add_callback(b"key\0", replaced_source_cb);
        tree.resolve_entry(b"key");
        assert_eq!(REPLACED_SOURCE.calls(), 1);
        tree.add(b"key\0", |message| message.bytes(b"plain\0"));
        assert_eq!(
            resolved(&tree),
            vec![(b"key".to_vec(), b"plain".to_vec())],
            "a value drops both the callback and its cached result"
        );
        assert_eq!(tree.get(b"key"), Some(BString::from(b"plain")));
        assert_eq!(REPLACED_SOURCE.calls(), 1, "the plain value must not run the old callback");
        tree.add_time(b"key\0", 1234);
        assert!(resolved(&tree).is_empty(), "a timestamp drops the value");
        assert_eq!(tree.get(b"key"), Some(BString::from(b"1234")));
        assert_eq!(REPLACED_SOURCE.calls(), 1, "a timestamp must not run the old callback");
        tree.add_callback(b"key\0", replaced_source_cb);
        assert!(resolved(&tree).is_empty(), "a lazy entry drops the cached value");
        assert_eq!(REPLACED_SOURCE.calls(), 1, "replacing must not compute");
        assert_eq!(tree.get(b"key"), Some(BString::from(b"replaced")), "a lazy entry drops the timestamp");
        assert_eq!(REPLACED_SOURCE.calls(), 2, "the replacement callback computes a fresh value");
    }

    #[test]
    fn a_zero_timestamp_is_stored_without_a_value() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        tree.add_time(b"never\0", 0);
        assert!(tree.has_entry(b"never"), "a zero timestamp still occupies its key");
        assert!(resolved(&tree).is_empty(), "a zero timestamp has no stored value");
        assert_eq!(tree.get(b"never"), None);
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
            if key == b"\xffkey" {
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

    mod value_growth {
        use super::{BString, tree};

        /// Given an existing entry, when replaced by a long value, then the whole value is readable.
        #[test]
        fn replacing_an_entry_keeps_the_complete_value() {
            // Given
            let text = vec![b'x'; 6187];
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            tree.add(b"kept\0", |message| message.bytes(b"default\0"));
            // When
            tree.add(b"kept\0", |message| message.bytes(&text));
            // Then
            assert_eq!(tree.get(b"kept"), Some(BString::from(text)));
        }
    }
}
