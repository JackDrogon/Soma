use std::cell::RefCell;
use std::os::unix::net::UnixStream;
use std::time::Instant;
use std::{array, mem};

use bstr::{BString, ByteSlice};
use rustix::termios::{ControlModes, InputModes, LocalModes, OutputModes, SpecialCodeIndex, Termios, tcgetattr};
use soma_cell::cell::GRID_DEFAULT_CELL;
use soma_cell::geometry::Size;
use soma_cell::style::Style;
use soma_config::config_globals::ConfigGlobals;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_config::scrollbar_style::{PANE_SCROLLBARS_STYLE, finish_scrollbar_style, scrollbar_style_source};
use soma_emulator::input::parser::input_parser::InputOwner;
use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
use soma_emulator::input::parser::pane::input_parse_screen;
use soma_emulator::screen_write::target::WriterTarget;
use soma_id::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::mux_id;
use soma_pane_io::pane_io::PaneIo;
use soma_pane_process::pane_process::PaneProcess;
use soma_platform::pty::open_pty;
use soma_resource::kind::{Fd, Pty};
use soma_resource::stream::Stream;
use soma_runtime::stream::fd_stream::FdStream;
use soma_slots::key::Key;
use soma_slots::slot_map::SlotMap;

use crate::deferred_free::{DeferredFree, DeferredFreeQueue};
use crate::emulator_settings;
use crate::layout::custom::layout_dump;
use crate::layout::layout_tree::{PaneFixPolicy, layout_invalidate_scene, step_layout_init};
use crate::model_registry::ModelRegistry;
use crate::mux_borrow::{MuxBorrow, MuxBorrowInit};
use crate::mux_state::MuxState;
use crate::mux_timer::MuxDue;
use crate::options::option_view::OptionView;
use crate::options::option_views::OptionViews;
use crate::pane_mode_facts::PaneModeFacts;
use crate::session::session::{Session, SessionTime};
use crate::session::sessions::{SessionInit, Sessions};
use crate::spawn::flags::SpawnFlags;
use crate::window::flags::PaneFlags;
use crate::window::layout_types::LayoutCellKind;
use crate::window::pane::Pane;
use crate::window::pane_records_mut::PaneRecordsMut;
use crate::window::panes::{Panes, commit_pane_resize};
use crate::window::window::Window;
use crate::window::window_registry_mut::WindowRegistryMut;
use crate::window::windows::Windows;

/// Drop counter for the owner-table tests.
pub(crate) mod drop_counter;
mod emulator_fixture;

use self::emulator_fixture::EmulatorFixture;

/// Issues distinct identities from one independent store for tests that never resolve their owners.
pub(crate) fn issued_keys<K: Key, const N: usize>() -> [K; N] {
    let mut store = SlotMap::<K, ()>::new();
    array::from_fn(|_| store.insert(()))
}

/// An unregistered zero-state window with its ordinary window option store.
pub(crate) fn window_empty() -> Window {
    Window::with_options(Box::new(OptionStore::new(Some(OptionScope::WINDOW))))
}

/// Registers a pane with independently live PTY and pipe socket streams.
/// The wrapper lets ordering tests observe real descriptor drops without a production test hook.
pub(crate) fn open_stream_pane(
    mux: MuxBorrow<'_>,
    window: WindowKey,
    mut wrap: impl FnMut(FdStream) -> Box<dyn Stream>,
) -> (PaneKey, [UnixStream; 2]) {
    let (pty_socket, pty_peer) = UnixStream::pair().expect("PTY socket");
    let (pipe_socket, pipe_peer) = UnixStream::pair().expect("pipe socket");
    for peer in [&pty_peer, &pipe_peer] {
        peer.set_nonblocking(true)
            .expect("nonblocking stream peer");
    }
    let settings = emulator_settings::default_emulator_settings().window_defaults;
    let pane = Pane::new(mux, window, 0, 0, settings).0;
    let mut record = PaneIo::default();
    let streams = mux.streams();
    let io = streams.io();
    let pty = io.open::<Pty>(wrap(FdStream::new(pty_socket.into()).expect("PTY stream")));
    let pipe = io.open::<Fd>(wrap(FdStream::new(pipe_socket.into()).expect("pipe stream")));
    record.install_pty(pty, streams.gates());
    record.start_pipe(pipe, /* reads */ true, /* writes */ true);
    let key = mux.with_registry_and_pane_process_mut(|registry, processes| {
        let key = PaneRecordsMut::new(registry).create_pane(pane);
        processes
            .register(key, PaneProcess::default(), record)
            .unwrap();
        let window = registry
            .window_mut(window)
            .expect("parent window");
        let index = window
            .panes()
            .len();
        window.insert_pane_at(index, index, key);
        key
    });
    (key, [pty_peer, pipe_peer])
}

/// An unregistered window with production deadline orders and no inherited-option reads or callbacks.
pub(crate) fn window(mux: MuxBorrow<'_>, size: Size) -> Window {
    Window::create(
        size,
        Size::default(),
        (
            mux.timers()
                .new_order(),
            mux.timers()
                .new_order(),
            mux.timers()
                .new_order(),
        ),
        Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
        Default::default(),
    )
}

/// A registered, indexed empty window with alert monitoring disabled, so selection has no timer effects.
pub(crate) fn quiet_window(mux: MuxBorrow<'_>) -> WindowKey {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::WINDOW)));
    for definition in OPTIONS_TABLE {
        if definition
            .scope
            .contains(OptionScope::WINDOW)
        {
            options.set_default(definition, None);
        }
    }
    options.set_number(b"monitor-bell", 0);
    options.set_number(b"monitor-silence", 0);
    options.set_number(b"monitor-activity", 0);
    let orders = (
        mux.timers()
            .new_order(),
        mux.timers()
            .new_order(),
        mux.timers()
            .new_order(),
    );
    let window = Window::create(Size::default(), Size::default(), orders, options, Default::default());
    mux.with_registry_mut(|registry| {
        let id = registry.allocate_window_id();
        let key = registry.insert_window(window);
        registry
            .window_mut(key)
            .unwrap()
            .bind(id, key);
        registry.index_window(key);
        key
    })
}

/// Session creation inputs with two bottom status lines and the lock timer disabled.
pub(crate) fn session_init() -> SessionInit<'static> {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 2);
    options.set_number(b"status-position", 1);
    options.set_number(b"lock-after-time", 0);
    SessionInit {
        prefix: None,
        name: None,
        cwd: None,
        environment: Box::default(),
        options,
        termios: None,
    }
}

/// A pane model with production identity, process and screen records and deadline ownership in a one-pane window;
/// no UI companion (the root fixture `app::test_support::pane` adds it).
pub(crate) fn model_pane(mux: MuxBorrow<'_>, size: Size) -> PaneKey {
    let owner = window(mux, size);
    mux.with_registry_and_pane_process_and_screens_mut(|registry, processes, screens| {
        let window = WindowRegistryMut::new(registry).create_window(owner);
        let settings = emulator_settings::default_emulator_settings().window_defaults;
        let (pane, screen, _) = Pane::new(mux, window, size.width, size.height, settings);
        let key = PaneRecordsMut::new(registry).create_pane(pane);
        processes
            .register(key, PaneProcess::default(), PaneIo::default())
            .unwrap();
        screens
            .register(key, screen)
            .unwrap();
        let window = registry
            .window_mut(window)
            .unwrap();
        window.insert_pane_at(0, 0, key);
        window.set_active_key(Some(key));
        key
    })
}

/// Adds the attachment and lock-order state used by session lifecycle tests.
pub(crate) fn insert_session(mux: MuxBorrow<'_>, attachment_count: u32) -> SessionKey {
    let order = mux
        .timers()
        .new_order();
    let key = register_session(mux, 0, b"", 0);
    mux.with_registry_mut(|registry| {
        let session = registry
            .session_mut(key)
            .unwrap();
        for _ in 0..attachment_count {
            session.note_attached_client();
        }
        session.initialize_lock(order);
    });
    key
}

/// Registers and name-indexes a byte-named session with controlled attachment count and activity.
pub(crate) fn indexed_session(
    registry: &mut ModelRegistry,
    name: &[u8],
    attached: u32,
    time: i64,
) -> SessionKey {
    let mut session = Session::create(
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        },
        registry.allocate_session_id(),
        BString::from(name),
        SessionTime::default(),
    );
    session.touch_activity(SessionTime::from_second(time).unwrap());
    for _ in 0..attached {
        session.note_attached_client();
    }
    let key = registry.insert_session(session);
    registry
        .session_mut(key)
        .unwrap()
        .bind_key(key);
    assert_eq!(registry.index_session(key), None);
    key
}

/// Registers unindexed session storage with the requested keep-alive pins.
pub(crate) fn register_session(mux: MuxBorrow<'_>, id: u32, name: &[u8], pins: usize) -> SessionKey {
    let owner = Session::create(
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        },
        mux_id::SessionId::new(id),
        BString::from(name),
        SessionTime::default(),
    );
    mux.with_registry_mut(|registry| {
        let key = registry.insert_session(owner);
        registry
            .session_mut(key)
            .expect("new test session disappeared")
            .bind_key(key);
        let mut current = registry
            .session_pins(key)
            .expect("new test session disappeared");
        while current < pins {
            current = registry
                .pin_session(key)
                .expect("failed to pin test session");
        }
        while current > pins {
            current = registry
                .unpin_session(key)
                .expect("failed to unpin test session");
        }
        key
    })
}

/// A registered window with the inherited defaults required by production pane creation.
pub(crate) fn pane_window(mux: MuxBorrow<'_>, size: Size) -> WindowKey {
    let globals = mux.globals();
    for definition in OPTIONS_TABLE {
        if !definition
            .scope
            .contains(OptionScope::WINDOW)
            || definition
                .kind
                .is_command()
        {
            continue;
        }
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(definition, None);
    }
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
    mux.with_registry_mut(|registry| {
        let key = registry
            .window_registry_mut()
            .create_window(window(mux, size));
        // The fixture has no session link; keep its window alive across resize notifications.
        registry
            .pin_window(key)
            .unwrap();
        key
    })
}

/// Consumes pane IDs before a split pane is created: they model panes that have already gone away, so the split's
/// IDs are sparse (3/7) and never equal to pane indices.
pub(crate) fn skip_pane_ids(registry: &mut ModelRegistry) {
    for _ in 0..3 {
        registry.allocate_pane_id();
    }
}

/// Builds a left/right layout root with one leaf per pane and makes the left pane active; pane geometry is fixed by
/// the caller afterwards.
pub(crate) fn lay_out_split(
    registry: &mut ModelRegistry,
    window_key: WindowKey,
    [left, right]: [PaneKey; 2],
    sx: u32,
    sy: u32,
) {
    let left_width = (sx - 1) / 2;
    let window = registry
        .window_mut(window_key)
        .unwrap();
    let root = window
        .layout_mut()
        .create(None);
    window
        .layout_mut()
        .make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
    window
        .layout_mut()
        .set_size(root, sx, sy, 0, 0);
    window.set_layout_root(Some(root));
    let cells =
        [(left, left_width, 0), (right, sx - left_width - 1, left_width + 1)].map(|(key, width, xoff)| {
            let cell = window
                .layout_mut()
                .create(Some(root));
            window
                .layout_mut()
                .set_size(cell, width, sy, xoff as i32, 0);
            window
                .layout_mut()
                .append(root, cell);
            window
                .layout_mut()
                .make_leaf(cell, key);
            (key, cell)
        });
    window.set_active(Some(left));
    for (key, cell) in cells {
        registry
            .pane_mut(key)
            .unwrap()
            .set_layout_cell(Some(cell));
    }
}

/// A registered link at `index` in `session` to a new empty window, with no pane or client callbacks.
pub(crate) fn linked_window(mux: MuxBorrow<'_>, session: SessionKey, index: i32) -> WinLinkKey {
    let window = mux.with_registry_mut(|registry| {
        registry
            .window_registry_mut()
            .create_window(window_empty())
    });
    let key = mux.with_registry_mut(|registry| {
        registry
            .winlinks_mut()
            .add_winlink(session, index)
            .unwrap()
    });
    // A fresh link has no previous window to release, so binding is all `winlink_set_window()` does.
    Windows::new(mux).bind_link(key, window);
    key
}

/// A pinned empty window and a registered session link, before attaching either side.
pub(crate) fn window_and_link(mux: MuxBorrow<'_>, session: SessionKey, index: i32) -> (WindowKey, WinLinkKey) {
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_registry_mut()
            .create_window(window_empty());
        registry
            .pin_window(window)
            .unwrap();
        let link = registry
            .winlinks_mut()
            .add_winlink(session, index)
            .unwrap();
        (window, link)
    })
}

/// A registered, pinned window with one focused pane and no attached client.
pub(crate) fn focused_pane(mux: MuxBorrow<'_>) -> PaneKey {
    mux.with_registry_mut(|registry| {
        let window = WindowRegistryMut::new(registry).create_window(window(mux, Size::default()));
        registry
            .pin_window(window)
            .unwrap();
        let settings = emulator_settings::default_emulator_settings().window_defaults;
        let mut pane = Pane::new(mux, window, 0, 0, settings).0;
        pane.insert_flags(PaneFlags::FOCUSED);
        let pane = PaneRecordsMut::new(registry).create_pane(pane);
        let parent = registry
            .window_mut(window)
            .unwrap();
        parent.insert_pane_at(0, 0, pane);
        parent.set_active_key(Some(pane));
        pane
    })
}

/// Owned session inputs with explicit status and lock options, without inherited test state; the name and cwd are
/// non-UTF-8 and carry bytes after a NUL, which creation must cut.
pub(crate) fn owned_session_init() -> SessionInit<'static> {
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

/// The termios special-character slots `distinct_terminal_settings` marks.
pub(crate) const TERMINAL_CONTROL_CODES: [SpecialCodeIndex; 17] = [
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

/// Distinct terminal fields make loss of the supplied termios visible.
pub(crate) fn distinct_terminal_settings() -> Termios {
    let (_master, slave) = open_pty(None, None)
        .unwrap()
        .into_parts();
    let mut settings = tcgetattr(&slave).unwrap();
    settings.input_modes = InputModes::from_bits_retain(1);
    settings.output_modes = OutputModes::from_bits_retain(2);
    settings.control_modes = ControlModes::from_bits_retain(3);
    settings.local_modes = LocalModes::from_bits_retain(4);
    settings.line_discipline = 5;
    for index in TERMINAL_CONTROL_CODES {
        settings.special_codes[index] = 6;
    }
    settings
}

/// `layout_dump` with the window's inherited `pane-base-index`, the option read the production dump makes before
/// it snapshots model metadata.
pub(crate) fn dump_layout(
    mux: MuxBorrow<'_>,
    window: WindowKey,
    unzoomed: bool,
    old_format: bool,
) -> Option<BString> {
    let base = OptionViews::new(mux.mux(), mux.globals())
        .at(OptionOwner::Window(window))
        .number(b"pane-base-index") as u32;
    layout_dump(mux.mux(), base, window, unzoomed, old_format)
}

/// The mux layer's own fixture: the emulator fixture's stores plus the mux state segments a `MuxBorrow` lends.
/// Models are built through mux data steps only; UI companions, format expansion, mode resizes and notifications
/// belong to the layers above and do not run.
pub(crate) struct MuxFixture {
    emulator: EmulatorFixture,
    mux: MuxState,
    globals: ConfigGlobals,
    deferred_frees: RecordedFrees,
}

/// Records reclamation requests in order so tests can see what a step queued.
#[derive(Default)]
pub(crate) struct RecordedFrees {
    queued: RefCell<Vec<DeferredFree>>,
}

impl RecordedFrees {
    /// Drains the requests queued so far, oldest first.
    pub(crate) fn take(&self) -> Vec<DeferredFree> {
        self.queued
            .take()
    }
}

impl DeferredFreeQueue for RecordedFrees {
    fn defer_free(&self, deferred: DeferredFree) {
        self.queued
            .borrow_mut()
            .push(deferred);
    }
}

impl MuxFixture {
    /// The reclamation requests mux steps have queued.
    pub(crate) fn deferred_frees(&self) -> &RecordedFrees {
        &self.deferred_frees
    }

    /// Fresh stores with every non-command option default installed, as model construction reads them.
    pub(crate) fn new() -> Self {
        let fixture = Self::bare();
        fixture.install_option_defaults();
        fixture
    }

    /// Installs every non-command option default, for fixtures above that start bare as an empty role root does.
    pub(crate) fn install_option_defaults(&self) {
        for (scope, store) in [
            (
                OptionScope::SERVER,
                self.globals
                    .global_options(),
            ),
            (
                OptionScope::SESSION,
                self.globals
                    .global_session_options(),
            ),
            (
                OptionScope::WINDOW,
                self.globals
                    .global_window_options(),
            ),
        ] {
            let mut store = store.borrow_mut();
            for definition in OPTIONS_TABLE {
                if definition
                    .scope
                    .contains(scope)
                    && !definition
                        .kind
                        .is_command()
                {
                    store.set_default(definition, None);
                }
            }
        }
    }

    /// Fresh stores without option defaults, as an empty role root starts.
    pub(crate) fn bare() -> Self {
        Self {
            emulator: EmulatorFixture::new(),
            mux: MuxState::new(),
            globals: ConfigGlobals::new(),
            deferred_frees: RecordedFrees::default(),
        }
    }

    /// The emulator stores the mux borrow lends: screens, deadlines, process records and the character tables.
    pub(crate) fn emulator(&self) -> &EmulatorFixture {
        &self.emulator
    }

    /// The live option read facade over this fixture's registry and global stores.
    pub(crate) fn option_views(&self) -> OptionViews<'_> {
        OptionViews::new(&self.mux, &self.globals)
    }

    /// Begins an inherited option read at `owner`.
    pub(crate) fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        self.option_views()
            .at(owner)
    }

    /// `session_create()` without the UI status cache: the session is registered, then published.
    pub(crate) fn session(&self, init: SessionInit<'_>) -> SessionKey {
        let sessions = Sessions::new(self.mux());
        let key = sessions.register_session(init);
        sessions.finish_session_creation(key);
        key
    }

    /// The model the root `PaneFixture` builds through the server: one 20×5 pane in a laid-out window, linked at
    /// index 0 as the current window of session `input-fixture`, with the global session status line off.
    pub(crate) fn linked_pane(&self) -> PaneKey {
        self.globals
            .global_session_options()
            .borrow_mut()
            .set_number(b"status", 0);
        let window = self.window(Size {
            width: 20,
            height: 5,
        });
        let pane = self.add_pane(window, None, SpawnFlags::empty());
        step_layout_init(self.mux(), window, pane);
        self.fix_panes(window);
        let session = self.session(SessionInit {
            prefix: None,
            name: Some(b"input-fixture"),
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        });
        let link = Sessions::new(self.mux())
            .link_window(session, window, 0)
            .expect("a new session has index 0 free");
        self.mux()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link));
            });
        pane
    }

    /// The model `command::test_support::link_window` builds through the server: a window named `name` with three
    /// panes (the first active, the second remembered as last), linked at `index` in `session`, which makes it
    /// current only when the session has no current link.
    pub(crate) fn link_window(&self, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
        let window = self.window(Size {
            width: 80,
            height: 24,
        });
        let mut previous = None;
        for _ in 0..3 {
            previous = Some(self.add_pane(window, previous, SpawnFlags::empty()));
        }
        self.mux()
            .with_registry_mut(|registry| {
                let state = registry
                    .window_mut(window)
                    .unwrap();
                state.rename(BString::from(name));
                state
                    .options_mut()
                    .set_number(b"pane-base-index", 1);
                state
                    .options_mut()
                    .set_number(b"pane-border-status", 0);
                let first = state.panes()[0];
                let second = state.panes()[1];
                state.set_active(Some(first));
                state
                    .last_panes_mut()
                    .push(second);
            });
        let link = Sessions::new(self.mux())
            .link_window(session, window, index)
            .expect("the link index is free");
        self.mux()
            .with_registry_mut(|registry| {
                let owner = registry
                    .session_mut(session)
                    .unwrap();
                if owner
                    .current_key()
                    .is_none()
                {
                    owner.set_current_key(Some(link));
                }
            });
        link
    }

    /// The mux step of `window_pane_resize()`: commits the pane size, its PTY resize queue and its base screen.
    /// The mode resize and the pane-resized notice belong to the server.
    pub(crate) fn resize_pane(&self, pane: PaneKey, size: Size) {
        self.emulator
            .with_writer(|writer| commit_pane_resize(self.mux(), writer, pane, size));
    }

    /// Parses `bytes` into a pane's base screen as a detached write through a parser of its own: the screen
    /// changes as pane output changes it, without terminal output, replies or effects (those are the server's).
    pub(crate) fn write_base(&self, pane: PaneKey, bytes: &[u8]) {
        let mut screen = self
            .mux()
            .with_registry_and_screens_mut(|_, screens| {
                mem::take(
                    screens
                        .get_mut(pane)
                        .expect("fixture pane has screens")
                        .base_mut(),
                )
            });
        let emulator = &self.emulator;
        let parser = emulator.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
        emulator
            .emulator()
            .with_input_parser(parser.owner(), |state| {
                emulator.with_paneless_input(|input| {
                    input_parse_screen(input, state, &mut screen, None, WriterTarget::Detached, bytes)
                });
            })
            .expect("the fixture parser is registered");
        emulator.with_paneless_input(|input| parser.release(input));
        self.mux()
            .with_registry_and_screens_mut(|_, screens| {
                *screens
                    .get_mut(pane)
                    .expect("fixture pane has screens")
                    .base_mut() = screen;
            });
    }

    /// Removes one due deadline under the current revision cutoff, as one driver turn does.
    pub(crate) fn pop_due(&self, now: Instant) -> Option<MuxDue> {
        let records = self
            .mux
            .timers()
            .records();
        let cutoff = records
            .borrow()
            .revision_cutoff();
        records
            .borrow_mut()
            .pop_due(now, cutoff)
    }

    /// Borrows this fixture's live model, emulator and runtime segments without acquiring store guards.
    pub(crate) fn mux(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(MuxBorrowInit {
            mux: &self.mux,
            process: self
                .emulator
                .process(),
            streams: self
                .emulator
                .streams(),
            ranks: self
                .emulator
                .ranks(),
            turn_time: self
                .emulator
                .turn_time(),
            globals: &self.globals,
            screens: self
                .emulator
                .screens(),
            widths: self
                .emulator
                .widths(),
            deferred_frees: &self.deferred_frees,
        })
    }

    /// `window_create()` without the UI companion: a registered, indexed window of `size`.
    pub(crate) fn window(&self, size: Size) -> WindowKey {
        let windows = Windows::new(self.mux());
        let key = windows.register_window(size.width, size.height, 0, 0);
        windows.finish_window_creation(key);
        key
    }

    /// `window_add_pane()` without the UI companion; the scrollbar style is parsed from literal option values, as
    /// format expansion leaves them unchanged.
    pub(crate) fn add_pane(&self, window: WindowKey, other: Option<PaneKey>, flags: SpawnFlags) -> PaneKey {
        let panes = Panes::new(self.mux());
        let new_pane = panes.register_pane(window, other, 0, flags);
        let style = self.literal_scrollbar_style(new_pane.key());
        panes.finish_pane(
            new_pane,
            style,
            self.emulator
                .screen_resources(),
        )
    }

    /// A registered horizontal split with sparse pane IDs 3/7 and the left pane active, like the root `split_window`.
    pub(crate) fn split_window(&self, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
        let window_key = self.window(Size {
            width: sx,
            height: sy,
        });
        // The fixture has no session link; keep the window alive, as the root fixture does.
        self.mux()
            .with_registry_mut(|registry| registry.pin_window(window_key))
            .unwrap();
        let [left, right] = [(); 2].map(|_| {
            self.mux()
                .with_registry_mut(skip_pane_ids);
            self.add_pane(window_key, None, SpawnFlags::FULLSIZE)
        });
        self.mux()
            .with_registry_mut(|registry| lay_out_split(registry, window_key, [left, right], sx, sy));
        self.fix_panes(window_key);
        (window_key, left, right)
    }

    /// The mux steps of `layout_fix_panes()` for panes without modes: commit each origin, resize the pane's model and
    /// screen, then invalidate the scene once. Mode resizes and pane-resized notices belong to the server.
    pub(crate) fn fix_panes(&self, window: WindowKey) {
        let mux = self.mux();
        let policy = PaneFixPolicy::sample(mux, window);
        let mut changed = false;
        for &pane in policy.panes() {
            if let Some(fix) = policy.commit_pane_origin(mux, pane, PaneModeFacts::default()) {
                self.emulator
                    .with_writer(|writer| commit_pane_resize(mux, writer, pane, fix.size()));
                changed |= fix.finish(mux);
            }
        }
        if changed {
            layout_invalidate_scene(mux, window);
        }
    }

    /// Parses the default, then the value over it (falling back to the default), like the production expansion;
    /// panics on a format, which needs the format layer.
    fn literal_scrollbar_style(&self, pane: PaneKey) -> Style {
        let source = OptionViews::new(&self.mux, &self.globals)
            .at(OptionOwner::Pane(pane))
            .with_entry(PANE_SCROLLBARS_STYLE, |entry| {
                scrollbar_style_source(
                    entry,
                    self.emulator
                        .characters(),
                )
            });
        assert!(
            !source
                .value_bytes
                .contains_str(b"#{"),
            "the mux fixture does not expand formats"
        );
        let links = self
            .emulator
            .style_links();
        let mut style = Style::from(GRID_DEFAULT_CELL);
        style
            .parse(links, GRID_DEFAULT_CELL, source.default_bytes)
            .expect("the pane-scrollbars-style default parses");
        if style
            .parse(links, GRID_DEFAULT_CELL, &source.value_bytes)
            .is_err()
        {
            let _ = style.parse(links, GRID_DEFAULT_CELL, source.default_bytes);
        }
        finish_scrollbar_style(style)
    }
}

impl Default for MuxFixture {
    fn default() -> Self {
        Self::new()
    }
}
