use std::os::unix::net::UnixStream;

use bstr::{BString, ByteSlice};
use rustix::termios::{ControlModes, InputModes, LocalModes, OutputModes, SpecialCodeIndex, Termios, tcgetattr};

use tokio::time::Instant;

use crate::config::config_globals::ConfigGlobals;
use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionOwner, OptionScope, OptionStore};
use crate::config::scrollbar_style::{PANE_SCROLLBARS_STYLE, finish_scrollbar_style, scrollbar_style_source};
use crate::deadline::DueDeadline;
use crate::emulator::input::{InputOwner, InputParserHandle, WriterTarget, input_parse_screen};
use crate::emulator::test_support::EmulatorFixture;
use crate::kernel::cell::GRID_DEFAULT_CELL;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::style::Style;
use crate::kernel::{DeferredFree, PaneModeFacts};
use crate::mux::layout::custom::layout_dump;
use crate::mux::layout::{PaneFixPolicy, layout_invalidate_scene, step_layout_init};
use crate::mux::mux_state::MuxState;
use crate::mux::options::{OptionView, OptionViews};
use crate::mux::session::{Session, SessionInit, SessionTime, Sessions};
use crate::mux::spawn::SpawnFlags;
use crate::mux::window::{
    LayoutCellKind, Pane, PaneFlags, PaneRecordsMut, Panes, Window, WindowRegistryMut, Windows,
    commit_pane_resize,
};
use crate::mux::{ModelRegistry, MuxBorrow, MuxBorrowInit};
use crate::platform::pty::open_pty;
use crate::process::PaneProcessRecord;
use crate::runtime::NativeEndpoint;
use crate::runtime::deferred_frees::DeferredFrees;
use crate::runtime::pending_work::PendingWork;

/// An unregistered zero-state window with its ordinary window option store.
pub fn window_empty() -> Window {
    Window::with_options(Box::new(OptionStore::new(Some(OptionScope::WINDOW))))
}

/// An unregistered window with production deadline orders and no inherited-option reads or callbacks.
pub fn window(mux: MuxBorrow<'_>, size: Size) -> Window {
    Window::create(
        size,
        Size::default(),
        (
            mux.deadlines()
                .new_deadline_order(),
            mux.deadlines()
                .new_deadline_order(),
            mux.deadlines()
                .new_deadline_order(),
        ),
        Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
        Default::default(),
    )
}

/// A registered, indexed empty window with alert monitoring disabled, so selection has no timer effects.
pub fn quiet_window(mux: MuxBorrow<'_>) -> WindowKey {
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
        mux.deadlines()
            .new_deadline_order(),
        mux.deadlines()
            .new_deadline_order(),
        mux.deadlines()
            .new_deadline_order(),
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
pub fn session_init() -> SessionInit<'static> {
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
pub fn model_pane(mux: MuxBorrow<'_>, size: Size) -> PaneKey {
    let owner = window(mux, size);
    mux.with_registry_and_pane_process_and_screens_mut(|registry, processes, screens| {
        let window = WindowRegistryMut::new(registry).create_window(owner);
        let settings = super::emulator_settings::default_emulator_settings().window_defaults;
        let (pane, screen, resize_order, _) = Pane::new(mux, window, size.width, size.height, settings);
        let key = PaneRecordsMut::new(registry).create_pane(pane);
        let mut record = PaneProcessRecord::default();
        record
            .io_mut()
            .set_resize_deadline_order(resize_order);
        record
            .process_mut()
            .set_command_status(None);
        processes
            .register(key, record)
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
pub fn insert_session(mux: MuxBorrow<'_>, attachment_count: u32) -> SessionKey {
    let order = mux
        .deadlines()
        .new_deadline_order();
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
pub fn indexed_session(registry: &mut ModelRegistry, name: &[u8], attached: u32, time: i64) -> SessionKey {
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
pub fn register_session(mux: MuxBorrow<'_>, id: u32, name: &[u8], pins: usize) -> SessionKey {
    let owner = Session::create(
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION))),
            termios: None,
        },
        crate::kernel::mux_id::SessionId::new(id),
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
pub fn pane_window(mux: MuxBorrow<'_>, size: Size) -> WindowKey {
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
pub fn skip_pane_ids(registry: &mut ModelRegistry) {
    for _ in 0..3 {
        registry.allocate_pane_id();
    }
}

/// Builds a left/right layout root with one leaf per pane and makes the left pane active; pane geometry is fixed by
/// the caller afterwards.
pub fn lay_out_split(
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
pub fn linked_window(mux: MuxBorrow<'_>, session: SessionKey, index: i32) -> WinLinkKey {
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
pub fn window_and_link(mux: MuxBorrow<'_>, session: SessionKey, index: i32) -> (WindowKey, WinLinkKey) {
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
pub fn focused_pane(mux: MuxBorrow<'_>) -> PaneKey {
    mux.with_registry_mut(|registry| {
        let window = WindowRegistryMut::new(registry).create_window(window(mux, Size::default()));
        registry
            .pin_window(window)
            .unwrap();
        let settings = super::emulator_settings::default_emulator_settings().window_defaults;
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

/// Installs independent, witnessed PTY and pipe descriptors without introducing transport tasks; returns the
/// nonblocking peers in that order.
pub fn install_endpoints(mux: MuxBorrow<'_>, key: PaneKey) -> [UnixStream; 2] {
    let (pty, pty_peer) = UnixStream::pair().unwrap();
    let (pipe, pipe_peer) = UnixStream::pair().unwrap();
    for peer in [&pty_peer, &pipe_peer] {
        peer.set_nonblocking(true)
            .unwrap();
    }
    mux.with_pane_process_mut(key, |record| {
        let io = record.io_mut();
        io.install_endpoint(NativeEndpoint::create(pty.into(), true, true));
        io.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
    });
    [pty_peer, pipe_peer]
}

/// Owned session inputs with explicit status and lock options, without inherited test state; the name and cwd are
/// non-UTF-8 and carry bytes after a NUL, which creation must cut.
pub fn owned_session_init() -> SessionInit<'static> {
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
pub const TERMINAL_CONTROL_CODES: [SpecialCodeIndex; 17] = [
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
pub fn distinct_terminal_settings() -> Termios {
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
pub fn dump_layout(mux: MuxBorrow<'_>, window: WindowKey, unzoomed: bool, old_format: bool) -> Option<BString> {
    let base = OptionViews::new(mux.mux(), mux.globals())
        .at(OptionOwner::Window(window))
        .number(b"pane-base-index") as u32;
    layout_dump(mux.mux(), base, window, unzoomed, old_format)
}

/// The mux layer's own fixture: the emulator fixture's stores plus the mux state segments a `MuxBorrow` lends.
/// Models are built through mux data steps only; UI companions, format expansion, mode resizes and notifications
/// belong to the layers above and do not run.
pub struct MuxFixture {
    emulator: EmulatorFixture,
    mux: MuxState,
    globals: ConfigGlobals,
    deferred_frees: DeferredFrees<DeferredFree>,
    pending_work: PendingWork,
}

impl MuxFixture {
    /// Fresh stores with every non-command option default installed, as model construction reads them.
    pub fn new() -> Self {
        let fixture = Self::bare();
        fixture.install_option_defaults();
        fixture
    }

    /// Installs every non-command option default, for fixtures above that start bare as an empty role root does.
    pub fn install_option_defaults(&self) {
        crate::config::test_support::install_non_command_defaults(&self.globals);
    }

    /// Fresh stores without option defaults, as an empty role root starts.
    pub fn bare() -> Self {
        Self {
            emulator: EmulatorFixture::new(),
            mux: MuxState::new(),
            globals: ConfigGlobals::new(),
            deferred_frees: DeferredFrees::default(),
            pending_work: PendingWork::default(),
        }
    }

    /// The emulator stores the mux borrow lends: screens, deadlines, process records and the character tables.
    pub fn emulator(&self) -> &EmulatorFixture {
        &self.emulator
    }

    /// The live option read facade over this fixture's registry and global stores.
    pub fn option_views(&self) -> OptionViews<'_> {
        OptionViews::new(&self.mux, &self.globals)
    }

    /// Begins an inherited option read at `owner`.
    pub fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        self.option_views()
            .at(owner)
    }

    /// `session_create()` without the UI status cache: the session is registered, then published.
    pub fn session(&self, init: SessionInit<'_>) -> SessionKey {
        let sessions = Sessions::new(self.mux());
        let key = sessions.register_session(init);
        sessions.finish_session_creation(key);
        key
    }

    /// The model the root `PaneFixture` builds through the server: one 20×5 pane in a laid-out window, linked at
    /// index 0 as the current window of session `input-fixture`, with the global session status line off.
    pub fn linked_pane(&self) -> PaneKey {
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
    pub fn link_window(&self, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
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
    pub fn resize_pane(&self, pane: PaneKey, size: Size) {
        self.emulator
            .with_writer(|writer| commit_pane_resize(self.mux(), writer, pane, size));
    }

    /// Parses `bytes` into a pane's base screen as a detached write through a parser of its own: the screen
    /// changes as pane output changes it, without terminal output, replies or effects (those are the server's).
    pub fn write_base(&self, pane: PaneKey, bytes: &[u8]) {
        let mut screen = self
            .mux()
            .with_registry_and_screens_mut(|_, screens| {
                std::mem::take(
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
    pub fn pop_due(&self, now: Instant) -> Option<DueDeadline> {
        let records = self
            .emulator
            .deadlines()
            .records();
        let cutoff = records
            .borrow()
            .revision_cutoff();
        records
            .borrow_mut()
            .pop_due(now, cutoff)
    }

    pub fn mux(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(MuxBorrowInit {
            mux: &self.mux,
            process: self
                .emulator
                .process(),
            deadlines: self
                .emulator
                .deadlines(),
            globals: &self.globals,
            screens: self
                .emulator
                .screens(),
            widths: self
                .emulator
                .widths(),
            deferred_frees: &self.deferred_frees,
            pending_work: &self.pending_work,
        })
    }

    /// `window_create()` without the UI companion: a registered, indexed window of `size`.
    pub fn window(&self, size: Size) -> WindowKey {
        let windows = Windows::new(self.mux());
        let key = windows.register_window(size.width, size.height, 0, 0);
        windows.finish_window_creation(key);
        key
    }

    /// `window_add_pane()` without the UI companion; the scrollbar style is parsed from literal option values, as
    /// format expansion leaves them unchanged.
    pub fn add_pane(&self, window: WindowKey, other: Option<PaneKey>, flags: SpawnFlags) -> PaneKey {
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
    pub fn split_window(&self, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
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
    pub fn fix_panes(&self, window: WindowKey) {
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

/// The deadline names a layer's tests step through when it reads `MuxBorrow::deadlines()` but does not depend on
/// deadline itself.
pub mod deadline {
    pub use crate::deadline::{DeadlineKind, DeadlineOwner};
}

/// Named forwarders to private `layout::custom` steps.
pub mod custom {
    pub use crate::mux::layout::custom::test_hooks::layout_wrap_body;
}

/// Named forwarders to a pane's crate-private steps, including its private lifecycle steps.
pub mod pane {
    use crate::emulator::PaneScreens;
    use crate::emulator::pane_settings::PaneSettings;
    use crate::kernel::model_key::{PaneKey, WindowKey};
    use crate::kernel::pane_id::PaneId;
    use crate::mux::MuxBorrow;
    use crate::mux::window::Pane;
    use crate::runtime::DeadlineDispatchOrder;

    pub use crate::mux::window::test_hooks::pane::{
        action, advance_lifecycle, enqueue_lifecycle, pending_lifecycle, pending_lifecycle_mut, queue_resize,
        restore_close, take_close, take_queued,
    };

    /// `Pane::new`: the model, its screens, and the resize and sync deadline ranks.
    pub fn new(
        input: MuxBorrow<'_>,
        window: WindowKey,
        width: u32,
        height: u32,
        settings: PaneSettings,
    ) -> (Pane, PaneScreens, DeadlineDispatchOrder, DeadlineDispatchOrder) {
        Pane::new(input, window, width, height, settings)
    }

    /// `Pane::empty`.
    pub fn empty() -> Pane {
        Pane::empty()
    }

    /// `Pane::scrollbar_deadline_order`.
    pub fn scrollbar_deadline_order(pane: &Pane) -> Option<DeadlineDispatchOrder> {
        pane.scrollbar_deadline_order()
    }

    /// `Pane::set_scrollbar_visible`.
    pub fn set_scrollbar_visible(pane: &mut Pane, visible: bool) -> bool {
        pane.set_scrollbar_visible(visible)
    }

    /// `Pane::bind`.
    pub fn bind(pane: &mut Pane, id: PaneId, key: PaneKey) {
        pane.bind(id, key);
    }
}

/// Named forwarders to the crate-private steps of the `Panes` facade.
pub mod panes {
    use crate::kernel::model_key::PaneKey;
    use crate::mux::window::Panes;

    /// `Panes::set_scrollbar_visible`.
    pub fn set_scrollbar_visible(panes: &Panes<'_>, key: PaneKey, visible: bool) -> bool {
        panes.set_scrollbar_visible(key, visible)
    }

    /// `Panes::release_pane`.
    pub fn release_pane(panes: &Panes<'_>, key: PaneKey, source: &[u8]) {
        panes.release_pane(key, source);
    }
}

/// Named forwarders to the private barrier state of a `PaneCloseSet`.
pub mod pane_close_set {
    pub use crate::mux::window::test_hooks::pane_close_set::{failure_reported, pane, started};
}

/// Named forwarders to `PaneRecordsMut`, whose type is crate-private.
pub mod pane_records_mut {
    use crate::kernel::model_key::PaneKey;
    use crate::mux::ModelRegistry;
    use crate::mux::window::{Pane, PaneRecordsMut};

    pub use crate::mux::window::test_hooks::pane_records_mut::insert_pane_order;

    /// `PaneRecordsMut::new(registry).create_pane(pane)`.
    pub fn create_pane(registry: &mut ModelRegistry, pane: Pane) -> PaneKey {
        PaneRecordsMut::new(registry).create_pane(pane)
    }
}

/// Named forwarders to a window's crate-private steps and its private lifecycle slot.
pub mod window {
    use jiff::Timestamp;

    use crate::config::options::OptionStore;
    use crate::kernel::geometry::Size;
    use crate::kernel::model_key::{LayoutNodeKey, PaneKey, WinLinkKey, WindowKey};
    use crate::kernel::mux_id::WindowId;
    use crate::mux::alerts::AlertFlags;
    use crate::mux::window::{ScrollbarMode, ScrollbarPosition, Window};
    use crate::runtime::DeadlineDispatchOrder;

    pub use crate::mux::window::test_hooks::window::{
        pending_lifecycle, pending_lifecycle_mut, start_pending_lifecycle,
    };

    /// `Window::create`.
    pub fn create(
        size: Size,
        pixels: Size,
        orders: (DeadlineDispatchOrder, DeadlineDispatchOrder, DeadlineDispatchOrder),
        options: Box<OptionStore>,
        scrollbar: (ScrollbarMode, ScrollbarPosition),
    ) -> Window {
        Window::create(size, pixels, orders, options, scrollbar)
    }

    /// `Window::bind`.
    pub fn bind(window: &mut Window, id: WindowId, key: WindowKey) {
        window.bind(id, key);
    }

    /// `Window::add_winlink_key`.
    pub fn add_winlink_key(window: &mut Window, key: WinLinkKey) {
        window.add_winlink_key(key);
    }

    /// `Window::alerts_queued`.
    pub fn alerts_queued(window: &Window) -> bool {
        window.alerts_queued()
    }

    /// `Window::add_alerts`.
    pub fn add_alerts(window: &mut Window, flags: AlertFlags) {
        window.add_alerts(flags);
    }

    /// `Window::creation_time`.
    pub fn creation_time(window: &Window) -> Timestamp {
        window.creation_time()
    }

    /// `Window::name_deadline_order`.
    pub fn name_deadline_order(window: &Window) -> Option<DeadlineDispatchOrder> {
        window.name_deadline_order()
    }

    /// `Window::silence_deadline_order`.
    pub fn silence_deadline_order(window: &Window) -> Option<DeadlineDispatchOrder> {
        window.silence_deadline_order()
    }

    /// `Window::last_panes_mut`.
    pub fn last_panes_mut(window: &mut Window) -> &mut Vec<PaneKey> {
        window.last_panes_mut()
    }

    /// `Window::set_active_key`.
    pub fn set_active_key(window: &mut Window, key: Option<PaneKey>) {
        window.set_active_key(key);
    }

    /// `Window::set_size`.
    pub fn set_size(window: &mut Window, size: Size) {
        window.set_size(size);
    }

    /// `Window::set_pixels`.
    pub fn set_pixels(window: &mut Window, pixels: Size) {
        window.set_pixels(pixels);
    }

    /// `Window::set_zoomed`.
    pub fn set_zoomed(window: &mut Window, zoomed: bool) {
        window.set_zoomed(zoomed);
    }

    /// `Window::set_last_layout`.
    pub fn set_last_layout(window: &mut Window, layout: Option<usize>) {
        window.set_last_layout(layout);
    }

    /// `Window::touch_activity`.
    pub fn touch_activity(window: &mut Window) {
        window.touch_activity();
    }

    /// `Window::touch_name_time`.
    pub fn touch_name_time(window: &mut Window, now: Timestamp) {
        window.touch_name_time(now);
    }

    /// `Window::set_layout_root`.
    pub fn set_layout_root(window: &mut Window, root: Option<LayoutNodeKey>) {
        window.set_layout_root(root);
    }

    /// `Window::resize_geometry`.
    pub fn resize_geometry(window: &mut Window, width: u32, height: u32) {
        window.resize_geometry(width, height);
    }
}

/// Named forwarders to `WinLink`'s crate-private steps.
pub mod win_link {
    use crate::kernel::model_key::WindowKey;
    use crate::mux::window::{WinLink, WinLinkFlags};

    /// `WinLink::add_alerts`.
    pub fn add_alerts(link: &mut WinLink, flags: WinLinkFlags) {
        link.add_alerts(flags);
    }

    /// `WinLink::mark_visited`.
    pub fn mark_visited(link: &mut WinLink) {
        link.mark_visited();
    }

    /// `WinLink::link_window`.
    pub fn link_window(link: &mut WinLink, key: WindowKey) {
        link.link_window(key);
    }
}

/// Named forwarder to the crate-private `WinLinksMut` constructor.
pub mod win_links_mut {
    use crate::mux::ModelRegistry;
    use crate::mux::window::WinLinksMut;

    /// `WinLinksMut::new`.
    pub fn new(registry: &mut ModelRegistry) -> WinLinksMut<'_> {
        WinLinksMut::new(registry)
    }
}

/// Named forwarder to `WindowRegistryMut::create_window`.
pub mod window_registry_mut {
    use crate::kernel::model_key::WindowKey;
    use crate::mux::window::{Window, WindowRegistryMut};

    /// `WindowRegistryMut::create_window`.
    pub fn create_window(windows: &mut WindowRegistryMut<'_>, window: Window) -> WindowKey {
        windows.create_window(window)
    }
}

/// Named forwarders to the layout tree's crate-private edits.
pub mod layout_tree {
    use crate::kernel::model_key::{LayoutNodeKey, PaneKey};
    use crate::mux::window::{LayoutCellKind, LayoutTree};

    /// `LayoutTree::create`.
    pub fn create(tree: &mut LayoutTree, parent: Option<LayoutNodeKey>) -> LayoutNodeKey {
        tree.create(parent)
    }

    /// `LayoutTree::set_kind`.
    pub fn set_kind(tree: &mut LayoutTree, cell: LayoutNodeKey, kind: LayoutCellKind) {
        tree.set_kind(cell, kind);
    }

    /// `LayoutTree::pane_key`.
    pub fn pane_key(tree: &LayoutTree, cell: LayoutNodeKey) -> Option<PaneKey> {
        tree.pane_key(cell)
    }

    /// `LayoutTree::append`.
    pub fn append(tree: &mut LayoutTree, parent: LayoutNodeKey, child: LayoutNodeKey) {
        tree.append(parent, child);
    }

    /// `LayoutTree::make_leaf`.
    pub fn make_leaf(tree: &mut LayoutTree, cell: LayoutNodeKey, pane: PaneKey) {
        tree.make_leaf(cell, pane);
    }
}

/// Named forwarders to the registry's crate-private storage, index and pin steps.
pub mod model_registry {
    use crate::kernel::model_key::{PaneKey, SessionKey, WindowKey};
    use crate::kernel::mux_id::SessionId;
    use crate::kernel::owners::{PinError, WindowRemoveError, WindowUseError};
    use crate::kernel::pane_id::PaneId;
    use crate::mux::ModelRegistry;
    use crate::mux::session::Session;
    use crate::mux::window::{Pane, Window, WindowRegistry};

    /// `ModelRegistry::allocate_session_id`.
    pub fn allocate_session_id(registry: &mut ModelRegistry) -> SessionId {
        registry.allocate_session_id()
    }

    /// `ModelRegistry::pin_session`.
    pub fn pin_session(registry: &mut ModelRegistry, key: SessionKey) -> std::result::Result<usize, PinError> {
        registry.pin_session(key)
    }

    /// `ModelRegistry::unpin_session`.
    pub fn unpin_session(registry: &mut ModelRegistry, key: SessionKey) -> std::result::Result<usize, PinError> {
        registry.unpin_session(key)
    }

    /// `ModelRegistry::session_pins`.
    pub fn session_pins(registry: &ModelRegistry, key: SessionKey) -> Option<usize> {
        registry.session_pins(key)
    }

    /// `ModelRegistry::remove_session`.
    pub fn remove_session(registry: &mut ModelRegistry, key: SessionKey) -> Option<Session> {
        registry.remove_session(key)
    }

    /// `ModelRegistry::insert_window`.
    pub fn insert_window(registry: &mut ModelRegistry, value: Window) -> WindowKey {
        registry.insert_window(value)
    }

    /// `ModelRegistry::index_window`.
    pub fn index_window(registry: &mut ModelRegistry, key: WindowKey) -> Option<WindowKey> {
        registry.index_window(key)
    }

    /// `ModelRegistry::detach_window_index`.
    pub fn detach_window_index(registry: &mut ModelRegistry, key: WindowKey) {
        registry.detach_window_index(key);
    }

    /// `ModelRegistry::window_keys`.
    pub fn window_keys(registry: &ModelRegistry) -> impl DoubleEndedIterator<Item = WindowKey> + '_ {
        registry.window_keys()
    }

    /// `ModelRegistry::window_registry`.
    pub fn window_registry(registry: &ModelRegistry) -> WindowRegistry<'_> {
        registry.window_registry()
    }

    /// `ModelRegistry::retain_window_link`.
    pub fn retain_window_link(
        registry: &mut ModelRegistry,
        key: WindowKey,
    ) -> std::result::Result<usize, WindowUseError> {
        registry.retain_window_link(key)
    }

    /// `ModelRegistry::pin_window`.
    pub fn pin_window(
        registry: &mut ModelRegistry,
        key: WindowKey,
    ) -> std::result::Result<usize, WindowUseError> {
        registry.pin_window(key)
    }

    /// `ModelRegistry::take_destroyed_window_if_orphaned`.
    pub fn take_destroyed_window_if_orphaned(
        registry: &mut ModelRegistry,
        key: WindowKey,
    ) -> std::result::Result<Option<Window>, WindowRemoveError> {
        registry.take_destroyed_window_if_orphaned(key)
    }

    /// `ModelRegistry::insert_pane`.
    pub fn insert_pane(registry: &mut ModelRegistry, value: Pane) -> PaneKey {
        registry.insert_pane(value)
    }

    /// `ModelRegistry::allocate_pane_id`.
    pub fn allocate_pane_id(registry: &mut ModelRegistry) -> PaneId {
        registry.allocate_pane_id()
    }

    /// `ModelRegistry::index_pane`.
    pub fn index_pane(registry: &mut ModelRegistry, key: PaneKey) -> Option<PaneKey> {
        registry.index_pane(key)
    }

    /// `ModelRegistry::detach_pane_index`.
    pub fn detach_pane_index(registry: &mut ModelRegistry, key: PaneKey) {
        registry.detach_pane_index(key);
    }

    /// `ModelRegistry::unpin_pane`.
    pub fn unpin_pane(registry: &mut ModelRegistry, key: PaneKey) -> std::result::Result<usize, PinError> {
        registry.unpin_pane(key)
    }

    /// `ModelRegistry::pane_pins`.
    pub fn pane_pins(registry: &ModelRegistry, key: PaneKey) -> Option<usize> {
        registry.pane_pins(key)
    }

    /// `ModelRegistry::remove_pane`.
    pub fn remove_pane(registry: &mut ModelRegistry, key: PaneKey) -> Option<Pane> {
        registry.remove_pane(key)
    }
}

/// Named forwarders to the alert state and facade's crate-private steps.
pub mod alerts {
    use crate::kernel::model_key::WindowKey;
    use crate::mux::alerts::{AlertState, Alerts};

    /// `AlertState::is_fired`.
    pub fn is_fired(state: &AlertState) -> bool {
        state.is_fired()
    }

    /// `Alerts::reset`.
    pub fn reset(alerts: &Alerts<'_>, key: WindowKey) {
        alerts.reset(key);
    }
}

/// Named forwarder to the effect buffer's crate-private append.
pub mod mux_effects {
    use crate::mux::{MuxEffect, MuxEffects};

    /// `MuxEffects::push`.
    pub fn push(effects: &mut MuxEffects, effect: MuxEffect) {
        effects.push(effect);
    }
}

/// Named forwarder to the `Sessions` facade's crate-private lock step.
pub mod sessions {
    use crate::kernel::model_key::SessionKey;
    use crate::mux::session::Sessions;

    /// `Sessions::sync_lock`.
    pub fn sync_lock(sessions: &Sessions<'_>, key: SessionKey, lock_after_seconds: u64) {
        sessions.sync_lock(key, lock_after_seconds);
    }
}

/// Named forwarder to the crate-private pane settings resolution.
pub mod emulator_settings {
    use crate::emulator::pane_settings::PaneSettings;
    use crate::mux::options::OptionView;

    /// `emulator_settings::resolve_pane_settings`.
    pub fn resolve_pane_settings(options: OptionView<'_>) -> PaneSettings {
        crate::mux::emulator_settings::resolve_pane_settings(options)
    }
}

/// The window lifecycle's queued-action type and its private FIFO steps.
pub mod window_pending_lifecycle {
    pub use crate::mux::window::test_hooks::window_pending_lifecycle::{
        WindowQueuedAction, enqueue, has_respawn, new, next_action,
    };
}

/// Named forwarder to a window registry's private reference count.
pub mod window_registry {
    pub use crate::mux::window::test_hooks::window_registry::window_references;
}

/// Named forwarders to a session's crate-private steps, private alert flags and lock rank.
pub mod session {
    use crate::mux::session::{Session, SessionTime};
    use crate::mux::window::WinLinkStack;

    pub use crate::mux::session::test_hooks::session::{flags, lock_deadline_order};

    /// `Session::last_windows_mut`.
    pub fn last_windows_mut(session: &mut Session) -> &mut WinLinkStack {
        session.last_windows_mut()
    }

    /// `Session::touch_activity`.
    pub fn touch_activity(session: &mut Session, time: SessionTime) {
        session.touch_activity(time);
    }

    /// `Session::record_creation_time`.
    pub fn record_creation_time(session: &mut Session, time: SessionTime) {
        session.record_creation_time(time);
    }

    /// `Session::mark_alerted`.
    pub fn mark_alerted(session: &mut Session) -> bool {
        session.mark_alerted()
    }
}
