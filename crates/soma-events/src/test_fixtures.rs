//! Private event scenarios assembled from production stores and constructors.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use bstr::{BStr, BString};
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_cell::geometry::Size;
use soma_cell::style::Style;
use soma_client::client_borrow::{ClientBorrow, ClientBorrowInit};
use soma_client::client_messages::ClientIdentify;
use soma_client::client_state::ClientState;
use soma_client::file::client_file_owners::ClientFileOwners;
use soma_client::lifecycle;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_emulator::option_choices::ExtendedKeys;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_format::format_borrow::{FormatBorrow, FormatBorrowInit};
use soma_format::format_start_state::FormatStartState;
use soma_format::format_tree::FormatTree;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_format::pane_presentation_access::{
    PaneModeKind, PaneModeSummary, PaneModeValue, PanePresentationAccess,
};
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::{ClientKey, HookMonitorKey, MonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::root_id::RootId;
use soma_job::job_io::JobIo;
use soma_job::job_registry::JobRegistry;
use soma_job::job_requests::JobRequests;
use soma_job::job_transport::job_event_channel;
use soma_language::arg_value::ArgValue;
use soma_language::catalogue::registration;
use soma_language::cmd_list::CmdList;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_language::list_group_issuer::ListGroupIssuer;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::pane_mode_facts::PaneModeFacts;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::panes::Panes;
use soma_mux::window::windows::Windows;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::queue_store::QueueStore;
use soma_resource::io::Io;
use soma_runtime::flow::data_entry_receiver::data_entry;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_runtime::runtime_startup;
use soma_slots::companion_slots::CompanionSlots;
use soma_slots::slot_map::SlotMap;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tmux_transport::peers::Peers;
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::turn_clock::TurnClock;
use tokio::task::JoinSet;

use crate::event_dispatch_state::EventDispatchState;
use crate::event_monitor_state::EventMonitorState;
use crate::events_borrow::EventsBorrow;
use crate::hooks::hook_monitor_registry::HookMonitorRegistry;
use crate::monitor::monitor_borrow::MonitorBorrow;
use crate::monitor::monitor_set::MonitorSet;

/// Owns the stores lent to event operations; presentation is injected without depending on UI or foreign fixtures.
pub(crate) struct EventsFixture {
    mux: MuxState,
    process: PaneProcessState,
    streams: PaneStreamState,
    ranks: DispatchOrders,
    globals: ConfigGlobals,
    screens: PaneScreenStore,
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    hyperlinks: Rc<RefCell<HyperlinkStore>>,
    style_links: StyleHyperlinkStore,
    deferred_frees: DeferredFrees<DeferredFree>,
    pending_work: PendingWork,
    clients: ClientState,
    files: ClientFileOwners,
    queue: QueueStore,
    bindings: KeyBindings,
    config: ConfigState,
    tty: TtyState,
    clock: TurnClock,
    turn_time: TurnTime,
    home: HomeDirectory,
    jobs: FormatJobStore,
    starts: FormatStartState,
    job_requests: JobRequests,
    buffers: BufferState,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    presentation: ModelessPresentation,
    monitors: EventMonitorState,
    dispatch: EventDispatchState,
    hook_monitors: HookMonitorRegistry,
}

impl DeferredFreeQueue for EventsFixture {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_frees
            .push(deferred, &self.pending_work);
    }
}

impl EventsFixture {
    /// Fresh stores without option defaults or hook events, as an empty role root starts them.
    pub(crate) fn new() -> Self {
        let widths = Rc::new(WidthTable::default());
        let hyperlinks = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        Self {
            mux: MuxState::new(),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::default())),
            ranks: DispatchOrders::default(),
            globals: ConfigGlobals::new(),
            screens: PaneScreenStore::default(),
            widths,
            characters: Rc::new(LoggedCharacterTable::default()),
            style_links: StyleHyperlinkStore::with_store(Rc::clone(&hyperlinks)),
            hyperlinks,
            deferred_frees: DeferredFrees::default(),
            pending_work: PendingWork::default(),
            clients: ClientState::new(),
            files: ClientFileOwners::new(),
            queue: QueueStore::new(),
            bindings: KeyBindings::new(),
            config: ConfigState::new(),
            tty: TtyState::new(),
            clock: TurnClock::default(),
            turn_time: TurnTime::new(Instant::now()),
            home: HomeDirectory::default(),
            jobs: FormatJobStore::new(),
            starts: FormatStartState::new(),
            job_requests: JobRequests::new(),
            buffers: BufferState::default(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::default(),
            presentation: ModelessPresentation,
            monitors: EventMonitorState::new(),
            dispatch: EventDispatchState::new(),
            hook_monitors: HookMonitorRegistry::default(),
        }
    }

    /// The events bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> EventsBorrow<'_> {
        let mux = MuxBorrow::new(MuxBorrowInit {
            mux: &self.mux,
            process: &self.process,
            streams: &self.streams,
            ranks: &self.ranks,
            turn_time: &self.turn_time,
            globals: &self.globals,
            screens: &self.screens,
            widths: &self.widths,
            deferred_frees: self,
        });
        let clients = ClientBorrow::new(ClientBorrowInit {
            mux,
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue,
            bindings: &self.bindings,
            characters: &self.characters,
            config: &self.config,
            tty: &self.tty,
            pending_work: &self.pending_work,
            clock: &self.clock,
            home: &self.home,
            root: RootId::from_raw(NonZeroU64::MIN),
        });
        let formats = FormatBorrow::new(FormatBorrowInit {
            clients,
            jobs: &self.jobs,
            starts: &self.starts,
            job_requests: &self.job_requests,
            buffers: &self.buffers,
            time_locale: &TimeLocale::POSIX,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self.style_links,
            presentation: &self.presentation,
        });
        EventsBorrow::new(MonitorBorrow::new(formats, &self.monitors), &self.dispatch, &self.hook_monitors)
    }

    /// Publishes a named session with locking and status disabled, without an upper-layer status cache.
    pub(crate) fn session(&self, name: &[u8]) -> SessionKey {
        let sessions = Sessions::new(
            self.borrow()
                .mux(),
        );
        let key = sessions.register_session(session_init(name));
        sessions.finish_session_creation(key);
        sessions.unpin(key, b"fixture");
        key
    }

    /// Registers a client through socket admission, then commits its raw name through identification.
    pub(crate) fn client(&self, name: &[u8]) -> ClientKey {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut resources = IoResources::default();
        let mut tasks = JoinSet::new();
        let (data, _data_receiver) = data_entry();
        let ready = Arc::default();
        let mut turn_requested = false;
        let runtime_io = IoContext::new(&mut resources, &mut tasks, &data, &ready, &mut turn_requested);

        let mut jobs = JobRegistry::default();
        let (job_events, _job_receiver) = job_event_channel();
        let mut io = JobIo::new(runtime_io, &mut jobs, &job_events);
        let mut peers = Peers::new(Arc::clone(&ready));
        let (socket, _peer) = UnixStream::pair().unwrap();
        let clients = self
            .borrow()
            .clients();
        let key = lifecycle::create_client_from_fd(clients, socket.into(), &mut peers, &mut io);
        let identify = ClientIdentify::new(clients, key);
        identify.ttyname(name);
        let _ = identify.finish();
        key
    }

    /// Registers an empty window using the production option and identity rules.
    pub(crate) fn window(&self, size: Size) -> WindowKey {
        let windows = Windows::new(
            self.borrow()
                .mux(),
        );
        let key = windows.register_window(size.width, size.height, 0, 0);
        windows.finish_window_creation(key);
        key
    }

    /// Completes pane registration with the literal default style and shared screen resources.
    pub(crate) fn add_pane(&self, window: WindowKey, previous: Option<PaneKey>) -> PaneKey {
        let panes = Panes::new(
            self.borrow()
                .mux(),
        );
        let pane = panes.register_pane(window, previous, 0, SpawnFlags::empty());
        panes.finish_pane(
            pane,
            Style::default(),
            ScreenResources {
                widths: Rc::clone(&self.widths),
                characters: Rc::clone(&self.characters),
                hyperlink_store: Rc::clone(&self.hyperlinks),
                extended_keys: ExtendedKeys::Off,
            },
        )
    }

    /// Supplies a real pane target for hook selection; no renderer or command execution is involved.
    pub(crate) fn link_window(&self, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
        let window = self.window(Size {
            width: 80,
            height: 24,
        });
        let pane = self.add_pane(window, None);
        let mux = self
            .borrow()
            .mux();
        mux.with_registry_mut(|models| {
            let window = models
                .window_mut(window)
                .unwrap();
            window.rename(BString::from(name));
            window.set_active(Some(pane));
        });
        let sessions = Sessions::new(mux);
        let link = sessions
            .link_window(session, window, index)
            .unwrap();
        sessions.commit_current(session, Some(link));
        link
    }

    /// Rebinds a fixture link while retaining both windows' construction pins, without server teardown.
    pub(crate) fn rebind_window(&self, link: WinLinkKey, window: WindowKey) {
        let mux = self
            .borrow()
            .mux();
        let previous = mux.with_registry(|models| {
            models
                .winlink(link)
                .unwrap()
                .window_key()
                .unwrap()
        });
        let windows = Windows::new(mux);
        windows.unbind_link(link, previous);
        mux.with_registry_mut(|models| {
            models
                .release_window_link(previous)
                .unwrap()
        });
        windows.bind_link(link, window);
    }

    /// Runs one short exclusive borrow of the monitor sets; it must end before a monitor callback runs.
    pub(crate) fn with_monitors_mut<R>(
        &self,
        update: impl FnOnce(&mut SlotMap<MonitorKey, MonitorSet>) -> R,
    ) -> R {
        update(
            &mut self
                .monitors
                .registry()
                .borrow_mut(),
        )
    }
}

impl Default for EventsFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// Installs schema-owned values only; command defaults need a parser and are irrelevant to these scenarios.
pub(crate) fn install_non_command_defaults(globals: &ConfigGlobals) {
    for (scope, store) in [
        (OptionScope::SERVER, globals.global_options()),
        (OptionScope::SESSION, globals.global_session_options()),
        (OptionScope::WINDOW, globals.global_window_options()),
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

/// Parses one command with the production catalogue and the role's own list-group issuer.
pub(crate) fn command_list(groups: &ListGroupIssuer, widths: &Rc<WidthTable>, words: &[&[u8]]) -> Rc<CmdList> {
    let mut list = CmdList::new(groups, widths);
    let mut words: Vec<_> = words
        .iter()
        .map(|word| ArgValue::from(*word))
        .collect();
    registration::append_parsed(&mut list, &mut words, None, 0, CmdParseFlags::empty()).unwrap();
    list.start_group(groups);
    Rc::new(list)
}

/// Issues an actual generation for tests that need a recipient identity but do not resolve its metadata.
pub(crate) fn hook_key() -> HookMonitorKey {
    SlotMap::<HookMonitorKey, ()>::new().insert(())
}

/// Allocates real session identities up to the requested public ID without reaching into registry internals.
pub(crate) fn register_session(mux: MuxBorrow<'_>, id: u32, name: &[u8], pins: usize) -> SessionKey {
    let sessions = Sessions::new(mux);
    while mux.with_registry(ModelRegistry::next_session_id) < id {
        let skipped = sessions.register_session(session_init(b"skipped"));
        sessions.unpin(skipped, b"fixture");
    }
    let key = sessions.register_session(session_init(name));
    for _ in 1..pins {
        sessions.pin(key, b"fixture");
    }
    key
}

fn session_init(name: &[u8]) -> SessionInit<'_> {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    SessionInit {
        prefix: None,
        name: Some(name),
        cwd: None,
        environment: Box::default(),
        options,
        termios: None,
    }
}

/// Injected presentation for event tests: live panes have no modes, and their visible screen is the base.
struct ModelessPresentation;

impl PanePresentationAccess for ModelessPresentation {
    fn pane_mode_facts(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeFacts> {
        models.pane(pane)?;
        Some(PaneModeFacts::default())
    }

    fn visit_visible_pane_screen(
        &self,
        mux: &MuxState,
        screens: &PaneScreenStore,
        pane: PaneKey,
        read: &mut dyn FnMut(&Screen),
    ) {
        if mux
            .borrow_registry()
            .pane(pane)
            .is_some()
        {
            screens.with_pane(pane, |screens| read(screens.base()));
        }
    }

    fn with_pane_search(&self, _pane: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool)) {
        read(None, false);
    }

    fn pane_mode_summary(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeSummary> {
        models.pane(pane)?;
        Some(PaneModeSummary {
            count: 0,
            kind: PaneModeKind::Other,
            name: None,
        })
    }

    fn pane_mode_value(
        &self,
        _pane: PaneKey,
        _value: PaneModeValue,
        _options: OptionView<'_>,
    ) -> Option<BString> {
        None
    }

    fn copy_word(&self, _pane: PaneKey, _separators: &[u8], _x: u32, _y: u32) -> Option<BString> {
        None
    }

    fn copy_line(&self, _pane: PaneKey, _y: u32) -> Option<BString> {
        None
    }

    fn copy_hyperlink(&self, _pane: PaneKey, _x: u32, _y: u32) -> Option<BString> {
        None
    }

    fn add_pane_mode_defaults(
        &self,
        _pane: PaneKey,
        _options: OptionView<'_>,
        _start_time_seconds: i64,
        _tree: &mut FormatTree<'_>,
    ) {
    }

    fn compare_pane_titles(
        &self,
        screens: &CompanionSlots<PaneKey, PaneScreens>,
        left: PaneKey,
        right: PaneKey,
    ) -> Ordering {
        let title = |key| {
            screens
                .get(key)
                .map(|screens| {
                    screens
                        .base()
                        .title()
                })
        };
        title(left).cmp(&title(right))
    }
}
