use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ffi::CString;

use bstr::{BStr, BString};

use crate::app::core::CoreState;
use crate::error::{PasteBufferLookup, ServerError};
use crate::events::{Events, Notification, NotificationData};

use crate::app::tmux::clean_name;
use crate::platform::bytes::c_string_bytes;
use crate::terminal::utf8::Utf8State;
use jiff::Timestamp;

/// An owned paste buffer snapshot.
#[derive(Clone)]
pub struct PasteBuffer {
    data: Vec<u8>,
    name: BString,
    created: i64,
    automatic: bool,
    order: u32,
}

impl PasteBuffer {
    pub(crate) fn data(&self) -> &[u8] {
        &self.data
    }

    pub(crate) fn name(&self) -> &BStr {
        self.name
            .as_ref()
    }

    pub(crate) fn created(&self) -> i64 {
        self.created
    }

    pub(crate) fn order(&self) -> u32 {
        self.order
    }

    pub(crate) fn size(&self) -> usize {
        self.data
            .len()
    }

    /// A short printable preview of a paste buffer, the value behind
    /// `#{buffer_sample}`.
    ///
    /// The sample is the buffer's leading bytes escaped by [`Utf8State::strvis`], cut at
    /// [`SAMPLE_WIDTH`] escaped bytes and marked with [`SAMPLE_ELLIPSIS`] when
    /// anything was left out. The cut is a byte position, not a character boundary:
    /// C overwrote the escaped bytes there and that position is kept exactly,
    /// including in the middle of a multi-byte character.
    ///
    /// The add, set and replace paths all refuse a
    /// zero-length buffer, so an empty sample is unreachable in the server. A zero
    /// length is still the old `xreallocarray` error: the process ends under
    /// `fatalx` before any allocation, rather than returning an empty string.
    ///
    /// The returned string is the caller's; nothing is handed back to C to free.
    pub(crate) fn sample(&self, utf8: &Utf8State) -> CString {
        let flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        let size = self
            .data
            .len();
        let len = size.min(SAMPLE_WIDTH);

        // C's `xreallocarray(NULL, len, 8)` ends the process on a zero count before
        // allocating. Production never stores an empty buffer; the old error stays.
        if len == 0 {
            crate::fatalx!("xreallocarray: zero size");
        }

        // Eight bytes per source byte, as C reserved, also leaves room for the truncation mark.
        let mut sample = Vec::with_capacity(len * 8);
        let escaped = utf8.strvis(&self.data[..len], flags);
        sample.extend_from_slice(&escaped);

        // Either the buffer had more bytes than the width, or escaping grew them
        // past it. Escaping never shrinks, so a sample wide enough to cut has
        // already reserved the room the mark needs.
        if size > SAMPLE_WIDTH || sample.len() > SAMPLE_WIDTH {
            sample.truncate(SAMPLE_WIDTH);
            sample.extend_from_slice(SAMPLE_ELLIPSIS);
        }

        // `VIS_OCTAL` and `VIS_CSTYLE` escape a NUL source byte, and a multi-byte
        // character never holds one, so the escaped sample carries none.
        CString::new(sample).expect("an escaped sample has no interior NUL")
    }
}

use crate::platform::compat::vis::VisFlags;

/// Role-local owner of paste buffers and their newest-first order index.
#[derive(Default)]
pub(crate) struct PasteStore {
    next_index: u32,
    next_order: u32,
    automatic_count: u32,
    buffers: BTreeMap<BString, Box<PasteBuffer>>,
    order: BTreeMap<Reverse<u32>, BString>,
}

impl PasteStore {
    fn snapshot(&self, name: &[u8]) -> Option<PasteBuffer> {
        self.buffers
            .get(name)
            .map(|buffer| (**buffer).clone())
    }

    fn top(&self) -> Option<PasteBuffer> {
        self.order
            .values()
            .find_map(|name| {
                let buffer = self
                    .buffers
                    .get(name.as_slice())?;
                buffer
                    .automatic
                    .then(|| (**buffer).clone())
            })
    }

    fn snapshots(&self) -> Vec<PasteBuffer> {
        self.order
            .values()
            .filter_map(|name| self.snapshot(name))
            .collect()
    }

    fn insert(&mut self, buffer: PasteBuffer) {
        let name = buffer
            .name
            .clone();
        let order = buffer.order;
        if self
            .buffers
            .contains_key(name.as_slice())
        {
            return;
        }
        self.buffers
            .insert(name.clone(), Box::new(buffer));
        self.order
            .entry(Reverse(order))
            .or_insert(name);
    }

    fn remove(&mut self, name: &[u8], expected_order: u32) -> Option<Box<PasteBuffer>> {
        let buffer = self
            .buffers
            .get(name)?;
        if buffer.order != expected_order {
            return None;
        }
        let buffer = self
            .buffers
            .remove(name)?;
        self.order
            .remove(&Reverse(buffer.order));
        if buffer.automatic {
            self.automatic_count -= 1;
        }
        Some(buffer)
    }

    fn oldest_automatic(&self, limit: u32) -> Vec<(BString, u32)> {
        let mut automatic_count = self.automatic_count;
        let mut remove = Vec::new();
        for name in self
            .order
            .values()
            .rev()
        {
            if automatic_count < limit {
                break;
            }
            let Some(buffer) = self
                .buffers
                .get(name.as_slice())
            else {
                continue;
            };
            if buffer.automatic {
                remove.push((name.clone(), buffer.order));
                automatic_count -= 1;
            }
        }
        remove
    }

    fn next_automatic_name(&mut self, prefix: &[u8]) -> BString {
        loop {
            let mut name = prefix.to_vec();
            name.extend_from_slice(
                self.next_index
                    .to_string()
                    .as_bytes(),
            );
            // The serial is deliberately modular, matching tmux's u_int counter.
            self.next_index = self
                .next_index
                .wrapping_add(1);
            if !self
                .buffers
                .contains_key(name.as_slice())
            {
                return name.into();
            }
        }
    }

    fn next_order(&mut self) -> u32 {
        let order = self.next_order;
        // The serial is deliberately modular, matching tmux's u_int counter.
        self.next_order = self
            .next_order
            .wrapping_add(1);
        order
    }

    fn rename(&mut self, old_name: &[u8], new_name: BString, expected_order: u32) -> bool {
        let Some(mut buffer) = self.remove(old_name, expected_order) else {
            return false;
        };
        buffer.automatic = false;
        buffer.name = new_name;
        self.insert(*buffer);
        true
    }

    fn replace(&mut self, name: &[u8], expected_order: u32, data: Vec<u8>) -> bool {
        let Some(buffer) = self
            .buffers
            .get_mut(name)
        else {
            return false;
        };
        if buffer.order != expected_order {
            return false;
        }
        buffer.data = data;
        true
    }
}

fn paste_created_now() -> i64 {
    Timestamp::now().as_second()
}

enum PasteNotification {
    Changed,
    Deleted,
}

fn paste_fire_event(core: &CoreState, kind: PasteNotification, buffer_name: &[u8]) {
    let mut payload = NotificationData::new();
    payload.set(b"paste_buffer", buffer_name);
    let notification = match kind {
        PasteNotification::Changed => Notification::PasteBufferChanged(payload),
        PasteNotification::Deleted => Notification::PasteBufferDeleted(payload),
    };
    Events::new(core).fire(notification);
}

pub(crate) fn paste_buffers(core: &CoreState) -> Vec<PasteBuffer> {
    core.with_paste_store(|store| store.snapshots())
}

pub(crate) fn paste_get(core: &CoreState, name: &[u8]) -> Option<PasteBuffer> {
    core.with_paste_store(|store| store.snapshot(c_string_bytes(name)))
}

pub(crate) fn paste_get_top(core: &CoreState) -> Option<PasteBuffer> {
    core.with_paste_store(|store| store.top())
}

pub fn paste_is_empty(core: &CoreState) -> bool {
    core.with_paste_store(|store| {
        store
            .order
            .is_empty()
    })
}

pub(crate) fn paste_free_bytes(core: &CoreState, name: &[u8], expected_order: u32) -> bool {
    let exists = core.with_paste_store(|store| {
        store
            .buffers
            .get(name)
            .is_some_and(|buffer| buffer.order == expected_order)
    });
    if !exists {
        return false;
    }
    // C fires deletion while the old buffer is still indexed. End the store
    // borrow first so event callbacks may safely look it up.
    paste_fire_event(core, PasteNotification::Deleted, name);
    core.with_paste_store(|store| {
        store
            .remove(name, expected_order)
            .is_some()
    })
}

pub(crate) fn paste_add_bytes(core: &CoreState, prefix: Option<&[u8]>, data: Vec<u8>) {
    if data.is_empty() {
        return;
    }
    let limit = core
        .options(crate::config::options::OptionOwner::Global)
        .number(b"buffer-limit") as u32;
    let evictions = core.with_paste_store(|store| store.oldest_automatic(limit));
    for (name, order) in evictions {
        paste_free_bytes(core, &name, order);
    }
    let prefix = match prefix {
        Some(prefix) => c_string_bytes(prefix),
        None => b"buffer",
    };
    let buffer_name = core.with_paste_store(|store| {
        let name = store.next_automatic_name(prefix);
        let order = store.next_order();
        store.automatic_count += 1;
        let buffer = PasteBuffer {
            data,
            name,
            created: paste_created_now(),
            automatic: true,
            order,
        };
        let changed_name = buffer
            .name
            .clone();
        store.insert(buffer);
        changed_name
    });
    paste_fire_event(core, PasteNotification::Changed, &buffer_name);
}

pub(crate) fn paste_rename_bytes(
    core: &CoreState,
    old_name: &[u8],
    new_name: &[u8],
) -> crate::error::Result<()> {
    let old_name = c_string_bytes(old_name);
    let new_name = c_string_bytes(new_name);
    if old_name.is_empty() {
        return Err(ServerError::PasteBufferMissing {
            lookup: PasteBufferLookup::Top,
        }
        .into());
    }
    if new_name.is_empty() {
        return Err(ServerError::PasteBufferNewNameEmpty.into());
    }
    let Some(cleaned_name) = clean_name(core.utf8(), new_name, false) else {
        return Err(ServerError::PasteBufferNameInvalid {
            name: BString::from(new_name),
        }
        .into());
    };
    let Some(old) = core.with_paste_store(|store| store.snapshot(old_name)) else {
        return Err(ServerError::PasteBufferMissing {
            lookup: PasteBufferLookup::Named(BString::from(old_name)),
        }
        .into());
    };
    if old.name == cleaned_name {
        return Ok(());
    }
    if let Some(replaced) = core.with_paste_store(|store| store.snapshot(&cleaned_name)) {
        paste_free_bytes(core, replaced.name(), replaced.order());
    }
    let renamed = core.with_paste_store(|store| store.rename(old_name, cleaned_name.clone(), old.order()));
    if !renamed {
        return Err(ServerError::PasteBufferMissing {
            lookup: PasteBufferLookup::Named(BString::from(old_name)),
        }
        .into());
    }
    paste_fire_event(core, PasteNotification::Deleted, old_name);
    paste_fire_event(core, PasteNotification::Changed, &cleaned_name);
    Ok(())
}

pub(crate) fn paste_set_bytes(core: &CoreState, data: Vec<u8>, name: Option<&[u8]>) -> crate::error::Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    let Some(name) = name.map(c_string_bytes) else {
        paste_add_bytes(core, None, data);
        return Ok(());
    };
    if name.is_empty() {
        return Err(ServerError::PasteBufferNameEmpty.into());
    }
    let Some(cleaned_name) = clean_name(core.utf8(), name, false) else {
        return Err(ServerError::PasteBufferNameInvalid {
            name: BString::from(name),
        }
        .into());
    };
    let buffer = core.with_paste_store(|store| PasteBuffer {
        data,
        name: cleaned_name.clone(),
        created: paste_created_now(),
        automatic: false,
        order: store.next_order(),
    });
    if let Some(old) = core.with_paste_store(|store| store.snapshot(&cleaned_name)) {
        paste_free_bytes(core, old.name(), old.order());
    }
    core.with_paste_store(|store| store.insert(buffer));
    paste_fire_event(core, PasteNotification::Changed, &cleaned_name);
    Ok(())
}

pub(crate) fn paste_replace_bytes(core: &CoreState, name: &[u8], expected_order: u32, data: Vec<u8>) -> bool {
    let replaced = core.with_paste_store(|store| store.replace(name, expected_order, data));
    if replaced {
        paste_fire_event(core, PasteNotification::Changed, name);
    }
    replaced
}

/// Escaped bytes a sample shows before it is cut short.
const SAMPLE_WIDTH: usize = 200;

/// What a cut sample ends with, in place of the escaped bytes at the cut.
const SAMPLE_ELLIPSIS: &[u8] = b"...";

#[cfg(test)]
mod tests {
    mod errors {
        use super::super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_client::ClientFlags;
        use crate::command::cmd::CmdList;
        use crate::command::cmd_queue::{QueueState, QueueStateFlags, cmdq_get_command, cmdq_next};
        use crate::error::Message;
        use std::rc::Rc;

        /// Given rejected names, when buffer commands run, then control replies retain the original error bytes.
        #[test]
        fn command_messages_keep_bytes() {
            run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                core.global_options()
                    .borrow_mut()
                    .set_default(&core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                paste_set_bytes(&core, b"original".to_vec(), Some(b"named")).unwrap();
                let client = crate::control::test_support::queued_client(&core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
                let root = core.shared_state();
                let mut driver = RoleDriver::start(core).unwrap();
                for (command, expected) in [
                    (b"set-buffer -b '' data".as_slice(), b"empty buffer name".as_slice()),
                    (b"set-buffer -b raw-\\377 data", b"invalid buffer name: raw-\xff"),
                    (b"set-buffer -b named -n ''", b"new name is empty"),
                    (b"set-buffer -b named -n raw-\\376", b"invalid buffer name: raw-\xfe"),
                ] {
                    let commands = CmdList::parse(&root, command, None)
                        .unwrap_or_else(|error| panic!("buffer command: {:?}", error.message()));
                    let state = Rc::new(QueueState::new(&root, None, None, QueueStateFlags::NO_HOOKS));
                    root.command_queues()
                        .append(Some(client), cmdq_get_command(commands, Some(state)));

                    cmdq_next(Some(client), &mut driver.io_context());

                    let replies = crate::control::test_support::replies(&root, client);
                    assert!(
                        replies
                            .iter()
                            .any(|line| line == expected),
                        "{command:?}: {replies:?}"
                    );
                    let buffer = paste_get(&root, b"named").unwrap();
                    assert_eq!(buffer.data(), b"original");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given missing buffers and C-string input, when renaming, then lookup wording and NUL truncation stay intact.
        #[test]
        fn lookup_messages_keep_bytes() {
            let core = crate::app::core::test_support::test_core();
            for (old_name, expected) in [
                (b"".as_slice(), b"no buffer".as_slice()),
                (b"missing-\xff", b"no buffer missing-\xff"),
                (b"missing\0suffix", b"no buffer missing"),
            ] {
                let error = paste_rename_bytes(&core, old_name, b"new").unwrap_err();
                assert_eq!(
                    error
                        .message()
                        .as_slice(),
                    expected
                );
            }
            assert!(paste_set_bytes(&core, Vec::new(), Some(b"")).is_ok());
            assert!(paste_is_empty(&core));
        }
    }

    mod clock {
        use super::super::*;

        /// Given the wall clock, when a paste timestamp is created, then it retains whole epoch seconds.
        #[test]
        fn creation_time_uses_wall_clock_seconds() {
            // Given
            let before = Timestamp::now().as_second();
            // When
            let sampled = paste_created_now();
            let after = Timestamp::now().as_second();
            // Then
            assert!((before..=after).contains(&sampled), "timestamp {sampled} outside {before}..={after}");
        }
    }

    mod store {
        use super::super::*;

        fn buffer(name: &[u8], order: u32, automatic: bool) -> PasteBuffer {
            PasteBuffer {
                data: vec![order as u8],
                name: name.into(),
                created: 0,
                automatic,
                order,
            }
        }

        #[test]
        fn snapshots_follow_newest_first_order_without_storing_pointers() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"older", 4, false));
            store.insert(buffer(b"newer", 9, false));

            let names: Vec<_> = store
                .snapshots()
                .into_iter()
                .map(|buffer| buffer.name)
                .collect();
            assert_eq!(names, [BString::from("newer"), BString::from("older")]);
        }

        #[test]
        fn automatic_names_skip_existing_buffers_and_keep_the_serial_rule() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"buffer0", 0, false));

            assert_eq!(store.next_automatic_name(b"buffer"), BString::from("buffer1"));
            assert_eq!(store.next_index, 2);
        }

        #[test]
        fn limit_evicts_the_oldest_automatic_buffer_only() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"old-auto", 0, true));
            store.insert(buffer(b"manual", 1, false));
            store.insert(buffer(b"new-auto", 2, true));
            store.automatic_count = 2;

            assert_eq!(store.oldest_automatic(2), [(BString::from("old-auto"), 0)]);
        }

        #[test]
        fn rename_preserves_order_and_makes_an_automatic_buffer_manual() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"buffer0", 7, true));
            store.automatic_count = 1;

            assert!(store.rename(b"buffer0", BString::from("named"), 7));
            assert_eq!(store.automatic_count, 0);
            let renamed = store
                .snapshot(b"named")
                .unwrap();
            assert_eq!(renamed.order(), 7);
            assert!(!renamed.automatic);
            assert!(
                store
                    .snapshot(b"buffer0")
                    .is_none()
            );
        }

        #[test]
        fn replace_rejects_a_stale_identity() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"named", 3, false));

            assert!(!store.replace(b"named", 2, b"stale".to_vec()));
            assert_eq!(
                store
                    .snapshot(b"named")
                    .unwrap()
                    .data(),
                &[3]
            );
            assert!(store.replace(b"named", 3, b"fresh".to_vec()));
            assert_eq!(
                store
                    .snapshot(b"named")
                    .unwrap()
                    .data(),
                b"fresh"
            );
        }
    }

    mod sample {
        //! [`super::super::PasteBuffer::sample`] against the C body it replaced.
        //!
        //! Most cases build the sample twice from the same bytes: once with the
        //! function, once with a reference that still allocates the C way and calls the
        //! same `utf8_strvis` and `strlcpy`. The two have to agree byte for byte,
        //! including where a long or heavily escaped sample is cut, so the change of
        //! owner cannot quietly change the escaped text or the cut position.

        use crate::app::log::{log_add_level, log_open};
        use crate::app::test_support::{assert_timestamped_fatal, child_log, new_run_root, run_child};

        use super::super::*;

        /// A standalone paste buffer; no buffer has to be registered with the server.
        fn buffer_over(data: &[u8]) -> PasteBuffer {
            PasteBuffer {
                data: data.to_vec(),
                name: BString::default(),
                created: 0,
                automatic: false,
                order: 0,
            }
        }

        /// Models C's escaping and byte-width cut independently of production's allocation path.
        fn reference_sample(buffer: &PasteBuffer) -> Vec<u8> {
            let width = 200;
            let len = buffer
                .data
                .len()
                .min(width);
            let utf8 = Utf8State::default();
            let mut escaped = utf8
                .strvis(&buffer.data[..len], VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL);
            if buffer
                .data
                .len()
                > width
                || escaped.len() > width
            {
                escaped.truncate(width);
                escaped.extend_from_slice(b"...");
            }
            escaped
        }

        fn sample_of(data: &[u8]) -> Vec<u8> {
            buffer_over(data)
                .sample(&Utf8State::default())
                .into_bytes()
        }

        fn assert_matches_reference(case: &str, data: &[u8]) {
            let buffer = buffer_over(data);
            let reference = reference_sample(&buffer);
            assert_eq!(sample_of(data), reference, "{case}: the sample no longer matches the C reference",);
        }

        /// Bytes whose escape crosses the width: the 200th source byte opens a
        /// multi-byte character that `utf8_strvis` cannot complete, so it is escaped
        /// octally and the cut lands inside that escape.
        fn utf8_across_the_cut() -> Vec<u8> {
            let mut data = vec![b'a'; 199];
            data.extend_from_slice("ééé".as_bytes());
            data
        }

        #[test]
        fn escaped_samples_match_the_c_reference() {
            for (case, data) in [
                ("one byte", vec![b'a']),
                ("nul, control and high bytes", vec![0, 1, 0x7f, 0x80, 0xff]),
                ("tab, newline and escape", b"a\tb\nc\r\x1bd".to_vec()),
                ("just below the width", vec![b'a'; 199]),
                ("exactly the width", vec![b'a'; 200]),
                ("one past the width", vec![b'a'; 201]),
                ("escapes grown past the width", vec![0xff; 60]),
                (
                    "whole multi-byte characters",
                    "→→→→→"
                        .as_bytes()
                        .to_vec(),
                ),
                ("multi-byte character across the cut", utf8_across_the_cut()),
            ] {
                assert_matches_reference(case, &data);
            }
        }

        #[test]
        fn a_sample_at_or_below_the_width_is_not_marked() {
            assert_eq!(sample_of(&vec![b'a'; 199]), vec![b'a'; 199]);
            assert_eq!(sample_of(&vec![b'a'; 200]), vec![b'a'; 200]);
        }

        #[test]
        fn a_longer_buffer_is_cut_at_the_width_and_marked() {
            let mut expected = vec![b'a'; 200];
            expected.extend_from_slice(b"...");
            assert_eq!(sample_of(&vec![b'a'; 201]), expected);
        }

        /// Escaping alone can pass the width even when the buffer does not: sixty high
        /// bytes become four octal digits each.
        #[test]
        fn an_escape_past_the_width_is_cut_at_the_same_place() {
            let sample = sample_of(&[0xff; 60]);
            let mut expected = b"\\377".repeat(50);
            expected.truncate(200);
            expected.extend_from_slice(b"...");
            assert_eq!(sample, expected);
        }

        /// The cut is a byte position, so it may fall inside an escape.
        #[test]
        fn the_cut_ignores_character_boundaries() {
            let sample = sample_of(&utf8_across_the_cut());
            let mut expected = vec![b'a'; 199];
            expected.extend_from_slice(b"\\...");
            assert_eq!(sample, expected);
        }

        /// `paste_add`, `paste_set` and the one `paste_replace` call site all refuse a
        /// zero-length buffer, so an empty sample is unreachable in the server. Asking
        /// anyway is still the old `xreallocarray` error, not a one-byte overrun and
        /// not an empty sample: a zero count ends the process under `fatalx` before
        /// any allocation.
        #[test]
        fn a_zero_length_buffer_exits_like_fatalx() {
            let run_root = new_run_root("paste-sample-zero-size");

            let output = run_child(&run_root, ZERO_ENV, ZERO_TEST);
            let log = child_log(&run_root, ZERO_LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "a zero-length sample did not exit like fatalx: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert_timestamped_fatal(&log, "fatal: xreallocarray: zero size");
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "the child finished a sample of a zero-length buffer",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the paste sample zero-size directory");
        }

        const PROCEEDED: &str = "proceeded";

        const ZERO_ENV: &str = "SOMA_PASTE_SAMPLE_ZERO_SIZE_CHILD";
        const ZERO_TEST: &str = "app::paste::tests::sample::zero_length_child";
        const ZERO_LOG_PREFIX: &str = "tmux-paste-sample-zero-";

        #[test]
        fn zero_length_child() {
            if std::env::var_os(ZERO_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"paste-sample-zero");

            let buffer = buffer_over(b"");
            let sample = buffer.sample(&Utf8State::default());

            std::fs::write(PROCEEDED, sample.as_bytes()).expect("failed to record paste sample progress");
        }
    }
}
