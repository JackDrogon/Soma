use std::ops::Bound;

use bstr::{BStr, BString};
use jiff::Timestamp;
use rustix::termios::Termios;

use super::SessionInit;
use crate::config::options::{OptionOwner, OptionStore};
use crate::kernel::environment::Environment;
use crate::kernel::model_key::{SessionKey, WinLinkKey};
use crate::kernel::mux_id::SessionId;
use crate::mux::window::{WinLink, WinLinkMap, WinLinkStack};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::DeadlineDispatchOrder;

/// Wall-clock samples for session creation, attachment and activity, retaining subsecond ordering.
/// Replaces the `struct timeval` fields in tmux's `struct session`; lock scheduling is separate.
pub type SessionTime = Timestamp;

/// Session identity, owned options/environment and index-ordered window links.
/// Mirrors `struct session`; registry keys identify links without owning their windows.
/// Current/history keys may still address old links while group synchronization rebuilds the map.
pub struct Session {
    id: SessionId,
    key: Option<SessionKey>,
    name: BString,
    cwd: Option<BString>,
    creation_time: SessionTime,
    last_attached_time: SessionTime,
    activity_time: SessionTime,
    lock_deadline_order: Option<DeadlineDispatchOrder>,
    curw: Option<WinLinkKey>,
    lastw: WinLinkStack,
    windows: WinLinkMap,
    /// Cached status placement: -1 disabled, 0 top, 1 bottom.
    statusat: i32,
    /// Number of terminal rows reserved for session status.
    statuslines: u32,
    options: Box<OptionStore>,
    flags: SessionFlags,
    attached: u32,
    tio: Option<Termios>,
    environ: Box<Environment>,
}

bitflags::bitflags! {
    /// Session alert state, matching the fixed tmux session flag bits.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct SessionFlags: i32 {
        const ALERTED = 0x1;
    }
}

impl Session {
    /// Installs the preallocated lock dispatch rank before lock scheduling begins.
    pub(in crate::mux) fn initialize_lock(&mut self, order: DeadlineDispatchOrder) {
        self.lock_deadline_order = Some(order);
    }

    /// Stable lock dispatch rank, absent until creation installs it.
    pub(super) fn lock_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.lock_deadline_order
    }

    /// Records wall-clock attach time at the existing sampling point.
    pub fn set_attached_time(&mut self) {
        self.last_attached_time = SessionTime::now();
    }

    /// Returns the stored current-winlink key without checking whether it still resolves.
    #[inline]
    pub fn current_key(&self) -> Option<WinLinkKey> {
        self.curw
    }

    /// Names this registered session as the start of an option lookup.
    ///
    /// # Panics
    /// Panics before registry identity has been bound.
    pub fn option_owner(&self) -> OptionOwner {
        OptionOwner::Session(
            self.key
                .expect("registered session has no model key"),
        )
    }

    /// Assigns the current winlink without selection side effects.
    #[inline]
    pub fn assign_current(&mut self, winlink: Option<&WinLink>) {
        self.curw = winlink.and_then(WinLink::key);
    }

    /// Returns the stored previous-winlink key without checking whether it still resolves.
    #[inline]
    pub fn last_link_key(&self) -> Option<WinLinkKey> {
        self.lastw
            .first()
            .copied()
    }
    /// Materializes resolved identity and owned inputs; registration, status and activity remain caller phases.
    /// Ports the owned-state portion of `session_create()` with the caller's creation sample.
    pub(crate) fn create(
        init: SessionInit<'_>,
        id: SessionId,
        name: BString,
        creation_time: SessionTime,
    ) -> Self {
        Self {
            cwd: init
                .cwd
                .map(|cwd| BString::from(c_string_bytes(cwd))),
            tio: init.termios,
            id,
            name,
            creation_time,
            ..Self::with_components(init.environment, init.options)
        }
    }

    /// Initializes unregistered, windowless state by taking ownership of the supplied components.
    /// Keeps `session_create()`'s zero state without allocating options just to replace them.
    fn with_components(environ: Box<Environment>, options: Box<OptionStore>) -> Self {
        Self {
            id: SessionId::new(0),
            key: None,
            name: BString::default(),
            cwd: None,
            creation_time: SessionTime::default(),
            last_attached_time: SessionTime::default(),
            activity_time: SessionTime::default(),
            lock_deadline_order: None,
            curw: None,
            lastw: WinLinkStack::new(),
            windows: WinLinkMap::new(),
            statusat: 0,
            statuslines: 0,
            options,
            flags: SessionFlags::empty(),
            attached: 0,
            tio: None,
            environ,
        }
    }

    /// Non-owning registry identity; absent before registration.
    pub fn key(&self) -> Option<SessionKey> {
        self.key
    }

    /// Binds registry identity without indexing the session or firing notifications.
    pub(crate) fn bind_key(&mut self, key: SessionKey) {
        self.key = Some(key);
    }

    /// Borrowed session-name bytes, without requiring UTF-8.
    pub fn name(&self) -> &BStr {
        self.name
            .as_ref()
    }

    /// Replaces an already validated name; registry indexing and notifications belong to the caller.
    pub fn rename(&mut self, name: BString) {
        self.name = name;
    }

    /// User-visible numeric identity, independent of the generational registry key.
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// Window links ordered by this session's numeric indexes; keys do not pin windows.
    pub fn windows(&self) -> &WinLinkMap {
        &self.windows
    }

    /// Finds the next unused window index, cycling from the signed limit to zero.
    /// The starting index must be nonnegative; a full cycle with no free slot returns `None`.
    pub(crate) fn next_free_window_index(&self, start_index: i32) -> Option<i32> {
        let mut index = start_index;
        loop {
            if !self
                .windows
                .contains_key(&index)
            {
                return Some(index);
            }
            index = if index == i32::MAX { 0 } else { index + 1 };
            if index == start_index {
                return None;
            }
        }
    }

    /// Lends index membership for registry commits; callers keep link indexes and ownership counts paired.
    pub fn windows_mut(&mut self) -> &mut WinLinkMap {
        &mut self.windows
    }

    /// Assigns the current key without selection, history or redraw effects.
    pub fn set_current_key(&mut self, key: Option<WinLinkKey>) {
        self.curw = key;
    }

    /// Most-recent-first link history, which may retain detached links until teardown.
    pub fn last_windows(&self) -> &WinLinkStack {
        &self.lastw
    }

    /// Lends MRU history for commits that also maintain each link's `VISITED` bit.
    pub(crate) fn last_windows_mut(&mut self) -> &mut WinLinkStack {
        &mut self.lastw
    }

    /// Attached-client count from the most recent attachment recount.
    pub fn attached(&self) -> u32 {
        self.attached
    }

    /// Starts an attachment recount before visiting this session's clients.
    pub fn reset_attached(&mut self) {
        self.attached = 0;
    }

    /// Counts one attached client during the current recount; does not sample attachment time.
    pub fn note_attached_client(&mut self) {
        self.attached += 1;
    }

    /// Last recorded wall-clock activity sample, used independently of lock scheduling.
    pub fn activity_time(&self) -> SessionTime {
        self.activity_time
    }

    /// Commits the caller's sampling point without resynchronizing the lock deadline.
    pub(crate) fn touch_activity(&mut self, time: SessionTime) {
        self.activity_time = time;
    }

    /// Session-owned child-environment overlay, borrowed for this model access.
    pub fn environ(&self) -> &Environment {
        &self.environ
    }

    /// Lends the child-environment overlay without modifying the process environment.
    pub fn environ_mut(&mut self) -> &mut Environment {
        &mut self.environ
    }

    /// Takes ownership of a replacement child-environment overlay, dropping the previous overlay here.
    pub fn replace_environ(&mut self, environ: Box<Environment>) {
        self.environ = environ;
    }

    /// Session-local option storage; inherited resolution belongs to the option view.
    pub fn options(&self) -> &OptionStore {
        &self.options
    }

    /// Lends local options for mutation; option propagation remains the caller's responsibility.
    pub fn options_mut(&mut self) -> &mut OptionStore {
        &mut self.options
    }

    /// Terminal rows reserved for status by the last geometry calculation.
    pub fn status_lines(&self) -> u32 {
        self.statuslines
    }

    /// Cached status placement: -1 disabled, 0 top, 1 bottom; not a terminal row coordinate.
    pub fn status_at(&self) -> i32 {
        self.statusat
    }

    /// Commits reserved status rows and placement together; does not resize or redraw clients.
    pub fn set_status_geometry(&mut self, lines: u32, at: i32) {
        self.statuslines = lines;
        self.statusat = at;
    }

    /// Borrowed child working-directory bytes, absent when no directory was supplied.
    pub fn cwd(&self) -> Option<&BStr> {
        self.cwd
            .as_ref()
            .map(AsRef::as_ref)
    }

    /// Takes ownership of already prepared working-directory bytes; does not change the server directory.
    pub fn set_cwd(&mut self, cwd: BString) {
        self.cwd = Some(cwd);
    }

    /// Wall-clock creation sample retained for age and ordering queries.
    pub fn creation_time(&self) -> SessionTime {
        self.creation_time
    }

    /// Registration and status initialization precede the existing creation sampling point.
    pub(crate) fn record_creation_time(&mut self, time: SessionTime) {
        self.creation_time = time;
    }

    /// Last wall-clock attach sample, or the initial timestamp before the first attachment.
    pub fn last_attached_time(&self) -> SessionTime {
        self.last_attached_time
    }

    /// Borrowed terminal settings captured at creation, absent when none were supplied.
    pub fn tio(&self) -> Option<&Termios> {
        self.tio
            .as_ref()
    }
    /// Marks the session alerted, reporting whether it was not already (C `SESSION_ALERTED`).
    pub(crate) fn mark_alerted(&mut self) -> bool {
        if self
            .flags
            .contains(SessionFlags::ALERTED)
        {
            return false;
        }
        self.flags
            .insert(SessionFlags::ALERTED);
        true
    }

    /// Clears only the session alert latch; individual window-link alerts remain unchanged.
    pub(crate) fn clear_alerted(&mut self) {
        self.flags
            .remove(SessionFlags::ALERTED);
    }
    /// Non-owning link keys in ascending session-index order, borrowing the map for iteration.
    pub fn winlink_keys(&self) -> impl DoubleEndedIterator<Item = WinLinkKey> + '_ {
        self.windows()
            .values()
            .copied()
    }

    /// Finds a mapped link without resolving its registry key; absent indexes return `None`.
    /// Negative indexes are an internal error, not automatic-allocation requests.
    pub fn winlink_at_index(&self, index: i32) -> Option<WinLinkKey> {
        if index < 0 {
            crate::fatalx!("bad index");
        }
        self.windows()
            .get(&index)
            .copied()
    }

    /// Finds the next greater mapped index without wrapping or changing selection.
    /// Returns `None` at the map's upper end; registry liveness is checked by the caller.
    pub fn next_winlink_key(&self, index: i32) -> Option<WinLinkKey> {
        self.windows()
            .range((Bound::Excluded(index), Bound::Unbounded))
            .next()
            .map(|(_, &key)| key)
    }

    /// Finds the next smaller mapped index without wrapping or changing selection.
    /// Returns `None` at the map's lower end; registry liveness is checked by the caller.
    pub(crate) fn previous_winlink_key(&self, index: i32) -> Option<WinLinkKey> {
        self.windows()
            .range(..index)
            .next_back()
            .map(|(_, &key)| key)
    }
}

#[cfg(test)]
pub(super) mod tests {

    use super::{BStr, BString, OptionOwner, OptionStore, Session, SessionId, SessionTime, Termios};
    use crate::app::core::test_support::test_core;
    use crate::config::options::{OptionDef, OptionScope};
    use crate::mux::session::SessionInit;
    use crate::mux::test_support::RegisteredSession;
    use crate::platform::pty::open_pty;
    use crate::runtime::{DeadlineKind, DeadlineOwner};
    use rustix::termios::{ControlModes, InputModes, LocalModes, OutputModes, SpecialCodeIndex, tcgetattr};

    mod registration {
        use super::{DeadlineKind, DeadlineOwner, RegisteredSession};
        use crate::mux::session::Sessions;

        /// Given an armed registered session, when its fixture drops, then the deadline and storage disappear.
        #[test]
        fn dropping_a_registered_session_releases_its_deadline_and_storage() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = RegisteredSession::new(1);
            let core = fixture.shared_core();
            let mux = core.mux_borrow();
            let key = fixture.key();
            Sessions::new(mux).sync_lock(key, 30);
            assert!(fixture.is_armed(), "session lock was not armed");

            // When
            drop(fixture);

            // Then
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock),
                "lock survived drop"
            );
            mux.with_registry(|registry| {
                assert!(
                    registry
                        .session(key)
                        .is_none(),
                    "session storage survived drop"
                );
            });
        }

        /// Given detached and attached fixtures, when registered, then identity, lock order and zero pins agree.
        #[test]
        fn registered_sessions_keep_identity_and_lock_order_without_a_lifetime_pin() {
            // Given
            for attached in [0, 1] {
                let fixture = RegisteredSession::new(attached);

                // When / Then
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry(|registry| {
                        let session = registry
                            .session(fixture.key())
                            .unwrap();
                        assert_eq!(session.key(), Some(fixture.key()), "registered identity");
                        assert_eq!(session.attached(), attached, "attachment count");
                        assert!(
                            session
                                .lock_deadline_order()
                                .is_some(),
                            "missing lock order"
                        );
                        assert_eq!(registry.session_pins(fixture.key()), Some(0), "unexpected lifetime pin");
                        assert_eq!(registry.first_session_key(), None, "fixture was indexed");
                    });
            }
        }
    }

    const CONTROL_CODES: [SpecialCodeIndex; 17] = [
        SpecialCodeIndex::VINTR,
        SpecialCodeIndex::VQUIT,
        SpecialCodeIndex::VERASE,
        SpecialCodeIndex::VKILL,
        SpecialCodeIndex::VEOF,
        SpecialCodeIndex::VTIME,
        SpecialCodeIndex::VMIN,
        SpecialCodeIndex::VSWTC,
        SpecialCodeIndex::VSTART,
        SpecialCodeIndex::VSTOP,
        SpecialCodeIndex::VSUSP,
        SpecialCodeIndex::VEOL,
        SpecialCodeIndex::VREPRINT,
        SpecialCodeIndex::VDISCARD,
        SpecialCodeIndex::VWERASE,
        SpecialCodeIndex::VLNEXT,
        SpecialCodeIndex::VEOL2,
    ];

    mod links {
        use crate::app::core::test_support::test_core;
        use crate::mux::session::fixtures::register_session;
        use crate::mux::window::WinLinksMut;

        mod reverse_links {
            use super::{WinLinksMut, register_session, test_core};

            /// Given sparse session indexes, when traversing links, then numeric index order wins over insertion order.
            #[test]
            fn session_links_keep_sparse_index_order() {
                // Given
                let core = test_core();
                let session = register_session(&core, 0, b"ordered", 0);
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let high = WinLinksMut::new(registry)
                            .add_winlink(session, 9)
                            .unwrap();
                        let low = WinLinksMut::new(registry)
                            .add_winlink(session, 2)
                            .unwrap();
                        let owner = registry
                            .session(session)
                            .unwrap();

                        // When / Then
                        assert_eq!(
                            owner
                                .winlink_keys()
                                .collect::<Vec<_>>(),
                            [low, high]
                        );
                        assert_eq!(owner.next_winlink_key(2), Some(high));
                        assert_eq!(owner.previous_winlink_key(9), Some(low));
                        assert_eq!(owner.next_winlink_key(9), None);
                        assert_eq!(owner.previous_winlink_key(2), None);
                        assert_eq!(owner.winlink_at_index(3), None);
                    });
            }
        }

        mod index_limit {
            use super::{WinLinksMut, register_session, test_core};

            /// Given the last signed index, when allocating it and searching again, then the next index wraps to zero.
            #[test]
            fn maximum_index_is_available_before_wrapping() {
                // Given
                let core = test_core();
                let session = register_session(&core, 0, b"limit", 0);
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        assert_eq!(
                            registry
                                .session(session)
                                .unwrap()
                                .next_free_window_index(i32::MAX),
                            Some(i32::MAX)
                        );
                        // When
                        WinLinksMut::new(registry)
                            .add_winlink(session, i32::MAX)
                            .unwrap();
                        // Then
                        assert_eq!(
                            registry
                                .session(session)
                                .unwrap()
                                .next_free_window_index(i32::MAX),
                            Some(0)
                        );
                    });
            }

            /// Given occupied indexes across the signed limit, when searched, then the first free index wins.
            #[test]
            fn occupied_indexes_are_skipped_across_the_limit() {
                // Given
                let core = test_core();
                let session = register_session(&core, 0, b"occupied", 0);
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        assert_eq!(
                            registry
                                .session(session)
                                .unwrap()
                                .next_free_window_index(4),
                            Some(4)
                        );
                        for index in [4, 5, i32::MAX, 0] {
                            WinLinksMut::new(registry)
                                .add_winlink(session, index)
                                .unwrap();
                        }
                        // When / Then
                        let owner = registry
                            .session(session)
                            .unwrap();
                        assert_eq!(owner.next_free_window_index(4), Some(6));
                        assert_eq!(owner.next_free_window_index(i32::MAX), Some(1));
                    });
            }
        }
    }

    mod creation {
        use super::*;

        /// Owned session inputs with explicit status and lock options, without inherited test state.
        fn init() -> SessionInit<'static> {
            let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
            for name in [b"status".as_slice(), b"status-position", b"lock-after-time"] {
                options.set_default(OptionDef::find(name).unwrap(), None);
            }
            options.set_number(b"lock-after-time", 0);
            SessionInit {
                prefix: None,
                name: Some(b"name\xff\0ignored"),
                cwd: Some(b"/cwd\xfe\0ignored"),
                environment: Box::default(),
                options,
                termios: None,
            }
        }

        /// Distinct terminal fields make loss of the supplied termios visible.
        fn terminal_settings() -> Termios {
            let (_master, slave) = open_pty(None, None)
                .unwrap()
                .into_parts();
            let mut settings = tcgetattr(&slave).unwrap();
            settings.input_modes = InputModes::from_bits_retain(1);
            settings.output_modes = OutputModes::from_bits_retain(2);
            settings.control_modes = ControlModes::from_bits_retain(3);
            settings.local_modes = LocalModes::from_bits_retain(4);
            settings.line_discipline = 5;
            for index in CONTROL_CODES {
                settings.special_codes[index] = 6;
            }
            settings
        }

        /// Given owned inputs with non-UTF-8 bytes, when created, then values retain the C string boundary.
        #[test]
        fn owned_inputs_keep_bytes_and_creation_precedes_activity() {
            // Given
            let core = test_core();
            let mut init = init();
            init.environment
                .set(b"MARKER", b"value\xff", true);
            init.termios = Some(terminal_settings());

            // When
            let key = crate::server::session_lifecycle::create_session(core.server_borrow(), init);

            // Then
            core.mux_borrow()
                .with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!(session.id, SessionId::new(0), "first session ID");
                    assert_eq!(session.name, BString::from(b"name\xff"), "name bytes");
                    assert_eq!(session.cwd, Some(BString::from(b"/cwd\xfe")), "cwd bytes");
                    assert_eq!(session.option_owner(), OptionOwner::Session(key), "registered option owner");
                    assert_eq!(session.key, Some(key), "bound registry key");
                    assert_eq!(session.creation_time, session.activity_time, "initial activity sampling point");
                    assert_eq!(session.last_attached_time, SessionTime::default(), "unattached timestamp");
                    assert_eq!(session.attached, 0, "no attached clients");
                    assert!(
                        session
                            .flags
                            .is_empty(),
                        "initial flags {:?}",
                        session.flags
                    );
                    assert!(
                        session
                            .current_key()
                            .is_none(),
                        "no current link"
                    );
                    assert!(
                        session
                            .windows
                            .is_empty(),
                        "no windows"
                    );
                    assert!(
                        session
                            .lastw
                            .is_empty(),
                        "no previous windows"
                    );
                    assert!(
                        session
                            .options
                            .get_only(b"status")
                            .is_some(),
                        "owned options retained"
                    );
                    let marker = session
                        .environ
                        .find(b"MARKER")
                        .unwrap();
                    assert_eq!(marker.value(), Some(BString::from(b"value\xff")), "environment bytes");
                    assert!(marker.is_hidden(), "hidden environment flag");
                    let tio = session
                        .tio
                        .as_ref()
                        .unwrap();
                    assert_eq!(
                        (
                            tio.input_modes
                                .bits(),
                            tio.output_modes
                                .bits(),
                            tio.control_modes
                                .bits(),
                            tio.local_modes
                                .bits(),
                            tio.line_discipline
                        ),
                        (1, 2, 3, 4, 5)
                    );
                    for index in CONTROL_CODES {
                        assert_eq!(tio.special_codes[index], 6, "terminal control byte {index:?}");
                    }
                });
        }

        /// Given no optional cwd or termios, when created, then no placeholder values are allocated.
        #[test]
        fn absent_optional_inputs_remain_absent() {
            // Given
            let core = test_core();
            let mut init = init();
            init.cwd = None;

            // When
            let key = crate::server::session_lifecycle::create_session(core.server_borrow(), init);

            // Then
            core.mux_borrow()
                .with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert!(
                        session
                            .cwd
                            .is_none(),
                        "cwd must remain absent"
                    );
                    assert!(
                        session
                            .tio
                            .is_none(),
                        "termios must remain absent"
                    );
                });
        }

        /// Given resolved identity and a sampling point, when materialized, then activity waits for its own phase.
        #[test]
        fn constructor_keeps_owned_inputs_and_defers_registration_and_activity() {
            // Given
            let time = SessionTime::new(42, 7_000).unwrap();
            for has_optional_inputs in [false, true] {
                let mut init = init();
                init.environment
                    .set(b"MARKER", b"owned\xff", true);
                if has_optional_inputs {
                    init.termios = Some(terminal_settings());
                } else {
                    init.cwd = None;
                }

                // When
                let mut session =
                    Session::create(init, SessionId::new(17), BString::from(b"resolved\xff"), time);

                // Then
                assert_eq!(session.id(), SessionId::new(17), "resolved ID");
                assert_eq!(session.name(), BStr::new(b"resolved\xff"), "resolved name wins over init.name");
                assert_eq!(session.creation_time(), time, "supplied creation sampling point");
                assert_eq!(session.activity_time(), SessionTime::default(), "activity is a later phase");
                assert_eq!(session.last_attached_time(), SessionTime::default(), "unattached time");
                assert!(
                    session
                        .key()
                        .is_none(),
                    "registration is a later phase"
                );
                assert!(
                    session
                        .lock_deadline_order()
                        .is_none(),
                    "lock registration is a later phase"
                );
                assert!(
                    session
                        .current_key()
                        .is_none(),
                    "no current link"
                );
                assert!(
                    session
                        .windows()
                        .is_empty(),
                    "no windows"
                );
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "no history"
                );
                assert_eq!(session.attached(), 0, "no attached clients");
                assert!(
                    session
                        .flags
                        .is_empty(),
                    "no session alerts"
                );
                assert_eq!((session.status_lines(), session.status_at()), (0, 0), "status is a later phase");
                assert!(
                    session
                        .options()
                        .get_only(b"status")
                        .is_some(),
                    "owned options"
                );
                let marker = session
                    .environ()
                    .find(b"MARKER")
                    .unwrap();
                assert_eq!(marker.value(), Some(BString::from(b"owned\xff")), "owned environment");
                if has_optional_inputs {
                    assert_eq!(session.cwd(), Some(BStr::new(b"/cwd\xfe")), "cwd retains the C boundary");
                    let tio = session
                        .tio()
                        .unwrap();
                    assert_eq!(
                        (
                            tio.input_modes
                                .bits(),
                            tio.output_modes
                                .bits(),
                            tio.control_modes
                                .bits(),
                            tio.local_modes
                                .bits(),
                            tio.line_discipline,
                        ),
                        (1, 2, 3, 4, 5)
                    );
                    for index in CONTROL_CODES {
                        assert_eq!(tio.special_codes[index], 6, "owned terminal control byte {index:?}");
                    }
                } else {
                    assert!(
                        session
                            .cwd()
                            .is_none(),
                        "no cwd placeholder"
                    );
                    assert!(
                        session
                            .tio()
                            .is_none(),
                        "no termios placeholder"
                    );
                }
                session.touch_activity(time);
                assert_eq!(session.activity_time(), time, "explicit activity sampling point");
                assert_eq!(session.creation_time(), time, "activity must not replace creation time");
            }
        }
    }

    #[test]
    fn detached_current_link_remains_addressable_until_session_teardown() {
        let fixture = RegisteredSession::new(0);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let link_key = mux.with_registry_mut(|registry| {
            let key = registry
                .winlinks_mut()
                .add_winlink(fixture.key(), 0)
                .unwrap();
            registry
                .session_mut(fixture.key())
                .unwrap()
                .curw = Some(key);
            key
        });
        crate::server::window_lifecycle::remove_link(core.server_borrow(), link_key, None);
        mux.with_registry(|registry| {
            let session = registry
                .session(fixture.key())
                .unwrap();
            let current = registry
                .winlink(
                    session
                        .current_key()
                        .unwrap(),
                )
                .unwrap();
            assert!(
                session
                    .windows
                    .is_empty()
            );
            assert_eq!(session.current_key(), Some(link_key));
            assert_eq!(current.index(), 0);
            assert_eq!(current.key(), Some(link_key));
        });
        let owner = mux.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key())
                .unwrap()
                .assign_current(None);
            registry.remove_winlink(link_key)
        });
        drop(owner.expect("deferred winlink owner disappeared"));
        mux.with_registry(|registry| {
            let session = registry
                .session(fixture.key())
                .unwrap();
            assert!(
                session
                    .current_key()
                    .is_none()
            );
            assert!(
                registry
                    .winlink(link_key)
                    .is_none(),
                "teardown releases detached link storage"
            );
        });
    }

    mod ordering {
        use super::SessionTime;

        /// Given two samples in the same second, when compared, then microseconds determine their order.
        #[test]
        fn wall_clock_order_retains_microseconds() {
            // Given
            let earlier = SessionTime::new(123, 1_000).unwrap();
            let later = SessionTime::new(123, 2_000).unwrap();

            // When / Then
            assert!(earlier < later, "{earlier:?} is not before {later:?}");
            assert_eq!((later.as_second(), later.subsec_microsecond()), (123, 2), "sample {later:?}");
        }
    }
}
