use std::cell::{Cell, RefCell};
use std::mem;

use bstr::BString;
use soma_kernel::error::{Error, Message};
use soma_kernel::queue_item::QueueItemId;
use soma_text::c_string::c_string_bytes;

/// Config loading state owned by one client or server role root.
/// Replaces tmux's `cfg_*` globals with ordered causes, startup files and a single waiting queue item.
/// Completion is one-way; causes remain stored until a consumer can display them.
pub struct ConfigState {
    started: Cell<bool>,
    finished: Cell<bool>,
    causes: RefCell<Vec<BString>>,
    wait_item: Cell<Option<QueueItemId>>,
    quiet: Cell<bool>,
    files: RefCell<Vec<BString>>,
}

impl ConfigState {
    /// Starts unfinished and quiet, with no queued wait, files or diagnostic causes.
    pub fn new() -> Self {
        Self {
            started: Cell::new(false),
            finished: Cell::new(false),
            causes: RefCell::new(Vec::new()),
            wait_item: Cell::new(None),
            quiet: Cell::new(true),
            files: RefCell::new(Vec::new()),
        }
    }

    /// Whether the one-way startup completion transition has occurred.
    pub fn is_finished(&self) -> bool {
        self.finished
            .get()
    }

    /// Marks loading started and reports whether this call performed the first transition.
    pub fn mark_started(&self) -> bool {
        !self
            .started
            .replace(true)
    }

    /// Marks startup complete and reports whether this call performed the first completion transition.
    pub fn mark_finished(&self) -> bool {
        !self
            .finished
            .replace(true)
    }

    /// Whether startup loading suppresses missing-file diagnostics, not syntax errors.
    pub fn quiet(&self) -> bool {
        self.quiet
            .get()
    }

    /// Sets the missing-file diagnostic policy before subsequent startup file loads.
    pub fn set_quiet(&self, quiet: bool) {
        self.quiet
            .set(quiet);
    }

    /// Takes ownership of the startup path list in load order; does not start loading it.
    pub fn replace_files(&self, files: Vec<BString>) {
        *self
            .files
            .borrow_mut() = files;
    }

    /// Copies startup paths in configured load order so file parsing runs outside the state borrow.
    pub fn files(&self) -> Vec<BString> {
        self.files
            .borrow()
            .clone()
    }

    /// Stores the current initial client's barrier identity without executing queue work.
    pub fn set_wait_item(&self, item: QueueItemId) {
        self.wait_item
            .set(Some(item));
    }

    /// Removes the initial client's wait identity so completion can resume it at most once.
    pub fn take_wait_item(&self) -> Option<QueueItemId> {
        self.wait_item
            .take()
    }

    /// Appends an owned error in encounter order after enforcing the first-NUL message boundary.
    pub fn push_cause(&self, mut cause: Vec<u8>) {
        cause.truncate(c_string_bytes(&cause).len());
        self.causes
            .borrow_mut()
            .push(BString::from(cause));
    }

    /// Records one config load error to be shown later.
    ///
    /// The whole message is assembled before it is stored, the way `xvasprintf`
    /// produced it, and it ends at its first NUL because every sink below reads it
    /// as a C string. Causes stay in the order they happened and are released only
    /// by the code that shows them.
    /// Port of `cfg_add_cause()`; does not immediately write to a client or pane.
    pub fn add_cause(&self, error: &Error) {
        self.push_cause(error.message());
    }

    /// Checks for deferred diagnostics without consuming them or choosing a display target.
    pub fn has_causes(&self) -> bool {
        !self
            .causes
            .borrow()
            .is_empty()
    }

    /// Transfers all pending causes in encounter order, leaving the shared diagnostic list empty.
    pub fn take_causes(&self) -> Vec<BString> {
        mem::take(
            &mut *self
                .causes
                .borrow_mut(),
        )
    }
}

impl Default for ConfigState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use soma_kernel::error::ConfigError;
    use soma_kernel::error::bytes::{ByteWriter, build_bytes};

    use super::*;

    /// Copies the data fixture's causes without consuming or changing their allocation.
    fn stored_causes(state: &ConfigState) -> Vec<Vec<u8>> {
        let causes = state
            .causes
            .borrow();
        causes
            .iter()
            .map(|cause| cause.to_vec())
            .collect()
    }

    fn record_cause(state: &ConfigState, build: impl FnOnce(&mut ByteWriter)) {
        state.push_cause(build_bytes(build));
    }

    /// Typed errors need only config state; recording preserves their order, raw bytes and NUL boundary.
    #[test]
    fn state_records_errors_without_a_role_root() {
        let state = ConfigState::new();
        for name in [b"first-\xff\0hidden".as_slice(), b"second-\xfe"] {
            let error = Error::from(ConfigError::OptionInvalid {
                name: BString::from(name),
            });
            state.add_cause(&error);
        }
        assert_eq!(
            state.take_causes(),
            [BString::from(b"invalid option: first-\xff"), BString::from(b"invalid option: second-\xfe")]
        );
    }

    mod cause_growth {
        use super::*;

        /// Given many raw causes, when recorded, then growth preserves their order and NUL boundary.
        #[test]
        fn growth_keeps_complete_messages() {
            let state = ConfigState::new();
            let mut expected = Vec::new();
            for number in 0..257 {
                record_cause(&state, |cause| {
                    write!(cause, "{number}:");
                    cause.bytes(b"\xff\0hidden");
                });
                let mut cause = format!("{number}:").into_bytes();
                cause.push(0xff);
                expected.push(cause);
            }
            assert_eq!(stored_causes(&state), expected);
        }
    }

    mod startup_completion {
        use super::*;

        /// Taking the barrier identity neither completes startup nor returns the same identity twice.
        #[test]
        fn taking_startup_wait_consumes_only_its_identity() {
            use std::num;
            let state = ConfigState::new();
            let item = QueueItemId::from_raw(num::NonZeroU64::new(1).unwrap());
            assert_eq!(state.take_wait_item(), None);
            state.set_wait_item(item);
            assert_eq!(state.take_wait_item(), Some(item));
            assert_eq!(state.take_wait_item(), None);
            assert!(!state.is_finished());
        }
    }

    #[test]
    fn order_and_raw_bytes_preserved() {
        let state = ConfigState::new();
        record_cause(&state, |cause| cause.bytes(b"/etc/tmux.conf:1: unknown command"));
        record_cause(&state, |cause| cause.bytes(b"second \xff\xfe"));
        record_cause(&state, |cause| cause.bytes(b"third"));
        assert_eq!(
            stored_causes(&state),
            vec![b"/etc/tmux.conf:1: unknown command".to_vec(), b"second \xff\xfe".to_vec(), b"third".to_vec()]
        );
    }

    /// C string consumers observe only the bytes before the first NUL.
    #[test]
    fn a_cause_ends_at_its_first_nul() {
        let state = ConfigState::new();
        record_cause(&state, |cause| cause.bytes(b"visible\0hidden"));
        assert_eq!(stored_causes(&state), vec![b"visible".to_vec()]);
    }

    /// Consuming the list releases every cause, so none can be shown twice.
    #[test]
    fn printing_causes_releases_all_of_them() {
        let state = ConfigState::new();
        record_cause(&state, |cause| cause.bytes(b"first"));
        record_cause(&state, |cause| cause.bytes(b"second"));
        drop(state.take_causes());
        assert!(stored_causes(&state).is_empty(), "printed causes were left in the list");
    }

    /// Given a long cause, when recorded, then the complete message reaches the list.
    #[test]
    fn long_causes_reach_the_list() {
        let state = ConfigState::new();
        let message = vec![b'x'; 6151];
        record_cause(&state, |cause| cause.bytes(&message));
        assert_eq!(stored_causes(&state), vec![message], "the cause did not reach the list");
    }

    /// Given a full cause list, when another cause is recorded, then it grows without dropping a cause.
    #[test]
    fn full_list_grows() {
        let state = ConfigState::new();
        record_cause(&state, |cause| cause.bytes(b"0"));
        let fill_to = state
            .causes
            .borrow()
            .capacity();
        while stored_causes(&state).len() < fill_to {
            let label = stored_causes(&state)
                .len()
                .to_string();
            record_cause(&state, |cause| cause.bytes(label.as_bytes()));
        }
        record_cause(&state, |cause| cause.bytes(b"next"));
        assert_eq!(stored_causes(&state).len(), fill_to + 1, "the new cause did not reach the list");
    }
}
