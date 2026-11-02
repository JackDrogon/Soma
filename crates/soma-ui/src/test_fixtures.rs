//! Private UI scenarios assembled from production stores and constructors.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, Read};
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bstr::BString;
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_cell::cell;
use soma_cell::geometry::{Point, Size};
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
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_effects::OptionEffects;
use soma_config::options::option_owner::OptionOwner;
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
use soma_emulator::pane_screens::{PaneScreens, ScreenFlags};
use soma_emulator::screen::default_cursor::CursorStyle;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_emulator::screen_write::target::WriterTarget;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_emulator::writer_dispatch_state::WriterDispatchState;
use soma_error::error::NumberRefusal;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_events::event_monitor_state::EventMonitorState;
use soma_events::events_borrow::EventsBorrow;
use soma_events::hooks::hook_monitor_registry::HookMonitorRegistry;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_format::format_borrow::{FormatBorrow, FormatBorrowInit};
use soma_format::format_start_state::FormatStartState;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_format::scrollbar_style::pane_scrollbar_style;
use soma_grid::grid::Grid;
use soma_grid::history_clock::HistoryClock;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::mode_instance::ModeInstance;
use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_id::root_id::RootId;
use soma_job::job_io::JobIo;
use soma_job::job_registry::JobRegistry;
use soma_job::job_requests::JobRequests;
use soma_job::job_transport::job_event_channel;
use soma_language::cmd_list::CmdList;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::emulator_settings::{default_emulator_settings, resolve_emulator_settings};
use soma_mux::layout::layout_arguments::LayoutArguments;
use soma_mux::layout::layout_tree::{
    PaneFixPolicy, allocate_floating_split, allocate_tiled_split, layout_invalidate_scene, parse_tiled_split,
    step_layout_assign_pane, step_layout_init,
};
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::options::option_views::OptionViews;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::layout_types::LayoutGeometry;
use soma_mux::window::panes::{Panes, commit_pane_resize};
use soma_mux::window::windows::Windows;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::prepared_command::PreparedCommand;
use soma_queue::queue_store::QueueStore;
use soma_resource::io::Io;
use soma_runtime::flow::data_entry_receiver::data_entry;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::transport_progress::TransportProgress;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
use soma_runtime::runtime_startup;
use soma_slots::slot_map::SlotMap;
use soma_test_harness::local_runtime;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tmux_transport::peers::Peers;
use soma_tty::client_terminal::ClientTerminal;
use soma_tty::client_tty::tty_driver::{TtyDriver, TtyTransport};
use soma_tty::client_tty::tty_viewport::{TtyViewport, ViewportInput};
use soma_tty::driver::tty_transport::{tty_event_channel, tty_output_channel};
use soma_tty::term::{TermCaps, TermDiscoveryInput, tty_term_create};
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::turn_clock::TurnClock;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::{task, time};

use crate::client_view_store::ClientViewStore;
use crate::mode::id::ModeId;
use crate::mode::modes::Modes;
use crate::pane::visible_screen::VisibleScreens;
use crate::pane_ui_state::PaneUiState;
use crate::prompt::continuation::{CommandPromptState, PromptContinuation};
use crate::prompt::history::PromptHistory;
use crate::prompt::prompt_flags::PromptFlags;
use crate::prompt::prompt_kind::PromptKind;
use crate::status::message_log::MessageLog;
use crate::status::view::StatusView;
use crate::ui_borrow::{UiBorrow, UiBorrowInit};
use crate::ui_timer::UiTimerTable;
use crate::window_ui_state::WindowUiState;

/// Owns the production stores lent by UI; format queries use the same pane presentation as drawing.
pub(crate) struct UiFixture {
    // Before the lower stores, as in the root: a residual menu's cancellation still sees the models.
    windows: WindowUiState,
    emulator: EmulatorFixture,
    mux: MuxState,
    globals: ConfigGlobals,
    deferred: DeferredFrees<DeferredFree>,
    pending: PendingWork,
    clients: ClientState,
    files: ClientFileOwners,
    queue: QueueStore,
    bindings: KeyBindings,
    config: ConfigState,
    tty: TtyState,
    home: HomeDirectory,
    jobs: FormatJobStore,
    starts: FormatStartState,
    job_requests: JobRequests,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    monitors: EventMonitorState,
    dispatch: EventDispatchState,
    hook_monitors: HookMonitorRegistry,
    resources: RefCell<IoResources>,
    // After the lower stores, as the root drops pane and client presentation after their models.
    panes: PaneUiState,
    views: ClientViewStore,
    history: PromptHistory,
    message_log: MessageLog,
    next_mode_instance: Cell<u64>,
    timers: UiTimerTable,
}

impl DeferredFreeQueue for UiFixture {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred
            .push(deferred, &self.pending);
    }
}

impl UiFixture {
    /// Fresh stores without option defaults, as an empty role root starts them.
    pub(crate) fn new() -> Self {
        Self {
            windows: WindowUiState::new(),
            emulator: EmulatorFixture::new(),
            mux: MuxState::new(),
            globals: ConfigGlobals::new(),
            deferred: DeferredFrees::default(),
            pending: PendingWork::default(),
            clients: ClientState::new(),
            files: ClientFileOwners::new(),
            queue: QueueStore::new(),
            bindings: KeyBindings::new(),
            config: ConfigState::new(),
            tty: TtyState::new(),
            home: HomeDirectory::default(),
            jobs: FormatJobStore::new(),
            starts: FormatStartState::new(),
            job_requests: JobRequests::new(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::default(),
            monitors: EventMonitorState::new(),
            dispatch: EventDispatchState::new(),
            hook_monitors: HookMonitorRegistry::default(),
            resources: RefCell::default(),
            panes: PaneUiState::new(),
            views: ClientViewStore::new(),
            history: PromptHistory::new(),
            message_log: MessageLog::new(),
            next_mode_instance: Cell::new(1),
            timers: UiTimerTable::default(),
        }
    }

    /// The reclamation queue the driver would drain at its next safe point.
    pub(crate) fn deferred_frees(&self) -> &DeferredFrees<DeferredFree> {
        &self.deferred
    }

    /// The role's wakeup and shutdown state.
    pub(crate) fn pending_work(&self) -> &PendingWork {
        &self.pending
    }

    /// The ui bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> UiBorrow<'_> {
        let clients = ClientBorrow::new(ClientBorrowInit {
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
            clock: &self
                .emulator
                .clock,
            home: &self.home,
            root: RootId::from_raw(NonZeroU64::MIN),
        });
        let formats = FormatBorrow::new(FormatBorrowInit {
            clients,
            jobs: &self.jobs,
            starts: &self.starts,
            job_requests: &self.job_requests,
            buffers: &self
                .emulator
                .buffers,
            time_locale: &TimeLocale::POSIX,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self
                .emulator
                .style_links,
            presentation: &self.panes,
        });
        UiBorrow::new(UiBorrowInit {
            events: EventsBorrow::new(
                MonitorBorrow::new(formats, &self.monitors),
                &self.dispatch,
                &self.hook_monitors,
            ),
            panes: &self.panes,
            windows: &self.windows,
            views: &self.views,
            history: &self.history,
            message_log: &self.message_log,
            emulator: &self
                .emulator
                .emulator,
            hyperlinks: &self
                .emulator
                .resources
                .hyperlink_store,
            next_mode_instance: &self.next_mode_instance,
            timers: &self.timers,
        })
    }

    /// The emulator fixture shared with the lower bundles: parsers, detached writes and screen resources.
    pub(crate) fn emulator(&self) -> &EmulatorFixture {
        &self.emulator
    }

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
            turn_time: &self
                .emulator
                .turn_time,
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

    pub(crate) fn option_views(&self) -> OptionViews<'_> {
        OptionViews::new(&self.mux, &self.globals)
    }

    pub(crate) fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        self.option_views()
            .at(owner)
    }

    fn register_terminal(&self, key: ClientKey) {
        let mut resources = self
            .resources
            .borrow_mut();
        let descriptor = File::open("/dev/null").unwrap();
        let resource = resources
            .try_register(UnregisteredResource::fd(descriptor.into()))
            .unwrap();
        let source = resources
            .source(resource)
            .unwrap();
        self.borrow()
            .clients()
            .with_clients_mut(|clients| {
                clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut()
                    .native_mut()
                    .register(source, Rc::new(TransportProgress::default()));
            });
    }

    /// Drains queued bytes through the real terminal transport, outside the client store borrow.
    pub(crate) fn terminal_bytes(&self, key: ClientKey) -> Vec<u8> {
        let clients = self
            .borrow()
            .clients();
        let length = clients.with_clients(|clients| {
            clients
                .client(key)
                .unwrap()
                .tty()
                .output_len()
        });
        if length == 0 {
            return Vec::new();
        }
        local_runtime::run_local(|| async {
            let (socket, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(socket.into()))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let lease = resources
                .try_lease_pollable(resource)
                .unwrap();
            let (sender, receiver) = tty_output_channel();
            let progress = Rc::new(TransportProgress::default());
            let (cancel, cancelled) = watch::channel(false);
            let (events, _events_received) = tty_event_channel();
            let (data, _data_received) = data_entry();
            let timers = clients.tty_timers();
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                TtyDriver::commit_start(
                    tty,
                    timers,
                    source,
                    sender,
                    Rc::clone(&progress),
                    cancel.clone(),
                    false,
                );
                tty.submit_output();
            });
            let task = task::spawn_local(
                TtyTransport::new(
                    source,
                    lease,
                    receiver,
                    events,
                    cancelled,
                    progress,
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );
            let bytes = time::timeout(Duration::from_secs(2), async {
                let mut bytes = Vec::new();
                while bytes.len() < length {
                    let mut buffer = [0; 4096];
                    match peer.read(&mut buffer) {
                        Ok(0) => panic!("terminal output closed before draining"),
                        Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => task::yield_now().await,
                        Err(error) => panic!("terminal output read failed: {error}"),
                    }
                }
                bytes
            })
            .await
            .unwrap();
            cancel.send_replace(true);
            time::timeout(Duration::from_secs(2), task)
                .await
                .unwrap()
                .unwrap();
            bytes
        })
        .unwrap()
    }

    /// The root `split_window` fixture: a mux window with two panes of sparse IDs 3/7 created with their ui
    /// companions, laid out left/right with the left pane active, then fixed as the server's `layout_fix_panes()`
    /// fixes them.
    pub(crate) fn split_window(&self, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
        let mux = self
            .borrow()
            .mux();
        let size = Size {
            width: sx,
            height: sy,
        };
        install_non_command_defaults(mux.globals());
        let window = self.window(size);
        Windows::new(mux).retain_window(window, b"fixture");
        let [left, right] = [(); 2].map(|()| {
            let panes = Panes::new(mux);
            for _ in 0..3 {
                let skipped = panes
                    .register_pane(window, None, 0, SpawnFlags::FULLSIZE)
                    .key();
                panes.detach_destroyed_pane(skipped);
                panes.finish_pane_destroy(skipped);
                drop(panes.take_reclaimable_pane(skipped));
            }
            self.add_pane(window, None, SpawnFlags::FULLSIZE)
        });
        step_layout_init(mux, window, left);
        let split = parse_tiled_split(
            mux,
            &SplitWidth((sx - (sx - 1) / 2 - 1) as i64),
            window,
            left,
            SpawnFlags::HORIZONTAL,
        )
        .unwrap();
        let cell = allocate_tiled_split(mux, window, left, split).unwrap();
        step_layout_assign_pane(mux, window, cell, right);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_active(Some(left))
        });
        self.fix_panes(window);
        (window, left, right)
    }

    /// The emulator settings refresh after direct option edits, as the root `refresh_settings` fixture does it but
    /// without the server: fills the emulator-settings defaults a sparse fixture lacks, then publishes the global
    /// settings and each pane's settings in the order of `OptionChanges::refresh_emulator_settings`.
    pub(crate) fn refresh_settings(&self) {
        let ui = self.borrow();
        let globals = ui
            .mux()
            .globals();
        let options = self.option_views();
        // Step 1: sparse fixtures install only the options their original behavior test needed.
        for definition in OPTIONS_TABLE {
            if !definition
                .effects
                .contains(OptionEffects::EMULATOR_SETTINGS)
            {
                continue;
            }
            let (owner, store) = if definition
                .scope
                .contains(OptionScope::SERVER)
            {
                (OptionOwner::Global, globals.global_options())
            } else {
                (OptionOwner::GlobalWindow, globals.global_window_options())
            };
            let name = definition
                .name
                .as_bytes();
            if options
                .at(owner)
                .with_entry(name, |entry| entry.is_none())
            {
                store
                    .borrow_mut()
                    .set_default(definition, None);
            }
        }
        // Step 2: the global settings first, then every indexed pane in public-ID order.
        let settings =
            resolve_emulator_settings(options.at(OptionOwner::Global), options.at(OptionOwner::GlobalWindow));
        ui.emulator()
            .set_settings(settings);
        let mux = ui.mux();
        let panes: Vec<PaneKey> = mux.with_registry(|registry| {
            registry
                .pane_keys()
                .collect()
        });
        for pane in panes {
            Panes::new(mux).refresh_emulator_settings(pane);
        }
    }

    /// Inserts a named client with no flags and no session, with its ui view.
    pub(crate) fn client(&self, name: &[u8]) -> ClientKey {
        self.client_with(name, ClientFlags::empty(), None)
    }

    /// Inserts a named client with `flags`, attached to `session` without attachment side effects, with its ui view.
    pub(crate) fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        register_client(self.borrow(), name, flags, session)
    }

    /// `server_client_free()` for a client that is not a control client: the cached scene, the command queue, the
    /// client record and its terminal owners, then the ui view, in the server's order. The server also drops the
    /// client's control state, which only control clients have.
    pub(crate) fn free_client(&self, key: ClientKey) {
        let ui = self.borrow();
        let clients = ui.clients();
        let scene = ui
            .with_client_view_mut(key, |view| view.take_redraw_scene())
            .expect("fixture client view is registered");
        drop(scene);
        clients
            .queue()
            .remove_client_queue(key);
        let owner = clients.with_clients_mut(|clients| clients.remove_client(key));
        if let Some(owner) = owner {
            owner.release_owner(clients.tty());
            drop(
                ui.views()
                    .take(key),
            );
        }
    }

    /// `window_create()`: mux registration, the ui window companion, then publication.
    pub(crate) fn window(&self, size: Size) -> WindowKey {
        let ui = self.borrow();
        install_non_command_defaults(
            ui.mux()
                .globals(),
        );
        let windows = Windows::new(ui.mux());
        let window = windows.register_window(size.width, size.height, 0, 0);
        ui.windows()
            .register(window);
        windows.finish_window_creation(window);
        window
    }

    /// `window_add_pane()`: mux registration, the ui pane companion, the scrollbar style expanded at its production
    /// sampling point, then the pane's screens and order.
    pub(crate) fn add_pane(&self, window: WindowKey, other: Option<PaneKey>, flags: SpawnFlags) -> PaneKey {
        let ui = self.borrow();
        let panes = Panes::new(ui.mux());
        let new_pane = panes.register_pane(window, other, 0, flags);
        ui.panes()
            .register(new_pane.key());
        let style = pane_scrollbar_style(ui.formats(), new_pane.key());
        panes.finish_pane(new_pane, style, ui.screen_resources())
    }

    /// Splits a live pane through the same allocation and assignment steps as the server.
    pub(crate) fn split_pane(&self, pane: PaneKey, flags: SpawnFlags, size: u32) -> PaneKey {
        let mux = self.mux();
        let window = mux.with_registry(|registry| {
            registry
                .pane(pane)
                .unwrap()
                .window_key()
                .unwrap()
        });
        let split = parse_tiled_split(mux, &SplitWidth(i64::from(size)), window, pane, flags).unwrap();
        let cell = allocate_tiled_split(mux, window, pane, split).unwrap();
        let new_pane = self.add_pane(window, Some(pane), flags);
        step_layout_assign_pane(mux, window, cell, new_pane);
        self.fix_panes(window);
        new_pane
    }

    /// Adds a floating pane after its anchor without constructing private layout nodes.
    pub(crate) fn floating_pane(&self, anchor: PaneKey, geometry: LayoutGeometry) -> PaneKey {
        let mux = self.mux();
        let window = mux.with_registry(|registry| {
            registry
                .pane(anchor)
                .unwrap()
                .window_key()
                .unwrap()
        });
        let cell = allocate_floating_split(mux, window, anchor, geometry);
        let pane = self.add_pane(window, Some(anchor), SpawnFlags::FULLSIZE);
        step_layout_assign_pane(mux, window, cell, pane);
        self.fix_panes(window);
        pane
    }

    /// `session_create()`: mux registration, the ui status cache, then publication.
    pub(crate) fn create_session(&self, init: SessionInit<'_>) -> SessionKey {
        let ui = self.borrow();
        let sessions = Sessions::new(ui.mux());
        let key = sessions.register_session(init);
        StatusView::new(ui).update_cache(key);
        sessions.finish_session_creation(key);
        key
    }

    /// `window_pane_resize()` up to its notice: commits the size through the pane's writer, then resizes the current
    /// mode. The `pane-resized` notice is the server's (`layout_fix::resize_pane`); this fixture has no sink for it.
    pub(crate) fn resize_pane(&self, pane: PaneKey, size: Size) {
        let ui = self.borrow();
        let mux = ui.mux();
        let facts = ui.with_pane_writer(pane, |writer| commit_pane_resize(mux, writer, pane, size));
        if facts.is_none() {
            return;
        }
        Modes::new(ui).with_current(pane, |mode| mode.resize(size.width, size.height));
    }

    /// `layout_fix_panes()` with [`Self::resize_pane`]: each origin is committed with the pane's mode facts sampled
    /// at that point, then the scene is invalidated once.
    pub(crate) fn fix_panes(&self, window: WindowKey) {
        let ui = self.borrow();
        let mux = ui.mux();
        let policy = PaneFixPolicy::sample(mux, window);
        let mut changed = false;
        for &pane in policy.panes() {
            let Some(mode) = ui
                .formats()
                .pane_mode_facts(pane)
            else {
                continue;
            };
            if let Some(fix) = policy.commit_pane_origin(mux, pane, mode) {
                self.resize_pane(pane, fix.size());
                changed |= fix.finish(mux);
            }
        }
        if changed {
            layout_invalidate_scene(mux, window);
        }
    }

    /// `layout_init()`: the window's first layout bound to `pane`, then [`Self::fix_panes`].
    pub(crate) fn init_layout(&self, window: WindowKey, pane: PaneKey) {
        step_layout_init(
            self.borrow()
                .mux(),
            window,
            pane,
        );
        self.fix_panes(window);
    }

    /// The visible-screen selection over this fixture's stores, as `ServerBorrow::visible_screens` assembles it.
    pub(crate) fn visible_screens(&self) -> VisibleScreens<'_> {
        let ui = self.borrow();
        let mux = ui.mux();
        VisibleScreens::new(mux.mux(), ui.panes(), mux.screens())
    }

    /// A named session with status and locking off and no creation pin, as the root `session` fixture leaves it,
    /// created with its ui status cache.
    pub(crate) fn session(&self, name: &[u8]) -> SessionKey {
        let key = self.create_session(quiet_session_init(name));
        Sessions::new(self.mux()).unpin(key, b"fixture");
        key
    }
}

impl Default for UiFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// The root `PaneFixture` over a [`UiFixture`]: every non-command option default with the session status line off,
/// one 20×5 pane laid out in a window linked at index 0 as the current window of session `input-fixture`, a
/// reply-capturing parser on the pane, and N TERMINAL clients of that session with a minimal terminfo, sized 20×5,
/// whose viewport covers the window. Pane input parsing is the server's (`pane_input::parse_buffer`) and not here.
pub(crate) struct PaneFixture {
    ui: UiFixture,
    pane: PaneKey,
    clients: Vec<ClientKey>,
    transcripts: RefCell<Vec<Vec<u8>>>,
}

impl PaneFixture {
    /// Builds the model, the pane's parser and `client_count` terminal clients.
    pub(crate) fn new(client_count: usize) -> Self {
        let ui = UiFixture::new();
        let globals = ui
            .borrow()
            .mux()
            .globals();
        install_non_command_defaults(globals);
        globals
            .global_session_options()
            .borrow_mut()
            .set_number(b"status", 0);
        let size = Size {
            width: 20,
            height: 5,
        };
        let window = ui.window(size);
        let pane = ui.add_pane(window, None, SpawnFlags::empty());
        ui.init_layout(window, pane);
        let session = ui.create_session(SessionInit {
            prefix: None,
            name: Some(b"input-fixture"),
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        });
        // `session_links::attach` without its window-linked notice; a new session is in no group to synchronize.
        let mux = ui
            .borrow()
            .mux();
        let link = Sessions::new(mux)
            .link_window(session, window, 0)
            .expect("a new session has index 0 free");
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(session)
                .unwrap()
                .set_current_key(Some(link));
        });
        let clients = (0..client_count)
            .map(|_| terminal_client(&ui, session, window, size))
            .collect();
        install_reply_parser(&ui, pane);
        Self {
            ui,
            pane,
            clients,
            transcripts: RefCell::new(vec![Vec::new(); client_count]),
        }
    }

    /// The ui fixture the pane and clients live in.
    pub(crate) fn ui(&self) -> &UiFixture {
        &self.ui
    }

    /// Identity of the fixture's single laid-out pane with its reply-capturing parser.
    pub(crate) fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Everything written to client `index`'s terminal since the fixture was built: the queued output is flushed
    /// through the production transport and appended to the client's transcript, which the transport alone drains.
    pub(crate) fn tty_bytes(&self, index: usize) -> Vec<u8> {
        let written = self
            .ui
            .terminal_bytes(self.clients[index]);
        let mut transcripts = self
            .transcripts
            .borrow_mut();
        transcripts[index].extend_from_slice(&written);
        transcripts[index].clone()
    }
}

impl Drop for PaneFixture {
    /// Releases the pane's parser through the pane's writer, then removes the terminal clients, as the root fixture
    /// does.
    fn drop(&mut self) {
        let ui = self
            .ui
            .borrow();
        let emulator = self
            .ui
            .emulator();
        let parser = emulator
            .screens()
            .with_pane_mut(self.pane, PaneScreens::take_input_parser)
            .flatten();
        if let Some(parser) = parser {
            ui.with_pane_writer(self.pane, |writer| {
                parser.release(InputBorrow::paneless(emulator.emulator(), writer, emulator.buffers()))
            });
        }
        for &client in &self.clients {
            ui.clients()
                .with_clients_mut(|clients| assert!(clients.detach_client(client)));
            ClientView::new(ui.clients(), client).release();
            let owner = ui
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .remove_client(client)
                        .unwrap()
                });
            drop(owner);
        }
    }
}

/// A TERMINAL client of `session` with a minimal terminfo and a `size` terminal, whose viewport is committed from
/// the tty's pure computation (the window fits, so no cursor is sampled) and whose redraw request is cleared.
fn terminal_client(ui: &UiFixture, session: SessionKey, window: WindowKey, size: Size) -> ClientKey {
    let key = ui.client_with(b"input-fixture", ClientFlags::TERMINAL, Some(session));
    ui.register_terminal(key);
    let mut term = empty_term(&ui.tty, b"test");
    for capability in [
        b"cup=C%i%p1%d;%p2%d;".as_slice(),
        b"el=E",
        b"sgr0=Z",
        b"setaf=F%p1%d;",
        b"Sync=S%p1%d;",
        b"smcup=A",
        b"rmcup=a",
    ] {
        term.apply(capability, false);
    }
    let borrow = ui.borrow();
    let input = ViewportInput {
        size,
        pan_window: None,
        pan: Point::default(),
        window,
        window_size: size,
        cursor: None,
        status_lines: StatusView::new(borrow).line_size(key),
    };
    assert!(!input.needs_cursor(), "the fixture window fits its terminal");
    let (view, _) = TtyViewport::compute(input);
    borrow
        .clients()
        .with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .unwrap();
            let tty = client.tty_mut();
            tty.set_size(size, tty.cell_pixels());
            tty.install_term(term);
            let _ = view.apply(client.tty_mut());
            client.apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
        });
    key
}

/// Installs a reply-capturing parser owned by `pane`, then acknowledges the pane's creation redraw.
fn install_reply_parser(ui: &UiFixture, pane: PaneKey) {
    let parser = ui
        .emulator()
        .with_paneless_input(|input| InputParserHandle::new(input, InputOwner::Pane(pane)));
    let screens = ui
        .emulator()
        .screens();
    let previous = screens
        .with_pane_mut(pane, |screens| screens.install_input_parser(parser))
        .expect("fixture pane has screens");
    assert!(previous.is_none());
    screens.remove_flags(pane, ScreenFlags::REDRAW);
}

/// A pane with production identity, model and deadline ownership in a one-pane window, with its ui companion (the
/// root `pane` fixture delegates here).
pub(crate) fn pane(ui: UiBorrow<'_>, size: Size) -> PaneKey {
    let mux = ui.mux();
    install_non_command_defaults(mux.globals());
    let windows = Windows::new(mux);
    let window = windows.register_window(size.width, size.height, 0, 0);
    ui.windows()
        .register(window);
    windows.finish_window_creation(window);
    let panes = Panes::new(mux);
    let new_pane = panes.register_pane(window, None, 0, SpawnFlags::empty());
    let key = new_pane.key();
    ui.panes()
        .register(key);
    let style = pane_scrollbar_style(ui.formats(), key);
    panes.finish_pane(new_pane, style, ui.screen_resources());
    key
}

/// Gives a fixture client the status and message deadline orders that `server_client_create` allocates, so a
/// message or a status redraw can be scheduled for it (the root fixture of the same name delegates here).
pub(crate) fn install_status_deadline_orders(ui: UiBorrow<'_>, key: ClientKey) {
    let ranks = ui
        .mux()
        .ranks();
    let [status_order, message_order] = [(); 2].map(|()| ranks.next());
    ui.with_client_view_mut(key, |view| {
        view.set_status_deadline_order(status_order);
        view.set_message_deadline_order(message_order);
    })
    .expect("fixture client view is registered");
}

/// The root `MessageFixture` over a [`UiFixture`]: a fresh message log (empty, numbering from 0) with
/// `message-limit` set. No process-wide lock: the fixture shares no options with other tests.
pub(crate) struct MessageFixture {
    ui: UiFixture,
}

impl MessageFixture {
    /// A fresh fixture whose `message-limit` has its default installed, then is set to `limit`.
    pub(crate) fn new(limit: i64) -> Self {
        let ui = UiFixture::new();
        let definition = OptionDef::find(b"message-limit").expect("message-limit is a known option");
        ui.borrow()
            .mux()
            .globals()
            .global_options()
            .borrow_mut()
            .set_default(definition, None);
        let log = Self {
            ui,
        };
        log.set_limit(limit);
        log
    }

    /// The ui fixture the log lives in.
    pub(crate) fn ui(&self) -> &UiFixture {
        &self.ui
    }

    /// Sets the global `message-limit`.
    pub(crate) fn set_limit(&self, limit: i64) {
        self.ui
            .borrow()
            .mux()
            .globals()
            .global_options()
            .borrow_mut()
            .set_number(b"message-limit", limit);
    }

    /// The stored messages, oldest first.
    pub(crate) fn stored(&self) -> Vec<(Vec<u8>, u32)> {
        let mut stored = self.newest_first();
        stored.reverse();
        stored
    }

    /// The stored messages as the bytes and numbers `show-messages` prints, newest first.
    pub(crate) fn newest_first(&self) -> Vec<(Vec<u8>, u32)> {
        let ui = self
            .ui
            .borrow();
        ui.message_log()
            .newest_first()
            .into_iter()
            .map(|message| {
                (
                    message
                        .text
                        .as_slice()
                        .to_vec(),
                    message.number,
                )
            })
            .collect()
    }

    /// Records one message through the store's write rule.
    pub(crate) fn add(&self, text: &[u8]) {
        self.ui
            .borrow()
            .message_log()
            .add(
                self.ui
                    .option_views(),
                |message| message.bytes(text),
            );
    }
}

/// The root `ScreenOptions` over a [`UiFixture`]: a [`MessageFixture`] with a 1000-message limit plus the
/// `extended-keys` default that screen initialization reads.
pub(crate) struct ScreenOptions {
    log: MessageFixture,
}

impl ScreenOptions {
    /// Installs both defaults on a fresh fixture.
    pub(crate) fn install() -> Self {
        let log = MessageFixture::new(1000);
        let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        log.ui()
            .borrow()
            .mux()
            .globals()
            .global_options()
            .borrow_mut()
            .set_default(definition, None);
        Self {
            log,
        }
    }

    /// The ui fixture the options live in.
    pub(crate) fn ui(&self) -> &UiFixture {
        self.log
            .ui()
    }
}

/// Writes into a fresh `sx`×`sy` screen under [`ScreenOptions`], lending the ui bundle
/// to `write`, and returns the cells row by row.
pub(crate) fn render(
    sx: u32,
    sy: u32,
    write: impl FnOnce(UiBorrow<'_>, &mut ScreenWriter<'_>),
) -> Vec<Vec<cell::Cell>> {
    let options = ScreenOptions::install();
    let ui = options
        .ui()
        .borrow();
    let mut screen = Screen::default();
    screen.init(ui.screen_resources(), sx, sy, 0);
    ui.with_writer(|borrow| {
        let mut writer = ScreenWriter::start(borrow, &mut screen);
        write(ui, &mut writer);
        writer.finish();
    });
    let rows = (0..sy)
        .map(|y| {
            (0..sx)
                .map(|x| {
                    screen
                        .grid()
                        .view_cell(x, y)
                })
                .collect()
        })
        .collect();
    screen.free();
    rows
}

/// Creates a bare grid through screen initialization rather than a private grid constructor.
pub(crate) fn standalone_grid(width: u32, height: u32, history_limit: u32) -> Grid {
    let fixture = EmulatorFixture::new();
    let mut screen = Screen::default();
    screen.init(fixture.screen_resources(), width, height, history_limit);
    screen
        .grid()
        .clone()
}

/// Reads visible text without padding or trailing spaces.
pub(crate) fn row_bytes(row: &[cell::Cell]) -> Vec<u8> {
    use soma_cell::cell::CellFlags;
    let mut bytes: Vec<_> = row
        .iter()
        .filter(|cell| {
            !cell
                .flags
                .contains(CellFlags::PADDING)
        })
        .flat_map(|cell| {
            cell.character
                .as_bytes()
                .iter()
                .copied()
        })
        .collect();
    while bytes.last() == Some(&b' ') {
        bytes.pop();
    }
    bytes
}

pub(crate) fn issued_pane() -> PaneKey {
    SlotMap::<PaneKey, ()>::new().insert(())
}

/// Exercises the application cursor-shape protocol while preserving the scenario's mode bits.
pub(crate) fn set_cursor_style(screen: &mut Screen, style: CursorStyle) {
    let mode = screen.mode();
    let sequence = match style {
        CursorStyle::Default => b"\x1b[0 q".as_slice(),
        CursorStyle::Block => b"\x1b[2 q",
        CursorStyle::Underline => b"\x1b[4 q",
        CursorStyle::Bar => b"\x1b[6 q",
    };
    parse_screen(screen, sequence);
    screen.set_mode(mode);
}

/// Parses terminal input into an existing screen using a temporary paneless parser.
pub(crate) fn parse_screen(screen: &mut Screen, bytes: &[u8]) {
    let fixture = EmulatorFixture::new();
    let parser = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
    fixture
        .emulator()
        .with_input_parser(parser.owner(), |state| {
            fixture.with_paneless_input(|input| {
                input_parse_screen(input, state, screen, None, WriterTarget::Detached, bytes);
            });
        })
        .unwrap();
    fixture.with_paneless_input(|input| parser.release(input));
}

/// An inactive switch continuation for fixtures that need an owner but no input policy.
pub(crate) fn inert_prompt_continuation() -> PromptContinuation {
    PromptContinuation::Switch(ModeId::new(
        SlotMap::<PaneKey, ()>::new().insert(()),
        ModeInstance::new(1).expect("nonzero fixture instance"),
    ))
}

/// A real `command-prompt` continuation holding one pin on `client` and the only strong reference to a command block.
/// Its explicit release returns the pin (see [`client_pins`]); any drop of the continuation drops the block, which the
/// returned weak reference observes.
pub(crate) fn pinned_prompt_continuation(
    ui: UiBorrow<'_>,
    client: ClientKey,
) -> (PromptContinuation, Weak<CmdList>) {
    let clients = ui.clients();
    let block = Rc::new(CmdList::new(
        clients
            .queue()
            .list_groups(),
        ui.mux()
            .widths(),
    ));
    let weak = Rc::downgrade(&block);
    let mut prepared = Box::new(PreparedCommand::default());
    prepared.set_retained_client(Some(
        clients
            .pins()
            .retain(client),
    ));
    prepared.set_commands(Some(block));
    let state = CommandPromptState::new(
        prepared,
        PromptFlags::empty(),
        PromptKind::default(),
        None,
        Vec::new(),
        0,
        Vec::new(),
    );
    (PromptContinuation::CommandPrompt(state), weak)
}

/// The number of keep-alive pins `client` currently has.
pub(crate) fn client_pins(ui: UiBorrow<'_>, client: ClientKey) -> usize {
    ui.clients()
        .with_clients(|clients| clients.client_pins(client))
        .expect("client is registered")
}

/// Inserts a client record and registers its ui view, using only the live presentation inputs.
pub(crate) fn register_client(
    ui: UiBorrow<'_>,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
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
    let clients = ui.clients();
    let key = create_client_from_fd(clients, socket.into(), &mut peers, &mut io);
    let identify = ClientIdentify::new(clients, key);
    identify.ttyname(name);
    identify.finish();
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
    ui.views()
        .register(key);
    key
}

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

fn quiet_session_init(name: &[u8]) -> SessionInit<'_> {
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

pub(crate) fn empty_term(state: &TtyState, name: &[u8]) -> Box<TermCaps> {
    let mut terminal = ClientTerminal::new();
    let capabilities = [BString::from("clear=clear"), BString::from("cup=cursor")];
    let mut term = tty_term_create(
        state,
        &mut terminal,
        TermDiscoveryInput {
            client_name: b"fixture",
            name,
            capabilities: &capabilities,
            colorterm: None,
            configured_features: Vec::new(),
            overrides: Vec::new(),
        },
    )
    .term
    .unwrap();
    term.apply(b"clear@", false);
    term.apply(b"cup@", false);
    term
}

/// Transfers an unpinned client built through the same registration path as other UI scenarios.
pub(crate) fn empty_client() -> Client {
    let fixture = UiFixture::new();
    let key = fixture.client(b"standalone");
    let clients = fixture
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

struct SplitWidth(i64);

impl LayoutArguments for SplitWidth {
    fn has_flag(&self, flag: u8) -> bool {
        flag == b'l'
    }
    fn percentage(&self, _: u8, _: i64, _: i64, _: i64) -> Result<i64, NumberRefusal> {
        Ok(self.0)
    }
    fn number(&self, _: u8, _: i64, _: i64) -> Result<i64, NumberRefusal> {
        unreachable!("fixed split width")
    }
}

/// Screen resources and parser dependencies shared by this crate's detached drawing tests.
pub(crate) struct EmulatorFixture {
    resources: ScreenResources,
    style_links: StyleHyperlinkStore,
    screens: PaneScreenStore,
    emulator: EmulatorState,
    ranks: DispatchOrders,
    clock: TurnClock,
    turn_time: TurnTime,
    process: PaneProcessState,
    streams: PaneStreamState,
    buffers: BufferState,
}

impl EmulatorFixture {
    pub(crate) fn new() -> Self {
        let widths = Rc::default();
        let hyperlinks = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        let settings = default_emulator_settings();
        Self {
            resources: ScreenResources {
                widths,
                characters: Rc::default(),
                hyperlink_store: Rc::clone(&hyperlinks),
                extended_keys: settings.extended_keys,
            },
            style_links: StyleHyperlinkStore::with_store(hyperlinks),
            screens: PaneScreenStore::default(),
            emulator: EmulatorState::new(settings),
            ranks: DispatchOrders::default(),
            clock: TurnClock::default(),
            turn_time: TurnTime::new(Instant::now()),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::default())),
            buffers: BufferState::default(),
        }
    }

    pub(crate) fn emulator(&self) -> &EmulatorState {
        &self.emulator
    }
    pub(crate) fn screens(&self) -> &PaneScreenStore {
        &self.screens
    }
    pub(crate) fn buffers(&self) -> &BufferState {
        &self.buffers
    }
    pub(crate) fn screen_resources(&self) -> ScreenResources {
        self.resources
            .clone()
    }

    pub(crate) fn with_writer<R>(&self, write: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
        write(WriterBorrow::new(
            &self.screens,
            &self.emulator,
            &self.ranks,
            self.turn_time
                .now(),
            &DetachedOutput,
            HistoryClock {
                current_time: 0,
                start_time_seconds: 0,
            },
            None,
        ))
    }

    pub(crate) fn with_paneless_input<R>(&self, parse: impl FnOnce(InputBorrow<'_>) -> R) -> R {
        self.with_writer(|writer| parse(InputBorrow::paneless(&self.emulator, writer, &self.buffers)))
    }
}

struct DetachedOutput;

impl ScreenOutput for DetachedOutput {
    fn install_pane_target(&self, _: &mut DrawingContext, _: PaneKey) {
        unreachable!("detached UI drawing")
    }
    fn pane_needs_sync(&self, _: PaneKey) -> bool {
        unreachable!("detached UI drawing")
    }
    fn send(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: ScreenOutputCommand<'_>,
        _: &mut DrawingContext,
    ) {
        unreachable!("detached UI drawing")
    }
    fn redraw_line(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        unreachable!("detached UI drawing")
    }
    fn redraw_pane(&self, _: &mut WriterDispatchState, _: &mut WriterScreen<'_>, _: &mut DrawingContext) {
        unreachable!("detached UI drawing")
    }
    fn dispatch_or_redraw(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: ScreenOutputCommand<'_>,
        _: Redraw,
    ) {
        unreachable!("detached UI drawing")
    }
    fn redraw(&self, _: &DrawingContext, _: u32, _: u32) {
        unreachable!("detached UI drawing")
    }
    fn pane_is_obscured(&self, _: PaneKey) -> bool {
        unreachable!("detached UI drawing")
    }
    fn uncovered_ranges(&self, _: PaneKey, _: &mut WriterScreen<'_>, _: i32, _: i32, _: u32) -> DrawingRanges {
        unreachable!("detached UI drawing")
    }
    fn pane_offset(&self, _: PaneKey) -> Point<i32> {
        unreachable!("detached UI drawing")
    }
    fn cursor_moved(&self, _: PaneKey) {
        unreachable!("detached UI drawing")
    }
    fn send_sync_scroll(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        unreachable!("detached UI drawing")
    }
}
