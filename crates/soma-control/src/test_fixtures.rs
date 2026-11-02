//! Private control fixtures assembled from production stores and constructors.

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
use soma_client::client::Client;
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
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_events::event_monitor_state::EventMonitorState;
use soma_events::events_borrow::EventsBorrow;
use soma_events::hooks::hook_monitor_registry::HookMonitorRegistry;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_format::format_borrow::{FormatBorrow, FormatBorrowInit};
use soma_format::format_start_state::FormatStartState;
use soma_format::format_tree::FormatTree;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_format::pane_presentation_access::{PaneModeSummary, PaneModeValue, PanePresentationAccess};
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::{ClientKey, PaneKey, SessionKey};
use soma_id::root_id::RootId;
use soma_job::job_io::JobIo;
use soma_job::job_registry::JobRegistry;
use soma_job::job_requests::JobRequests;
use soma_job::job_transport::job_event_channel;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::pane_mode_facts::PaneModeFacts;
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

use super::control_borrow::ControlBorrow;
use super::control_state::{ControlBlockKind, ControlState};
use super::control_store::ControlStore;

/// The concrete stores borrowed by control, without exporting another crate's test fixture.
pub(crate) struct ControlFixture {
    store: ControlStore,
    clients: ClientState,
    files: ClientFileOwners,
    queue: QueueStore,
    bindings: KeyBindings,
    config: ConfigState,
    tty: TtyState,
    clock: TurnClock,
    turn_time: TurnTime,
    home: HomeDirectory,
    mux: MuxState,
    process: PaneProcessState,
    streams: PaneStreamState,
    ranks: DispatchOrders,
    globals: ConfigGlobals,
    screens: PaneScreenStore,
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    deferred: DeferredFrees<DeferredFree>,
    pending: PendingWork,
    jobs: FormatJobStore,
    starts: FormatStartState,
    job_requests: JobRequests,
    buffers: BufferState,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    style_links: StyleHyperlinkStore,
    monitors: EventMonitorState,
    dispatch: EventDispatchState,
    hook_monitors: HookMonitorRegistry,
}

impl DeferredFreeQueue for ControlFixture {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred
            .push(deferred, &self.pending);
    }
}

impl ControlFixture {
    /// Fresh stores without option defaults, as an empty role root starts them.
    pub(crate) fn new() -> Self {
        Self {
            store: ControlStore::new(),
            clients: ClientState::new(),
            files: ClientFileOwners::new(),
            queue: QueueStore::new(),
            bindings: KeyBindings::default(),
            config: ConfigState::new(),
            tty: TtyState::new(),
            clock: TurnClock::default(),
            turn_time: TurnTime::new(Instant::now()),
            home: HomeDirectory::default(),
            mux: MuxState::new(),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::default())),
            ranks: DispatchOrders::default(),
            globals: ConfigGlobals::new(),
            screens: PaneScreenStore::default(),
            widths: Rc::default(),
            characters: Rc::default(),
            deferred: DeferredFrees::default(),
            pending: PendingWork::default(),
            jobs: FormatJobStore::new(),
            starts: FormatStartState::new(),
            job_requests: JobRequests::new(),
            buffers: BufferState::default(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::default(),
            style_links: StyleHyperlinkStore::with_store(Rc::new(RefCell::new(HyperlinkStore::new(
                Rc::default(),
            )))),
            monitors: EventMonitorState::new(),
            dispatch: EventDispatchState::new(),
            hook_monitors: HookMonitorRegistry::default(),
        }
    }

    /// The control bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> ControlBorrow<'_> {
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
            pending_work: &self.pending,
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
            presentation: &NoPanePresentation,
        });
        let events =
            EventsBorrow::new(MonitorBorrow::new(formats, &self.monitors), &self.dispatch, &self.hook_monitors);
        ControlBorrow::new(events, &self.store)
    }

    /// Installs every non-command option default, as the root's option initialization does.
    pub(crate) fn install_option_defaults(&self) {
        for definition in OPTIONS_TABLE {
            if definition
                .kind
                .is_command()
            {
                continue;
            }
            let options = if definition
                .scope
                .contains(OptionScope::SERVER)
            {
                self.globals
                    .global_options()
            } else if definition
                .scope
                .contains(OptionScope::SESSION)
            {
                self.globals
                    .global_session_options()
            } else {
                self.globals
                    .global_window_options()
            };
            options
                .borrow_mut()
                .set_default(definition, None);
        }
    }

    /// Inserts a named client with no flags and no session.
    pub(crate) fn client(&self, name: &[u8]) -> ClientKey {
        self.client_with(name, ClientFlags::empty(), None)
    }

    /// Inserts a named client with `flags`, attached to `session` without attachment side effects.
    pub(crate) fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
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
        let identify = ClientIdentify::new(clients, key);
        identify.ttyname(name);
        identify.finish();
        // These protocol tests need stored identity, not a live peer or key-table lease.
        let view = ClientView::new(clients, key);
        view.close_loss_peer();
        view.update(|client| {
            if let Some(table) = client.clear_key_table() {
                table.release();
            }
            client.apply_flags(flags, ClientFlags::all() & !flags);
        });
        clients.with_registry_and_clients_mut(|models, clients| {
            clients
                .client_mut(key)
                .unwrap()
                .set_session(session.and_then(|key| models.session(key)));
        });
        key
    }

    /// Retires the active-list pin, returning storage for explicit drop assertions.
    pub(crate) fn remove_client(&self, key: ClientKey) -> Client {
        let clients = self
            .borrow()
            .clients();
        clients.with_clients_mut(|clients| assert!(clients.detach_client(key)));
        ClientView::new(clients, key).release();
        clients.with_clients_mut(|clients| {
            clients
                .remove_client(key)
                .unwrap()
        })
    }

    /// A client whose output waits behind one pane block, so its replies stay observable.
    pub(crate) fn queued_client(&self) -> ClientKey {
        let key = self.client(b"control-ordering");
        install_queued(self.borrow(), key);
        key
    }

    /// Reply bytes still owned by the client, in public protocol production order.
    pub(crate) fn replies(&self, client: ClientKey) -> Vec<Vec<u8>> {
        reply_lines(
            self.borrow()
                .clients(),
            &self.store,
            client,
        )
    }
}

impl Default for ControlFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// Gives a registered client a control state whose output waits behind one pane block, so replies and notifications
/// queue in the state instead of being written.
pub(crate) fn install_queued(control: ControlBorrow<'_>, key: ClientKey) {
    let mut state = ControlState::new();
    state.append_block(ControlBlockKind::Output {
        remaining: 1,
    });
    control
        .store()
        .install(key, state);
}

/// Control tests never ask the formatter to inspect pane presentation.
struct NoPanePresentation;

impl PanePresentationAccess for NoPanePresentation {
    fn pane_mode_facts(&self, _: &ModelRegistry, _: PaneKey) -> Option<PaneModeFacts> {
        unreachable!("control fixture does not query pane presentation")
    }

    fn visit_visible_pane_screen(
        &self,
        _: &MuxState,
        _: &PaneScreenStore,
        _: PaneKey,
        _: &mut dyn FnMut(&Screen),
    ) {
        unreachable!("control fixture does not query pane presentation")
    }

    fn with_pane_search(&self, _: PaneKey, _: &mut dyn FnMut(Option<&BStr>, bool)) {
        unreachable!("control fixture does not query pane presentation")
    }

    fn pane_mode_summary(&self, _: &ModelRegistry, _: PaneKey) -> Option<PaneModeSummary> {
        unreachable!("control fixture does not query pane presentation")
    }

    fn pane_mode_value(&self, _: PaneKey, _: PaneModeValue, _: OptionView<'_>) -> Option<BString> {
        unreachable!("control fixture does not query pane presentation")
    }

    fn copy_word(&self, _: PaneKey, _: &[u8], _: u32, _: u32) -> Option<BString> {
        unreachable!("control fixture does not query pane presentation")
    }

    fn copy_line(&self, _: PaneKey, _: u32) -> Option<BString> {
        unreachable!("control fixture does not query pane presentation")
    }

    fn copy_hyperlink(&self, _: PaneKey, _: u32, _: u32) -> Option<BString> {
        unreachable!("control fixture does not query pane presentation")
    }

    fn add_pane_mode_defaults(&self, _: PaneKey, _: OptionView<'_>, _: i64, _: &mut FormatTree<'_>) {
        unreachable!("control fixture does not query pane presentation")
    }

    fn compare_pane_titles(&self, _: &CompanionSlots<PaneKey, PaneScreens>, _: PaneKey, _: PaneKey) -> Ordering {
        unreachable!("control fixture does not query pane presentation")
    }
}

/// Reads queued replies from the same client/control stores available during synchronous dispatch.
pub(crate) fn reply_lines(inputs: ClientBorrow<'_>, controls: &ControlStore, client: ClientKey) -> Vec<Vec<u8>> {
    inputs.with_clients(|clients| {
        let state = clients
            .client(client)
            .and_then(|_| controls.state(client))
            .expect("control fixture state");
        let replies = state
            .reply_blocks()
            .flatten();
        replies
            .map(|line| {
                line.as_bytes()
                    .to_vec()
            })
            .collect()
    })
}
