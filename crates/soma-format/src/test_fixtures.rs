use std::cell::{Cell, RefCell};
use std::cmp;
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use bstr::{BStr, BString};
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_cell::geometry::{Point, Size};
use soma_cell::style::Style;
use soma_client::client_borrow::{ClientBorrow, ClientBorrowInit};
use soma_client::client_flags::ClientFlags;
use soma_client::client_messages::ClientIdentify;
use soma_client::client_state::ClientState;
use soma_client::client_view::ClientView;
use soma_client::file::client_file_owners::ClientFileOwners;
use soma_client::lifecycle::create_client_from_fd;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_emulator::drawing_context::DrawingContext;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::input::parser::input_parser::InputOwner;
use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
use soma_emulator::input::parser::pane::input_parse_screen;
use soma_emulator::input_borrow::InputBorrow;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::target::WriterTarget;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_emulator::writer_dispatch_state::WriterDispatchState;
use soma_grid::history_clock::HistoryClock;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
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
use soma_mux::alerts::{ALERT_RULES, Alerts};
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::emulator_settings::default_emulator_settings;
use soma_mux::layout::layout_tree::step_layout_init;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_effects::MuxEffects;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::pane_mode_facts::PaneModeFacts;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::flags::WinLinkFlags;
use soma_mux::window::panes::Panes;
use soma_mux::window::windows::Windows;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::queue_owner::QueueOwner;
use soma_queue::queue_store::QueueStore;
use soma_resource::io::Io;
use soma_runtime::flow::data_entry_receiver::data_entry;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_runtime::runtime_startup;
use soma_slots::companion_slots::CompanionSlots;
#[cfg(test)]
use soma_test_harness::child_test::ChildTest;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tmux_transport::peers::Peers;
use soma_tty::client_terminal::ClientTerminal;
use soma_tty::term::{TermCaps, TermDiscoveryInput, tty_term_create};
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::turn_clock::TurnClock;
use tokio::task::JoinSet;

use super::format_borrow::{FormatBorrow, FormatBorrowInit};
use super::format_start_state::FormatStartState;
use super::format_tree::{FormatFlags, FormatTree};
use super::jobs::cache_identity::FormatTag;
use super::jobs::format_job::{FormatJob, OwnedFormatBytes};
use super::jobs::format_job_store::FormatJobStore;
use super::pane_presentation_access::{PaneModeKind, PaneModeSummary, PaneModeValue, PanePresentationAccess};

/// Owns the production stores lent to a format tree, without another crate's test fixtures.
pub(crate) struct FormatFixture {
    emulator: EmulatorFixture,
    mux: MuxState,
    globals: ConfigGlobals,
    deferred_frees: DeferredFrees<DeferredFree>,
    pending: PendingWork,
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
    time_locale: TimeLocale,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    presentation: ModelessPresentation,
}

impl DeferredFreeQueue for FormatFixture {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_frees
            .push(deferred, &self.pending);
    }
}

impl FormatFixture {
    /// The reclamation queue the driver would drain at its next safe point.
    pub(crate) fn deferred_frees(&self) -> &DeferredFrees<DeferredFree> {
        &self.deferred_frees
    }

    /// The role's wakeup and shutdown state.
    pub(crate) fn pending_work(&self) -> &PendingWork {
        &self.pending
    }

    /// Fresh stores without option defaults, POSIX time formatting and the epoch as start time, as an empty role root
    /// starts.
    pub(crate) fn new() -> Self {
        Self {
            emulator: EmulatorFixture::new(),
            mux: MuxState::new(),
            globals: ConfigGlobals::new(),
            deferred_frees: DeferredFrees::default(),
            pending: PendingWork::default(),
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
            time_locale: TimeLocale::POSIX,
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::new(BString::default()),
            presentation: ModelessPresentation,
        }
    }

    /// A fresh fixture with a socket path, the one server value a bare tree still reads when it visits every builtin.
    pub(crate) fn armed() -> Self {
        let fixture = Self::new();
        *fixture
            .socket_path
            .borrow_mut() = BString::from(b"/nonexistent/soma-format-entry-tests");
        fixture
    }

    /// The format bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> FormatBorrow<'_> {
        self.borrow_presenting(&self.presentation)
    }

    /// The format bundle with `presentation` answering pane presentation queries: a layer above that owns pane modes
    /// passes its own pane state, as the role root passes ui's.
    pub(crate) fn borrow_presenting<'a>(
        &'a self,
        presentation: &'a dyn PanePresentationAccess,
    ) -> FormatBorrow<'a> {
        FormatBorrow::new(FormatBorrowInit {
            clients: ClientBorrow::new(ClientBorrowInit {
                mux: self.mux(),
                clients: &self.clients,
                files: &self.files,
                queue: &self.queue,
                bindings: &self.bindings,
                characters: &self
                    .emulator
                    .resources
                    .characters,
                config: &self.config,
                tty: &self.tty,
                pending_work: &self.pending,
                clock: &self.clock,
                home: &self.home,
                root: RootId::from_raw(NonZeroU64::MIN),
            }),
            jobs: &self.jobs,
            starts: &self.starts,
            job_requests: &self.job_requests,
            buffers: &self
                .emulator
                .buffers,
            time_locale: &self.time_locale,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self
                .emulator
                .style_links,
            presentation,
        })
    }

    /// A targetless tree with no job context, built with the same constructor as the root's `formats::tree`.
    pub(crate) fn tree(&self) -> Box<FormatTree<'_>> {
        FormatTree::new_no_jobs(self.borrow(), None, None, FormatTag::None, FormatFlags::empty())
    }

    /// Borrows the lower-layer model stores shared by this fixture's format and client bundles.
    pub(crate) fn mux(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(MuxBorrowInit {
            mux: &self.mux,
            process: &self
                .emulator
                .process,
            streams: &self
                .emulator
                .streams,
            ranks: &self
                .emulator
                .ranks,
            turn_time: &self.turn_time,
            globals: &self.globals,
            screens: &self
                .emulator
                .screens,
            widths: &self
                .emulator
                .resources
                .widths,
            deferred_frees: self,
        })
    }

    /// Admits a real socket without completing identification.
    pub(crate) fn unidentified_client(&self) -> ClientKey {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        // Peer admission and runtime I/O share one readiness queue, as in the role driver.
        let ready = Arc::default();
        let mut peers = Peers::new(Arc::clone(&ready));
        let mut resources = IoResources::default();
        let mut tasks = JoinSet::new();
        let (data, _receiver) = data_entry();
        let (events, _events_receiver) = job_event_channel();
        let mut requested = false;
        let io = IoContext::new(&mut resources, &mut tasks, &data, &ready, &mut requested);

        let mut jobs = JobRegistry::default();
        let mut io = JobIo::new(io, &mut jobs, &events);
        let (socket, _peer) = UnixStream::pair().unwrap();
        let clients = self
            .borrow()
            .clients();
        let key = create_client_from_fd(clients, socket.into(), &mut peers, &mut io);
        // Format tests keep the identity and owner pin, not transport or key-table leases.
        let view = ClientView::new(clients, key);
        view.close_loss_peer();
        view.update(|client| {
            if let Some(table) = client.clear_key_table() {
                table.release();
            }
        });
        key
    }

    /// A named, unstarted client with no session attachment.
    pub(crate) fn client(&self, name: &[u8]) -> ClientKey {
        self.client_with(name, ClientFlags::empty(), None)
    }

    /// Commits identification and sets only the flags and attachment required by the scenario.
    pub(crate) fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        let key = self.unidentified_client();
        let clients = self
            .borrow()
            .clients();
        let identify = ClientIdentify::new(clients, key);
        identify.ttyname(name);
        identify.finish();
        clients.with_registry_and_clients_mut(|models, clients| {
            let client = clients
                .client_mut(key)
                .unwrap();
            // These scenes deliberately leave TERM unreported, independently of the visible client name.
            client
                .terminal_mut()
                .clear_identity();
            client.apply_flags(flags, ClientFlags::all() & !flags);
            client.set_session(session.and_then(|key| models.session(key)));
        });
        key
    }

    /// Registers the next session identity without sampling creation time.
    pub(crate) fn session(&self, name: &[u8]) -> SessionKey {
        let id = self
            .mux()
            .with_registry(ModelRegistry::next_session_id);
        register_session_at(self.mux(), id, name, 0)
    }

    /// Registers a window before the optional activity completion step.
    pub(crate) fn window(&self, size: Size) -> WindowKey {
        install_non_command_defaults(&self.globals);
        Windows::new(self.mux()).register_window(size.width, size.height, 0, 0)
    }

    /// Registers and finishes a pane, including its process and screen companions.
    pub(crate) fn add_pane(&self, window: WindowKey, previous: Option<PaneKey>, flags: SpawnFlags) -> PaneKey {
        let panes = Panes::new(self.mux());
        let pane = panes.register_pane(window, previous, 0, flags);
        panes.finish_pane(
            pane,
            Style::default(),
            self.emulator
                .screen_resources(),
        )
    }

    /// Creates one selected pane without a session or layout.
    pub(crate) fn model_pane(&self, size: Size) -> PaneKey {
        let window = self.window(size);
        let pane = self.add_pane(window, None, SpawnFlags::empty());
        self.mux()
            .with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane))
            });
        pane
    }

    /// Parses ordinary terminal bytes into the pane's base screen without emitting output.
    pub(crate) fn write_base(&self, pane: PaneKey, bytes: &[u8]) {
        let screen = WriterScreen::Moved {
            store: &self
                .emulator
                .screens,
            pane,
            screen: Some(
                self.emulator
                    .screens
                    .take_base(pane),
            ),
        };
        self.emulator
            .with_writer(
                self.turn_time
                    .now(),
                |writer| {
                    let input = InputBorrow::paneless(
                        &self
                            .emulator
                            .emulator,
                        writer,
                        &self
                            .emulator
                            .buffers,
                    );
                    let parser = InputParserHandle::new(input, InputOwner::default());
                    self.emulator
                        .emulator
                        .with_input_parser(parser.owner(), |state| {
                            input_parse_screen(input, state, screen, None, WriterTarget::Detached, bytes);
                        })
                        .unwrap();
                    parser.release(input);
                },
            );
    }

    /// A laid-out 20-by-5 pane in its own current session window.
    pub(crate) fn linked_pane(&self) -> PaneKey {
        let pane = self.model_pane(Size {
            width: 20,
            height: 5,
        });
        let mux = self.mux();
        let window = mux.with_registry(|models| {
            models
                .pane(pane)
                .unwrap()
                .window_key()
                .unwrap()
        });
        step_layout_init(mux, window, pane);
        let session = self.session(b"input-fixture");
        let sessions = Sessions::new(mux);
        let link = sessions
            .link_window(session, window, 0)
            .unwrap();
        sessions.commit_current(session, Some(link));
        pane
    }

    /// A three-pane window for live target selection, current only if the session has no current link.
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
            .with_registry_mut(|models| {
                let window = models
                    .window_mut(window)
                    .unwrap();
                window.rename(BString::from(name));
                window
                    .options_mut()
                    .set_number(b"pane-base-index", 1);
                window
                    .options_mut()
                    .set_number(b"pane-border-status", 0);
                window.set_active(Some(window.panes()[0]));
            });
        let sessions = Sessions::new(self.mux());
        let link = sessions
            .link_window(session, window, index)
            .unwrap();
        if self
            .mux()
            .with_registry(|models| {
                models
                    .session(session)
                    .unwrap()
                    .current_key()
                    .is_none()
            })
        {
            sessions.commit_current(session, Some(link));
        }
        link
    }

    /// Discovers a registered terminal from the minimal required terminfo capabilities.
    pub(crate) fn term(&self, name: &[u8]) -> Box<TermCaps> {
        discover_term(&self.tty, &mut ClientTerminal::new(), name, Vec::new())
    }

    /// Exercises configured feature parsing, including exclusions, on the real terminal owner.
    pub(crate) fn add_terminal_features(&self, terminal: &mut ClientTerminal, names: &[u8]) {
        let mut entry = b"*:".to_vec();
        entry.extend(
            names
                .iter()
                .map(|&byte| if byte == b',' { b':' } else { byte }),
        );
        discover_term(&self.tty, terminal, b"fixture", vec![entry.into()]).release(&self.tty);
    }
}

/// Discovers without VT100 inference so unrelated capabilities cannot affect assertions.
fn discover_term(
    tty: &TtyState,
    terminal: &mut ClientTerminal,
    name: &[u8],
    features: Vec<BString>,
) -> Box<TermCaps> {
    tty_term_create(
        tty,
        terminal,
        TermDiscoveryInput {
            client_name: name,
            name,
            capabilities: &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            colorterm: None,
            configured_features: features,
            overrides: Vec::new(),
        },
    )
    .term
    .unwrap()
}

/// Installs missing schema defaults without overwriting scenario-specific options.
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
                && store
                    .get_only(
                        definition
                            .name
                            .as_bytes(),
                    )
                    .is_none()
            {
                store.set_default(definition, None);
            }
        }
    }
}

/// Consumes real identities up to the requested public ID, then registers the named session.
pub(crate) fn register_session_at(mux: MuxBorrow<'_>, id: u32, name: &[u8], pins: usize) -> SessionKey {
    let sessions = Sessions::new(mux);
    while mux.with_registry(ModelRegistry::next_session_id) < id {
        sessions.register_session(session_init(b"skipped"));
    }
    let key = sessions.register_session(session_init(name));
    for _ in 1..pins {
        sessions.pin(key, b"fixture");
    }
    if pins == 0 {
        sessions.unpin(key, b"fixture");
    }
    key
}

/// Session inputs deliberately omit creation completion and local defaults.
fn session_init(name: &[u8]) -> SessionInit<'_> {
    SessionInit {
        prefix: None,
        name: Some(name),
        cwd: None,
        environment: Box::default(),
        options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
        termios: None,
    }
}

/// Marks alerts through the same per-link rule steps as server delivery.
pub(crate) fn add_link_alerts(mux: MuxBorrow<'_>, link: WinLinkKey, flags: WinLinkFlags) {
    let mut effects = MuxEffects::default();
    for rule in &ALERT_RULES {
        if flags.intersects(WinLinkFlags::from(rule.flag())) {
            Alerts::new(mux).step_link(link, rule, &mut effects);
        }
    }
    // These tests inspect format-visible model facts; no UI or notification sink is installed.
    for _ in effects.drain() {}
}

/// Parses argv through the production command catalogue and shares the list with queue items.
pub(crate) fn command_list(groups: &ListGroupIssuer, widths: &Rc<WidthTable>, words: &[&[u8]]) -> Rc<CmdList> {
    let mut list = CmdList::new(groups, widths);
    let mut words = words
        .iter()
        .map(|word| ArgValue::from(*word))
        .collect::<Vec<_>>();
    registration::append_parsed(&mut list, &mut words, None, 0, CmdParseFlags::empty()).unwrap();
    list.start_group(groups);
    Rc::new(list)
}

/// Drains both ordering and ownership for clientless command items created by these tests.
pub(crate) fn discard_global_queue(queue: &QueueStore) {
    let items = queue.with_queue(QueueOwner::Global, |order| {
        order
            .items()
            .iter()
            .copied()
            .collect::<Vec<_>>()
    });
    for id in items {
        queue.with_queue(QueueOwner::Global, |order| order.remove(id));
        drop(queue.remove_item(id));
    }
}

impl Default for FormatFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FormatFixture {
    fn drop(&mut self) {
        self.borrow()
            .with_clients_mut(|clients| {
                for key in clients.client_keys() {
                    if let Some(term) = clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .take_term()
                    {
                        term.release(&self.tty);
                    }
                }
            });
    }
}

/// Issues a session identity through production registration, without publishing a name or activity sample.
pub(crate) fn register_session(mux: MuxBorrow<'_>) -> SessionKey {
    Sessions::new(mux).register_session(SessionInit {
        prefix: None,
        name: Some(b"format-fixture"),
        cwd: None,
        environment: Box::default(),
        options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
        termios: None,
    })
}

/// Shared screen resources and detached writer inputs built through production constructors.
pub(crate) struct EmulatorFixture {
    resources: ScreenResources,
    style_links: StyleHyperlinkStore,
    screens: PaneScreenStore,
    emulator: EmulatorState,
    ranks: DispatchOrders,
    process: PaneProcessState,
    streams: PaneStreamState,
    buffers: BufferState,
}

impl EmulatorFixture {
    fn new() -> Self {
        let widths = Rc::default();
        let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        let settings = default_emulator_settings();
        Self {
            resources: ScreenResources {
                widths,
                characters: Rc::default(),
                hyperlink_store: Rc::clone(&hyperlink_store),
                extended_keys: settings.extended_keys,
            },
            style_links: StyleHyperlinkStore::with_store(hyperlink_store),
            screens: PaneScreenStore::default(),
            emulator: EmulatorState::new(settings),
            ranks: DispatchOrders::default(),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::default())),
            buffers: BufferState::default(),
        }
    }

    /// Shares the same character, width and hyperlink resources as the format bundle.
    pub(crate) fn screen_resources(&self) -> ScreenResources {
        self.resources
            .clone()
    }

    /// Detached drawing must never emit terminal output; timers are armed from the caller's turn time `now`.
    pub(crate) fn with_writer<R>(&self, now: Instant, write: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
        write(WriterBorrow::new(
            &self.screens,
            &self.emulator,
            &self.ranks,
            now,
            &DetachedOutput,
            HistoryClock {
                current_time: 0,
                start_time_seconds: 0,
            },
            None,
        ))
    }
}

struct DetachedOutput;

impl ScreenOutput for DetachedOutput {
    fn install_pane_target(&self, _: &mut DrawingContext, _: PaneKey) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn pane_needs_sync(&self, _: PaneKey) -> bool {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn send(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: ScreenOutputCommand<'_>,
        _: &mut DrawingContext,
    ) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn redraw_line(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn redraw_pane(&self, _: &mut WriterDispatchState, _: &mut WriterScreen<'_>, _: &mut DrawingContext) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn dispatch_or_redraw(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: ScreenOutputCommand<'_>,
        _: Redraw,
    ) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn redraw(&self, _: &DrawingContext, _: u32, _: u32) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn pane_is_obscured(&self, _: PaneKey) -> bool {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn uncovered_ranges(&self, _: PaneKey, _: &mut WriterScreen<'_>, _: i32, _: i32, _: u32) -> DrawingRanges {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn pane_offset(&self, _: PaneKey) -> Point<i32> {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn cursor_moved(&self, _: PaneKey) {
        unreachable!("detached format drawing must not emit terminal output")
    }
    fn send_sync_scroll(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        unreachable!("detached format drawing must not emit terminal output")
    }
}

/// The pane presentation of a role with no pane in any mode. Answers only from lower-layer data, as the ui's
/// presentation answers for a pane without a mode: default facts, an empty mode stack, the base screen (a default
/// screen for a pane without screens), no search and no mode values.
pub(crate) struct ModelessPresentation;

impl ModelessPresentation {
    fn with_base_screen<R>(screens: Option<&PaneScreens>, read: impl FnOnce(&Screen) -> R) -> R {
        match screens {
            Some(screens) => read(screens.base()),
            None => read(&Screen::default()),
        }
    }
}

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
        mux.assert_registry_unborrowed();
        screens.assert_unborrowed();
        let registry = mux
            .registry()
            .borrow();
        let screens = screens.borrow();
        if registry
            .pane(pane)
            .is_some()
        {
            Self::with_base_screen(screens.get(pane), read);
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
    ) -> cmp::Ordering {
        Self::with_base_screen(screens.get(left), |left| {
            Self::with_base_screen(screens.get(right), |right| {
                left.title()
                    .cmp(right.title())
            })
        })
    }
}

/// An idle job built through the same constructor as the expansion cache.
pub(super) fn format_job_registry_fixture() -> FormatJob {
    FormatJob::new(
        None,
        OwnedFormatBytes::from_payload(b"printf old"),
        OwnedFormatBytes::from_payload(b"printf old"),
    )
}

/// A callback source with an independent counter for each test.
#[cfg(test)]
pub(super) struct LazySource {
    calls: AtomicUsize,
    value: Option<&'static [u8]>,
}

#[cfg(test)]
impl LazySource {
    pub(super) const fn new(value: Option<&'static [u8]>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            value,
        }
    }

    pub(super) fn produce(&self) -> Option<BString> {
        self.calls
            .fetch_add(1, Ordering::SeqCst);
        self.value
            .map(BString::from)
    }

    pub(super) fn calls(&self) -> usize {
        self.calls
            .load(Ordering::SeqCst)
    }
}

/// Reruns `test` in a child per time zone, unless this process is that child; returns the child's zone.
#[cfg(test)]
pub(super) fn timezone_test(test: &str, zones: &[&str]) -> Option<String> {
    use std::env;
    if let Ok(zone) = env::var("SOMA_FORMAT_TIME_ZONE") {
        return Some(zone);
    }
    for zone in zones {
        let output = ChildTest::new(test)
            .env("TZ", zone)
            .env("LC_ALL", "C")
            .env("SOMA_FORMAT_TIME_ZONE", zone)
            .output();
        assert!(
            output
                .status
                .success(),
            "{zone}: {output:?}"
        );
    }
    None
}
