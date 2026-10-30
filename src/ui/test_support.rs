//! The ui layer's fixture for this crate's tests and other crates' tests.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::client::test_support::{ClientFixture, client_registry, insert_client, quiet_session_init};
use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionEffects, OptionOwner, OptionScope, OptionStore};
use crate::config::test_support::install_non_command_defaults;
use crate::deadline::ModeInstance;
use crate::emulator::PaneScreens;
use crate::emulator::input::{InputOwner, InputParserHandle};
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::pane_screens::ScreenFlags;
use crate::emulator::screen::Screen;
use crate::emulator::screen_write::ScreenWriter;
use crate::emulator::test_support::EmulatorFixture;
use crate::emulator::test_support::input::ReplyCapture;
use crate::emulator::test_support::input::parser_count;
use crate::events::test_support::EventsFixture;
use crate::format::scrollbar_style::pane_scrollbar_style;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::Point;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::mux::emulator_settings::resolve_emulator_settings;
use crate::mux::layout::{PaneFixPolicy, layout_invalidate_scene, step_layout_init};
use crate::mux::session::{SessionInit, Sessions};
use crate::mux::spawn::SpawnFlags;
use crate::mux::test_support::{MuxFixture, lay_out_split, model_pane, pane_window, skip_pane_ids};
use crate::mux::window::{Panes, Windows, commit_pane_resize};
use crate::tty::{TtyViewport, ViewportInput};
use crate::ui::client_view_store::ClientViewStore;
use crate::ui::mode::Modes;
use crate::ui::mode::id::ModeId;
use crate::ui::pane::VisibleScreens;
use crate::ui::pane::prompt::PanePrompt;
use crate::ui::pane_ui_state::PaneUiState;
use crate::ui::prompt::continuation::probe::PromptProbe;
use crate::ui::prompt::history::PromptHistory;
use crate::ui::prompt::options::PromptOptions;
use crate::ui::prompt::{Prompt, PromptContinuation, PromptFlags, PromptKind};
use crate::ui::status::MessageLog;
use crate::ui::status::view::StatusView;
use crate::ui::window_ui_state::WindowUiState;
use crate::ui::{UiBorrow, UiBorrowInit};

/// The events fixture's stores plus every store the ui bundle lends: window, pane and client presentation, prompt
/// history, the message log and the mode instance counter. Emulator state and hyperlinks are the emulator fixture's,
/// shared with the lower bundles as the role root shares its own. Format queries see this fixture's pane state, so a
/// pane in a mode presents as it does under the root.
pub struct UiFixture {
    // Before the lower stores, as in the root: a residual menu's cancellation still sees the models.
    windows: WindowUiState,
    events: EventsFixture,
    // After the lower stores, as the root drops pane and client presentation after their models.
    panes: PaneUiState,
    views: ClientViewStore,
    history: PromptHistory,
    message_log: MessageLog,
    next_mode_instance: Cell<u64>,
}

impl UiFixture {
    /// Fresh stores without option defaults, as an empty role root starts them.
    pub fn new() -> Self {
        Self {
            windows: WindowUiState::new(),
            events: EventsFixture::new(),
            panes: PaneUiState::new(),
            views: ClientViewStore::new(),
            history: PromptHistory::new(),
            message_log: MessageLog::new(),
            next_mode_instance: Cell::new(1),
        }
    }

    /// The ui bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> UiBorrow<'_> {
        let emulator = self
            .events
            .formats()
            .emulator();
        UiBorrow::new(UiBorrowInit {
            events: self
                .events
                .borrow_presenting(&self.panes),
            panes: &self.panes,
            windows: &self.windows,
            views: &self.views,
            history: &self.history,
            message_log: &self.message_log,
            emulator: emulator.emulator(),
            hyperlinks: emulator.hyperlink_store(),
            next_mode_instance: &self.next_mode_instance,
        })
    }

    /// The events fixture below, for its format, client, mux and emulator steps.
    pub fn events(&self) -> &EventsFixture {
        &self.events
    }

    /// The client fixture below, for client records, terminal transports and their queued output (`bytes`).
    pub fn clients(&self) -> &ClientFixture {
        self.events
            .formats()
            .clients()
    }

    /// The emulator fixture shared with the lower bundles: parsers, detached writes and screen resources.
    pub fn emulator(&self) -> &EmulatorFixture {
        self.events
            .formats()
            .emulator()
    }

    /// The mux fixture at the bottom, for its model steps and option views.
    pub fn mux_fixture(&self) -> &MuxFixture {
        self.events
            .formats()
            .mux_fixture()
    }

    /// A named client with its ui view whose terminal is registered on one transport resource epoch, so its terminal
    /// deadlines have an owner and its queued output can be flushed with `self.clients().bytes(key)`.
    pub fn terminal_client(&self, name: &[u8]) -> ClientKey {
        let key = self.client(name);
        self.clients()
            .register_terminal(key);
        key
    }

    /// The root `split_window` fixture: a mux window with two panes of sparse IDs 3/7 created with their ui
    /// companions, laid out left/right with the left pane active, then fixed as the server's `layout_fix_panes()`
    /// fixes them.
    pub fn split_window(&self, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
        let mux = self
            .borrow()
            .mux();
        let size = Size {
            width: sx,
            height: sy,
        };
        let window = pane_window(mux, size);
        let [left, right] = [(); 2].map(|()| {
            mux.with_registry_mut(skip_pane_ids);
            self.add_pane(window, None, SpawnFlags::FULLSIZE)
        });
        mux.with_registry_mut(|registry| lay_out_split(registry, window, [left, right], sx, sy));
        self.fix_panes(window);
        (window, left, right)
    }

    /// The emulator settings refresh after direct option edits, as the root `refresh_settings` fixture does it but
    /// without the server: fills the emulator-settings defaults a sparse fixture lacks, then publishes the global
    /// settings and each pane's settings in the order of `OptionChanges::refresh_emulator_settings`.
    pub fn refresh_settings(&self) {
        let ui = self.borrow();
        let globals = ui
            .mux()
            .globals();
        let options = self
            .mux_fixture()
            .option_views();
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
    pub fn client(&self, name: &[u8]) -> ClientKey {
        self.client_with(name, ClientFlags::empty(), None)
    }

    /// Inserts a named client with `flags`, attached to `session` without attachment side effects, with its ui view.
    pub fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        register_client(self.borrow(), name, flags, session)
    }

    /// `server_client_free()` for a client that is not a control client: the cached scene, the command queue, the
    /// client record and its terminal owners, then the ui view, in the server's order. The server also drops the
    /// client's control state, which only control clients have.
    pub fn free_client(&self, key: ClientKey) {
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
    pub fn window(&self, size: Size) -> WindowKey {
        let ui = self.borrow();
        let windows = Windows::new(ui.mux());
        let window = windows.register_window(size.width, size.height, 0, 0);
        ui.windows()
            .register(window);
        windows.finish_window_creation(window);
        window
    }

    /// `window_add_pane()`: mux registration, the ui pane companion, the scrollbar style expanded at its production
    /// sampling point, then the pane's screens and order.
    pub fn add_pane(&self, window: WindowKey, other: Option<PaneKey>, flags: SpawnFlags) -> PaneKey {
        let ui = self.borrow();
        let panes = Panes::new(ui.mux());
        let new_pane = panes.register_pane(window, other, 0, flags);
        ui.panes()
            .register(new_pane.key());
        let style = pane_scrollbar_style(ui.formats(), new_pane.key());
        panes.finish_pane(new_pane, style, ui.screen_resources())
    }

    /// `session_create()`: mux registration, the ui status cache, then publication.
    pub fn create_session(&self, init: SessionInit<'_>) -> SessionKey {
        let ui = self.borrow();
        let sessions = Sessions::new(ui.mux());
        let key = sessions.register_session(init);
        StatusView::new(ui).update_cache(key);
        sessions.finish_session_creation(key);
        key
    }

    /// `window_pane_resize()` up to its notice: commits the size through the pane's writer, then resizes the current
    /// mode. The `pane-resized` notice is the server's (`layout_fix::resize_pane`); this fixture has no sink for it.
    pub fn resize_pane(&self, pane: PaneKey, size: Size) {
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
    pub fn fix_panes(&self, window: WindowKey) {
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
    pub fn init_layout(&self, window: WindowKey, pane: PaneKey) {
        step_layout_init(
            self.borrow()
                .mux(),
            window,
            pane,
        );
        self.fix_panes(window);
    }

    /// The visible-screen selection over this fixture's stores, as `ServerBorrow::visible_screens` assembles it.
    pub fn visible_screens(&self) -> VisibleScreens<'_> {
        let ui = self.borrow();
        let mux = ui.mux();
        VisibleScreens::new(mux.mux(), ui.panes(), mux.screens())
    }

    /// A named session with status and locking off and no creation pin, as the root `session` fixture leaves it,
    /// created with its ui status cache.
    pub fn session(&self, name: &[u8]) -> SessionKey {
        let key = self.create_session(quiet_session_init(name));
        self.borrow()
            .mux()
            .with_registry_mut(|registry| crate::mux::test_support::model_registry::unpin_session(registry, key))
            .unwrap();
        key
    }
}

/// The root `PaneFixture` over a [`UiFixture`]: every non-command option default with the session status line off,
/// one 20×5 pane laid out in a window linked at index 0 as the current window of session `input-fixture`, a
/// reply-capturing parser on the pane, and N TERMINAL clients of that session with a minimal terminfo, sized 20×5,
/// whose viewport covers the window. Pane input parsing is the server's (`pane_input::parse_buffer`) and not here.
pub struct PaneFixture {
    ui: UiFixture,
    pane: PaneKey,
    clients: Vec<ClientKey>,
    transcripts: RefCell<Vec<Vec<u8>>>,
}

impl PaneFixture {
    /// Builds the model, the pane's parser and `client_count` terminal clients.
    pub fn new(client_count: usize) -> Self {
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
    pub fn ui(&self) -> &UiFixture {
        &self.ui
    }

    pub fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Everything written to client `index`'s terminal since the fixture was built: the queued output is flushed
    /// through the production transport and appended to the client's transcript, which the transport alone drains.
    pub fn tty_bytes(&self, index: usize) -> Vec<u8> {
        let written = self
            .ui
            .events()
            .formats()
            .clients()
            .bytes(self.clients[index]);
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
            .events()
            .formats()
            .emulator();
        let before = parser_count(emulator.emulator());
        let parser = emulator
            .screens()
            .with_pane_mut(self.pane, PaneScreens::take_input_parser)
            .flatten();
        let expected = before - usize::from(parser.is_some());
        if let Some(parser) = parser {
            ui.with_pane_writer(self.pane, |writer| {
                parser.release(InputBorrow::paneless(
                    emulator.emulator(),
                    writer,
                    emulator.process(),
                    emulator.buffers(),
                ))
            });
        }
        assert_eq!(parser_count(emulator.emulator()), expected);
        for &client in &self.clients {
            let owner = ui
                .clients()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(client));
                    assert_eq!(client_registry::unpin_client(clients, client), Ok(0));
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
    let mut term = Box::new(crate::tty::test_support::term_caps::unregistered(b"test"));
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
    let parser = reply_parser(ui, InputOwner::Pane(pane));
    let screens = ui
        .emulator()
        .screens();
    let previous = screens
        .with_pane_mut(pane, |screens| screens.install_input_parser(parser))
        .expect("fixture pane has screens");
    assert!(previous.is_none());
    screens.remove_flags(pane, ScreenFlags::REDRAW);
}

/// Registers a parser owned by `owner` whose replies are retained for byte assertions (the root `reply_parser`).
pub fn reply_parser(ui: &UiFixture, owner: InputOwner) -> InputParserHandle {
    let emulator = ui.emulator();
    let parser = emulator.with_paneless_input(|input| InputParserHandle::new(input, owner));
    emulator
        .emulator()
        .with_input_parser(parser.owner(), ReplyCapture::capture)
        .unwrap();
    parser
}

/// A pane with production identity, model and deadline ownership in a one-pane window, with its ui companion (the
/// root `pane` fixture delegates here).
pub fn pane(ui: UiBorrow<'_>, size: Size) -> PaneKey {
    let key = model_pane(ui.mux(), size);
    ui.panes()
        .register(key);
    key
}

/// Gives a fixture client the status and message deadline orders that `server_client_create` allocates, so a
/// message or a status redraw can be scheduled for it (the root fixture of the same name delegates here).
pub fn install_status_deadline_orders(ui: UiBorrow<'_>, key: ClientKey) {
    let deadlines = ui
        .mux()
        .deadlines();
    let [status_order, message_order] = [(); 2].map(|()| deadlines.new_deadline_order());
    ui.with_client_view_mut(key, |view| {
        view.set_status_deadline_order(status_order);
        view.set_message_deadline_order(message_order);
    })
    .expect("fixture client view is registered");
}

/// The root `MessageFixture` over a [`UiFixture`]: a fresh message log (empty, numbering from 0) with
/// `message-limit` set. No process-wide lock: the fixture shares no options with other tests.
pub struct MessageFixture {
    ui: UiFixture,
}

impl MessageFixture {
    /// A fresh fixture whose `message-limit` has its default installed, then is set to `limit`.
    pub fn new(limit: i64) -> Self {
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
    pub fn ui(&self) -> &UiFixture {
        &self.ui
    }

    /// Sets the global `message-limit`.
    pub fn set_limit(&self, limit: i64) {
        self.ui
            .borrow()
            .mux()
            .globals()
            .global_options()
            .borrow_mut()
            .set_number(b"message-limit", limit);
    }

    /// The stored messages, oldest first.
    pub fn stored(&self) -> Vec<(Vec<u8>, u32)> {
        let mut stored = self.newest_first();
        stored.reverse();
        stored
    }

    /// The stored messages as the bytes and numbers `show-messages` prints, newest first.
    pub fn newest_first(&self) -> Vec<(Vec<u8>, u32)> {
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
    pub fn add(&self, text: &[u8]) {
        self.ui
            .borrow()
            .message_log()
            .add(
                self.ui
                    .mux_fixture()
                    .option_views(),
                |message| message.bytes(text),
            );
    }
}

/// The root `ScreenOptions` over a [`UiFixture`]: a [`MessageFixture`] with a 1000-message limit plus the
/// `extended-keys` default that screen initialization reads.
pub struct ScreenOptions {
    log: MessageFixture,
}

impl ScreenOptions {
    /// Installs both defaults on a fresh fixture.
    pub fn install() -> Self {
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
    pub fn ui(&self) -> &UiFixture {
        self.log
            .ui()
    }
}

/// Writes into a fresh `sx`×`sy` screen under [`ScreenOptions`], lending the ui bundle
/// to `write`, and returns the cells row by row.
pub fn render(
    sx: u32,
    sy: u32,
    write: impl FnOnce(UiBorrow<'_>, &mut ScreenWriter<'_>),
) -> Vec<Vec<crate::kernel::cell::Cell>> {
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

/// An inactive switch continuation for fixtures that need an owner but no input policy.
pub fn inert_prompt_continuation() -> PromptContinuation {
    PromptContinuation::Switch(ModeId::new(
        PaneKey::from_parts(1, 1).expect("nonzero fixture generation"),
        ModeInstance::new(1).expect("nonzero fixture instance"),
    ))
}

/// Continuation for bare-drop witnesses: dropping the probe's input runs `on_release`, and `on_free` panics because
/// only an explicit `Prompt::free` may run it. The input is no observer, so a witness must never receive input.
pub fn prompt_release_witness(on_release: impl FnOnce() + 'static) -> PromptContinuation {
    PromptContinuation::Probe(PromptProbe::new(
        ReleaseWitness(Some(Box::new(on_release))),
        Some(Box::new(|| panic!("bare prompt drop must not run on_free"))),
    ))
}

/// The root `install_prompt_callbacks`: installs a prompt, replacing any prompt the pane already has.
pub fn install_prompt_callbacks(ui: UiBorrow<'_>, key: PaneKey, callbacks: PromptContinuation) {
    let prompt = Prompt::new(
        ui.prompt(),
        PromptOptions {
            continuation: Some(callbacks),
            ..Default::default()
        },
    );
    ui.with_pane_ui_mut(key, |ui| {
        pane_ui::install_prompt(ui, prompt, Rc::new(pane_prompt::new(None, PromptKind::PROMPT_TYPE_INVALID)))
    });
}

/// The root `install_prompt_witness`: observes explicit freeing without ever receiving prompt input.
pub fn install_prompt_witness(
    ui: UiBorrow<'_>,
    pane: PaneKey,
    on_free: impl FnOnce() + 'static,
) -> Weak<PanePrompt> {
    let callbacks = PromptContinuation::Probe(PromptProbe::new((), Some(Box::new(on_free))));
    install_prompt_callbacks_witness(ui, pane, callbacks)
}

/// The root `install_prompt_callbacks_witness`: installs an unformatted prompt on an empty pane prompt slot.
pub fn install_prompt_callbacks_witness(
    ui: UiBorrow<'_>,
    pane: PaneKey,
    callbacks: PromptContinuation,
) -> Weak<PanePrompt> {
    let prompt = Prompt::new(
        ui.prompt(),
        PromptOptions {
            flags: PromptFlags::NO_FORMAT,
            continuation: Some(callbacks),
            ..PromptOptions::default()
        },
    );
    let data = Rc::new(pane_prompt::new(None, PromptKind::default()));
    let witness = Rc::downgrade(&data);
    let replaced = ui
        .with_pane_ui_mut(pane, |ui| pane_ui::install_prompt(ui, prompt, data))
        .unwrap();
    assert!(replaced.is_none());
    witness
}

/// Runs its observation once, when the owning prompt capture is dropped.
struct ReleaseWitness(Option<Box<dyn FnOnce()>>);

impl Drop for ReleaseWitness {
    fn drop(&mut self) {
        if let Some(on_release) = self
            .0
            .take()
        {
            on_release();
        }
    }
}

/// Inserts a client record and registers its ui view, using only the live presentation inputs.
pub fn register_client(
    ui: UiBorrow<'_>,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
    let key = insert_client(ui.clients(), name, flags, session);
    ui.views()
        .register(key);
    key
}

/// Named forwarders that build a menu's private rows.
pub mod menu {
    pub use crate::ui::overlay::test_hooks::{menu_fixture, push_entry};
}

/// Named forwarder to the mode context constructor only mode dispatch uses.
pub mod mode_ctx {
    pub use crate::ui::mode::test_hooks::mode_ctx;
}

/// Named forwarders to the client list's private row building, row pins and teardown.
pub mod client_mode {
    pub use crate::ui::mode::test_hooks::{build_rows, client_teardown as teardown, rows};
}

/// Named forwarder to the clock mode's private resize callback.
pub mod clock_mode {
    pub use crate::ui::mode::test_hooks::clock_resize as resize;
}

/// The mode state owner and its screen projection, whose module is private to ui; tests above ui that write their
/// own mode states implement and hold them.
pub mod mode_state {
    pub use crate::ui::mode::state::{ModeState, ModeStateScreen};
    pub use crate::ui::mode::test_hooks::mode_state_new as new;
}

/// The per-window and per-client presentation records, whose modules are private to ui.
pub mod presentation {
    pub use crate::ui::client_view::ClientViewState;
    pub use crate::ui::window_ui::WindowUi;
}

/// Named forwarder to the pane writer's output dispatcher, whose type is private to ui.
pub mod screen_dispatch {
    pub use crate::ui::screen_dispatch::test_hooks::screen_dispatch;
}

/// Named forwarders to the customize mode's saved target, key row tags and option snapshots.
pub mod customize_mode {
    pub use crate::ui::mode::test_hooks::{binding_tag, new_item, saved_target, snapshot_option};
}

/// Named forwarders to the switch list's private template, filter, rows and matches.
pub mod switch_mode {
    pub use crate::ui::mode::test_hooks::{highlights, item_list, matches, score, set_filter, set_format, text};
}

/// Named forwarders to the tree list's private state construction and preview arrow columns.
pub mod tree_mode {
    pub use crate::ui::mode::test_hooks::{clear_preview_arrows, preview_state};
}

/// Named forwarders to a prompt's private editing state and steps.
pub mod prompt {
    pub use crate::ui::prompt::test_hooks::{
        alive, fixture, handle_key, has_identity, identity, input_ready, insert, prepare_callback, set_flags,
    };
}

/// Named forwarders to the redraw pass's private scene building, full draw and scrollbar geometry.
pub mod screen_redraw {
    pub use crate::ui::redraw::test_hooks::{
        MENU_SPANS, RedrawMenuCell, RedrawScrollbarCell, RedrawSpanContent, ScrollbarSlider, draw_all,
        make_scene, redraw_context, scrollbar_slider,
    };
}

/// Named forwarders to the installed menu's geometry, selection and completion.
pub mod menu_state {
    pub use crate::ui::overlay::test_hooks::{area, choice, resize, select_initial, take_cb};
}

/// Named forwarders to the client's title, status message and prompt ownership.
pub mod client_view {
    pub use crate::ui::client_view::test_hooks::{
        install_prompt, message_ignore_styles, set_title, show_message, take_prompt, title,
    };
}

/// Named forwarder to shared pane-prompt metadata construction.
pub mod pane_prompt {
    pub use crate::ui::pane::test_hooks::new;
}

/// Named forwarders to the pane's prompt, mode stack and cached presentation.
pub mod pane_ui {
    pub use crate::ui::pane::test_hooks::{
        border_range, copy_mode_offset, find_mode_entry, insert_mode_entry, install_prompt, last_theme,
        mode_count, mode_entry_mut, prompt, prompt_data, set_scrollbar_slider, take_mode_entry,
    };
}

/// Named forwarders to the UI bundle's mode identity allocation and history clock.
pub mod ui_borrow {
    pub use crate::ui::ui_borrow::test_hooks::{history_clock, new_mode_instance};
}

/// Named forwarders to mode entry construction, initialization and visible state.
pub mod mode_entry {
    pub use crate::ui::mode::test_hooks::{
        finish_initialization, install_state, mode_entry_new as new, prefix, visible_state,
    };
}

/// Named forwarder to the shared prompt identity's continuation slot.
pub mod prompt_identity {
    pub use crate::ui::prompt::test_hooks::continuation_mut;
}

/// Named forwarders to tree construction, row building, screen access and teardown.
pub mod mode_tree {
    pub use crate::ui::mode::test_hooks::{
        add, build_lines, close, mode_tree_new as new, mode_tree_resize as resize, with_screen, with_screen_mut,
    };
}

/// Named forwarders to tree nodes, expansion and initial search state.
pub mod tree_model {
    pub use crate::ui::mode::test_hooks::{expanded, item_mut, new_search, snapshot_nodes};
}

/// Named forwarder to typed prompt history insertion.
pub mod history_view {
    pub use crate::ui::prompt::test_hooks::add;
}

/// Named forwarders to window menu ownership and cached border cells.
pub mod window_ui {
    pub use crate::ui::window_ui::test_hooks::{install_menu, set_border_cells, set_menu_last};
}

/// Named forwarders to cached redraw rows, menu geometry and fill cells.
pub mod scene {
    pub use crate::ui::redraw::test_hooks::{inside_cell, lines, menu_geometry, outside_cell};
}

/// Named forwarder to a tree mode's non-owning pane identity.
pub mod mode_pane {
    pub use crate::ui::mode::test_hooks::mode_pane_new as new;
}

/// Named forwarders to copy mode's search counts, backing ownership and selected text.
pub mod copy_mode {
    pub use crate::ui::mode::test_hooks::{append_selected_line, backing_mut, counts};
}

/// Named forwarders to status and prompt redraws.
pub mod status_view {
    pub use crate::ui::status::test_hooks::{redraw, redraw_prompt};
}

/// Named forwarder to pane border status rendering.
pub mod window_border {
    pub use crate::ui::redraw::test_hooks::make_pane_status;
}

/// Named forwarder to the active status screen choice.
pub mod status_line {
    pub use crate::ui::status::test_hooks::is_base_screen_active;
}
