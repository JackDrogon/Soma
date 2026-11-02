use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::BTreeMap;

use bstr::BString;
use soma_error::error::bytes::{ByteWriter, build_bytes};
use soma_id::resolved_target::ResolvedTarget;
use soma_key::key_event::KeyEvent;
use soma_key::mouse::MouseEvent;
use soma_language::target::FindFlags;
use soma_text::c_string::c_string_bytes;

/// What the items made from one command list share: the state flags, formats
/// added for them, the key event that queued them, and the current target,
/// which a command may move for the ones after it.
///
/// Items and callers that extend the state's lifetime hold an `Rc`. The
/// mutable parts use interior mutability.
/// Mirrors tmux's `struct cmdq_state`; mutable borrows never cross dispatch or effects.
pub struct QueueState {
    flags: QueueStateFlags,
    formats: RefCell<BTreeMap<BString, BString>>,
    // Pointer-returning handler bridges remain until their callers migrate.
    // Internal reads always finish before dispatch, hooks or client writes.
    event: RefCell<KeyEvent>,
    current: Cell<ResolvedTarget>,
    current_flags: Cell<FindFlags>,
}

bitflags::bitflags! {
    /// How the items sharing a [`QueueState`] were queued (tmux `CMDQ_STATE_*`;
    /// the bit values are tmux's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct QueueStateFlags: u32 {
        /// Queued by a repeating key binding (`CMDQ_STATE_REPEAT`).
        const REPEAT = 0x1;
        /// Queued by a control client (`CMDQ_STATE_CONTROL`).
        const CONTROL = 0x2;
        /// Its commands fire no hooks (`CMDQ_STATE_NOHOOKS`).
        const NO_HOOKS = 0x4;
    }
}

impl QueueState {
    /// Copies the execution policy shared by this command group.
    pub fn flags(&self) -> QueueStateFlags {
        self.flags
    }

    /// Borrows the group's resolved format values without copying them.
    pub fn formats(&self) -> Ref<'_, BTreeMap<BString, BString>> {
        self.formats
            .borrow()
    }

    /// Borrows the input event retained by the command group.
    pub fn event(&self) -> Ref<'_, KeyEvent> {
        self.event
            .borrow()
    }

    /// Mutably borrows the input event without retaining a borrow across dispatch.
    pub fn event_mut(&self) -> RefMut<'_, KeyEvent> {
        self.event
            .borrow_mut()
    }

    /// Stores the current target selected for later commands in the group.
    pub fn set_current(&self, current: ResolvedTarget) {
        self.current
            .set(current);
    }

    /// Copies the lookup policy associated with the current target.
    pub fn current_flags(&self) -> FindFlags {
        self.current_flags
            .get()
    }

    /// Stores lookup policy independently of the current target identities.
    pub fn set_current_flags(&self, current_flags: FindFlags) {
        self.current_flags
            .set(current_flags);
    }

    /// A copy of `event` (no key when omitted) and the caller-validated `current`.
    /// An absent target clears the current state, including its lookup flags.
    /// Port of `cmdq_new_state()`; it starts with no additional format values.
    pub fn new(current: Option<ResolvedTarget>, event: Option<&KeyEvent>, flags: QueueStateFlags) -> Self {
        let mut state = Self {
            flags,
            ..Self::default()
        };
        if let Some(event) = event {
            state.event = RefCell::new(event.clone());
        }
        if let Some(current) = current {
            state
                .current
                .set(current);
        }
        state
    }

    /// A new state with this state's event and queue flags, but fresh formats and lookup flags.
    /// The caller selects the override or stored target and validates it at the copy point.
    /// Port of `cmdq_copy_state()`; an absent validated target clears the new current state.
    pub fn copy(&self, current: Option<ResolvedTarget>) -> Self {
        let event = self
            .event
            .borrow()
            .clone();
        Self::new(current, Some(&event), self.flags)
    }

    /// Copies current identities and index without validating them or carrying lookup flags.
    pub fn current_target(&self) -> ResolvedTarget {
        self.current
            .get()
    }

    /// Copies the mouse report before target selection can re-enter queue machinery.
    pub fn mouse_event(&self) -> MouseEvent {
        self.event
            .borrow()
            .m
    }

    /// Adds one format value to the command queue state.
    ///
    /// The value is assembled in full before the state is borrowed, the way
    /// `xvasprintf` produced it before `format_add`.
    /// Builds a NUL-truncated format value before borrowing the shared map.
    /// Port of `cmdq_add_format()`; replaces any value under the same byte key.
    pub fn add_format(&self, key: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let mut value = build_bytes(build);
        value.truncate(c_string_bytes(&value).len());
        let value = BString::from(value);
        let key = BString::from(c_string_bytes(key));
        self.formats
            .borrow_mut()
            .insert(key, value);
    }

    /// Merges resolved byte entries into the shared map; later entries replace matching keys.
    /// Port of `cmdq_add_formats()`; resolving or cloning tree values belongs to the caller.
    pub fn add_format_entries(&self, entries: impl IntoIterator<Item = (BString, BString)>) {
        self.formats
            .borrow_mut()
            .extend(entries);
    }
}

impl Default for QueueState {
    /// Creates an empty shared context with no input key, formats or current target.
    /// Matches `cmdq_new_state()` without caller-supplied event or target values.
    fn default() -> Self {
        Self {
            flags: QueueStateFlags::empty(),
            formats: RefCell::new(BTreeMap::new()),
            event: RefCell::new(KeyEvent::default()),
            current: Cell::new(ResolvedTarget::EMPTY),
            current_flags: Cell::new(FindFlags::empty()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    mod add_format_tests {
        use super::super::*;
        use super::Rc;
        fn stored_value(state: &QueueState, key: &[u8]) -> Option<Vec<u8>> {
            state
                .formats
                .borrow()
                .iter()
                .find_map(|(stored_key, value)| (stored_key.as_slice() == key).then(|| value.to_vec()))
        }

        /// Given empty formats, when a value is built, then the state stays unborrowed until insertion.
        #[test]
        fn cmdq_add_format_builds_the_value_before_borrowing_the_state() {
            // Given
            let state = Rc::new(QueueState::default());
            assert!(
                state
                    .formats
                    .borrow()
                    .is_empty()
            );
            // When
            state.add_format(b"cmdq_add_format_test_key", |value| {
                assert!(
                    state
                        .formats
                        .borrow()
                        .is_empty(),
                    "the state must not be borrowed or changed until the value is built",
                );
                value.bytes(b"payload");
            });
            // Then
            assert_eq!(stored_value(&state, b"cmdq_add_format_test_key"), Some(b"payload".to_vec()),);
        }

        /// Given raw bytes and embedded NULs, when formats are added, then bytes before the first NUL are kept.
        #[test]
        fn cmdq_add_format_keeps_raw_bytes_and_stops_at_the_first_nul() {
            // Given
            let state = Rc::new(QueueState::default());
            // When
            state.add_format(b"cmdq_add_format_raw", |value| value.bytes(b"raw \xff\xfe"));
            state.add_format(b"cmdq_add_format_nul", |value| value.bytes(b"visible\0hidden"));
            // Then
            assert_eq!(stored_value(&state, b"cmdq_add_format_raw"), Some(b"raw \xff\xfe".to_vec()),);
            assert_eq!(stored_value(&state, b"cmdq_add_format_nul"), Some(b"visible".to_vec()),);
        }

        /// Given two format keys, when one is added again, then its value changes without duplicating the key.
        #[test]
        fn later_format_entries_replace_matching_keys() {
            // Given
            let state = Rc::new(QueueState::default());
            state.add_format(b"cmdq_add_format_first", |value| value.bytes(b"one"));
            state.add_format(b"cmdq_add_format_second", |value| value.bytes(b"two"));
            // When
            state.add_format(b"cmdq_add_format_first", |value| value.bytes(b"updated"));
            // Then
            assert_eq!(
                state
                    .formats
                    .borrow()
                    .len(),
                2
            );
            assert_eq!(stored_value(&state, b"cmdq_add_format_first"), Some(b"updated".to_vec()),);
            assert_eq!(stored_value(&state, b"cmdq_add_format_second"), Some(b"two".to_vec()),);
        }
    }

    #[test]
    fn absent_and_zeroed_targets_remain_distinct_and_copy_clears_lookup_flags() {
        use super::*;

        let cleared = QueueState::default();
        assert_eq!(cleared.current_target(), ResolvedTarget::EMPTY);
        let state = QueueState::new(Some(ResolvedTarget::ZEROED), None, QueueStateFlags::REPEAT);
        assert_eq!(state.current_target(), ResolvedTarget::ZEROED);
        state
            .current_flags
            .set(FindFlags::QUIET);
        let copied = state.copy(Some(state.current_target()));
        assert_eq!(copied.current_target(), ResolvedTarget::ZEROED);
        assert_eq!(
            copied
                .current_flags
                .get(),
            FindFlags::empty()
        );
        assert_eq!(
            state
                .current_flags
                .get(),
            FindFlags::QUIET
        );
        let cleared = state.copy(None);
        assert_eq!(cleared.current_target(), ResolvedTarget::EMPTY);
        assert_eq!(
            cleared
                .current_flags
                .get(),
            FindFlags::empty()
        );
    }

    #[test]
    fn later_resolved_entries_replace_matching_byte_keys() {
        use super::*;

        let state = QueueState::default();
        state.add_format(b"shared", |value| value.bytes(b"old"));
        state.add_format_entries([
            (BString::from(b"shared"), BString::from(b"first")),
            (BString::from(b"raw-\xff"), BString::from(b"value-\xfe")),
            (BString::from(b"shared"), BString::from(b"last")),
        ]);
        let formats = state
            .formats
            .borrow();
        assert_eq!(formats.len(), 2);
        assert_eq!(formats.get(b"shared".as_slice()), Some(&BString::from(b"last")));
        assert_eq!(formats.get(b"raw-\xff".as_slice()), Some(&BString::from(b"value-\xfe")));
    }

    mod copy_snapshots {
        use std::rc::Rc;

        use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
        use soma_key::key::Key;
        use soma_slots::slot_map::SlotMap;

        use super::super::*;

        /// Two full targets in one window link, as a split window's two panes give.
        fn targets() -> [ResolvedTarget; 2] {
            let session = SlotMap::<SessionKey, _>::new().insert(());
            let winlink = SlotMap::<WinLinkKey, _>::new().insert(());
            let window = SlotMap::<WindowKey, _>::new().insert(());
            let mut panes = SlotMap::<PaneKey, _>::new();
            [panes.insert(()), panes.insert(())].map(|pane| ResolvedTarget {
                session: Some(session),
                winlink: Some(winlink),
                window: Some(window),
                pane: Some(pane),
                index: Some(7),
            })
        }

        #[test]
        fn copying_snapshots_current_and_event_but_starts_with_fresh_formats() {
            let [current, override_current] = targets();
            let event = KeyEvent {
                client: Some(SlotMap::<ClientKey, _>::new().insert(())),
                key: Key::from_char('x'),
                m: MouseEvent {
                    valid: true,
                    x: 13,
                    y: 5,
                    ..MouseEvent::default()
                },
                bytes: Rc::from(b"raw-\xff\0bytes".as_slice()),
            };
            let flags = QueueStateFlags::REPEAT | QueueStateFlags::CONTROL | QueueStateFlags::NO_HOOKS;
            let state = QueueState::new(Some(current), Some(&event), flags);
            state.add_format(b"original", |value| value.bytes(b"not-copied"));
            assert_eq!(Rc::strong_count(&event.bytes), 2);

            for (requested, expected) in [(None, current), (Some(&override_current), override_current)] {
                // An exclusive formats borrow makes even reading the source map observable.
                let formats = state
                    .formats
                    .borrow_mut();
                let selected = match requested {
                    Some(target) => *target,
                    None => state.current_target(),
                };
                let copied = state.copy(Some(selected));
                drop(formats);
                assert_eq!(copied.current_target(), expected);
                assert_eq!(copied.current_flags(), FindFlags::empty());
                assert_eq!(copied.flags(), flags);
                assert_eq!(*copied.event(), event);
                assert!(Rc::ptr_eq(
                    &copied
                        .event()
                        .bytes,
                    &event.bytes
                ));
                assert_eq!(Rc::strong_count(&event.bytes), 3, "copy retains one byte owner");
                assert!(
                    copied
                        .formats()
                        .is_empty()
                );
                copied.add_format(b"copy-only", |value| value.bytes(b"independent"));
                assert!(
                    !state
                        .formats()
                        .contains_key(b"copy-only".as_slice())
                );
            }
            assert_eq!(Rc::strong_count(&event.bytes), 2);

            let copied = state.copy(Some(state.current_target()));
            state.set_current(override_current);
            state
                .event_mut()
                .key = Key::from_char('y');
            state
                .event_mut()
                .m
                .x = 99;
            assert_eq!(copied.current_target(), current);
            assert_eq!(*copied.event(), event);
            assert_eq!(
                state
                    .formats()
                    .len(),
                1
            );
        }
    }
}
