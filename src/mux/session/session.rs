use bstr::{BStr, BString};
use rustix::termios::Termios;

use crate::config::options::{OptionOwner, OptionStore};
use crate::environment::Environment;
use crate::mux::SessionId;
use crate::mux::model::{SessionKey, WinLinkKey};
use crate::mux::window::{WinLink, WinLinkMap, WinLinkStack};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::deadline::DeadlineDispatchOrder;

use super::{SessionInit, SessionTime};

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
    statusat: i32,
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
    pub(super) fn initialize_lock(&mut self, order: DeadlineDispatchOrder) {
        self.lock_deadline_order = Some(order);
    }

    pub(super) fn lock_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.lock_deadline_order
    }

    /// Records wall-clock attach time at the existing sampling point.
    pub fn set_attached_time(&mut self) {
        self.last_attached_time = SessionTime::now();
    }

    /// Returns the stored current-winlink key without checking whether it still resolves.
    #[inline]
    pub(crate) fn current_key(&self) -> Option<WinLinkKey> {
        self.curw
    }

    /// Names this registered session as the start of an option lookup.
    pub(crate) fn option_owner(&self) -> OptionOwner {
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
    pub(crate) fn last_link_key(&self) -> Option<WinLinkKey> {
        self.lastw
            .first()
            .copied()
    }
}

impl Session {
    /// Materializes resolved identity and owned inputs; registration, status and activity remain caller phases.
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

    // Materialize the zero state without allocating options just to replace them.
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

    pub(crate) fn key(&self) -> Option<SessionKey> {
        self.key
    }

    /// Binds registry identity without indexing the session or firing notifications.
    pub(crate) fn bind_key(&mut self, key: SessionKey) {
        self.key = Some(key);
    }

    pub(crate) fn name(&self) -> &BStr {
        self.name
            .as_ref()
    }

    /// Replaces an already validated name; registry indexing and notifications belong to the caller.
    pub(crate) fn rename(&mut self, name: BString) {
        self.name = name;
    }

    pub(crate) fn id(&self) -> SessionId {
        self.id
    }

    pub(crate) fn windows(&self) -> &WinLinkMap {
        &self.windows
    }

    /// Finds the next unused window index, cycling from the signed limit to zero.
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

    pub(crate) fn windows_mut(&mut self) -> &mut WinLinkMap {
        &mut self.windows
    }

    /// Assigns the current key without selection, history or redraw effects.
    pub(crate) fn set_current_key(&mut self, key: Option<WinLinkKey>) {
        self.curw = key;
    }

    pub(crate) fn last_windows(&self) -> &WinLinkStack {
        &self.lastw
    }

    pub(crate) fn last_windows_mut(&mut self) -> &mut WinLinkStack {
        &mut self.lastw
    }

    pub(crate) fn attached(&self) -> u32 {
        self.attached
    }

    pub(crate) fn reset_attached(&mut self) {
        self.attached = 0;
    }

    pub(crate) fn note_attached_client(&mut self) {
        self.attached += 1;
    }

    pub(crate) fn activity_time(&self) -> SessionTime {
        self.activity_time
    }

    /// Commits the caller's sampling point without resynchronizing the lock deadline.
    pub(crate) fn touch_activity(&mut self, time: SessionTime) {
        self.activity_time = time;
    }

    pub(crate) fn environ(&self) -> &Environment {
        &self.environ
    }

    pub(crate) fn environ_mut(&mut self) -> &mut Environment {
        &mut self.environ
    }

    pub(crate) fn replace_environ(&mut self, environ: Box<Environment>) {
        self.environ = environ;
    }

    pub(crate) fn options(&self) -> &OptionStore {
        &self.options
    }

    pub(crate) fn options_mut(&mut self) -> &mut OptionStore {
        &mut self.options
    }

    pub(crate) fn status_lines(&self) -> u32 {
        self.statuslines
    }

    pub(crate) fn status_at(&self) -> i32 {
        self.statusat
    }

    pub(crate) fn set_status_geometry(&mut self, lines: u32, at: i32) {
        self.statuslines = lines;
        self.statusat = at;
    }

    pub(crate) fn cwd(&self) -> Option<&BStr> {
        self.cwd
            .as_ref()
            .map(AsRef::as_ref)
    }

    pub(crate) fn set_cwd(&mut self, cwd: BString) {
        self.cwd = Some(cwd);
    }

    pub(crate) fn creation_time(&self) -> SessionTime {
        self.creation_time
    }

    /// Registration and status initialization precede the existing creation sampling point.
    pub(crate) fn record_creation_time(&mut self, time: SessionTime) {
        self.creation_time = time;
    }

    pub(crate) fn last_attached_time(&self) -> SessionTime {
        self.last_attached_time
    }

    pub(crate) fn tio(&self) -> Option<&Termios> {
        self.tio
            .as_ref()
    }
}

impl Session {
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

    pub(crate) fn clear_alerted(&mut self) {
        self.flags
            .remove(SessionFlags::ALERTED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::config::options::{OptionDef, OptionScope};
    use crate::mux::session::SessionInit;
    use crate::mux::session::tests::RegisteredSession;
    use crate::platform::pty::open_pty;
    use rustix::termios::{ControlModes, InputModes, LocalModes, OutputModes, SpecialCodeIndex, tcgetattr};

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

    mod creation {
        use super::*;

        /// Owned session inputs with explicit status and lock options, without inherited test state.
        fn init(core: &crate::app::core::CoreState) -> SessionInit<'static> {
            let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
            for name in [b"status".as_slice(), b"status-position", b"lock-after-time"] {
                options.set_default(core, OptionDef::find(name).unwrap());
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
            let pty = open_pty(None, None).unwrap();
            let mut settings = tcgetattr(&pty.slave).unwrap();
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
            let mut init = init(&core);
            init.environment
                .set(b"MARKER", b"value\xff", true);
            init.termios = Some(terminal_settings());

            // When
            let key = core
                .sessions()
                .create(init);

            // Then
            core.with_registry(|registry| {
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
            let mut init = init(&core);
            init.cwd = None;

            // When
            let key = core
                .sessions()
                .create(init);

            // Then
            core.with_registry(|registry| {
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
            let core = test_core();
            let time = SessionTime::new(42, 7_000).unwrap();
            for has_optional_inputs in [false, true] {
                let mut init = init(&core);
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
        let link_key = core.with_registry_mut(|registry| {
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
        core.windows()
            .remove_link(link_key, None);
        core.with_registry(|registry| {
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
        let owner = core.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key())
                .unwrap()
                .assign_current(None);
            registry.remove_winlink(link_key)
        });
        drop(owner.expect("deferred winlink owner disappeared"));
        core.with_registry(|registry| {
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
}
