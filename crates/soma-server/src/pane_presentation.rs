use soma_cell::cell::Cell;
use soma_client::client::Client;
use soma_client::client_flags::ClientFlags;
use soma_client::client_registry::ClientRegistry;
use soma_colour::colour::Colour;
use soma_colour::theme::{ClientTheme, ColourComponent};
use soma_emulator::input::parser::input_request::InputRequestId;
use soma_emulator::pane_presentation_query::PanePresentationQuery;
use soma_emulator::pane_screens::ScreenFlags;
use soma_emulator::screen::screen::ScreenMode;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_format::pane_styles::PaneStyles;
use soma_id::model_key::{ClientKey, PaneKey, WindowKey};
use soma_mux::model_registry::ModelRegistry;
use soma_mux::window::appearance::default_cursor_value;
use soma_mux::window::pane_stream_facts::PaneStreamFacts;
use soma_pane_io::pane_io::PaneIo;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_tty::term::TtyCode;
use soma_ui::pane::visible_screen::with_pane_screen;

use super::server_borrow::ServerBorrow;

/// Port of `window_pane_default_cursor()`: applies inherited defaults to the visible pane or mode screen.
pub(crate) fn apply_default_cursor(server: ServerBorrow<'_>, pane: PaneKey) {
    let formats = server.formats();
    let cursor = default_cursor_value(
        formats
            .clients()
            .options(),
        pane,
    );
    server
        .visible_screens()
        .write(pane, |screen| screen.apply_default_cursor(cursor))
        .expect("cursor pane disappeared");
}

/// Live presentation and terminal requests for one synchronous input use case.
pub(crate) struct PanePresentation<'a> {
    server: ServerBorrow<'a>,
}

impl<'a> PanePresentation<'a> {
    /// Assembles the adapter without borrowing stores or sampling presentation state.
    pub(crate) fn new(server: ServerBorrow<'a>) -> Self {
        Self {
            server,
        }
    }

    /// Sends a pending theme change only to a live pane whose visible screen requested updates.
    /// Ports `window_pane_send_theme_update()`: unchanged themes preserve the pending flag.
    pub(crate) fn send_theme_update(&self, pane: PaneKey) {
        if !self.theme_update_requested(pane) {
            return;
        }
        let theme = self.resolve_theme(Some(pane));
        if !self.replace_last_theme(pane, theme) {
            return;
        }
        soma_mux::window::panes::Panes::new(
            self.server
                .mux(),
        )
        .send_theme_update(pane, theme);
    }

    /// Reads UI first and releases it before constructing the control-client snapshot.
    fn control_colour(&self, pane: PaneKey, component: ColourComponent) -> Option<Colour> {
        let colour = self
            .server
            .ui()
            .with_pane_ui(pane, |ui| ui.control_colour(component))??;
        let has_control_client = self
            .server
            .clients()
            .with_clients(|clients| {
                clients
                    .client_keys()
                    .into_iter()
                    .any(|key| {
                        let client = clients
                            .client(key)
                            .expect("active client disappeared");
                        client
                            .flags()
                            .contains(ClientFlags::CONTROL)
                    })
            });
        has_control_client.then_some(colour)
    }

    /// Uses the first attached client's reported component, retaining model-before-client borrows.
    fn client_colour(&self, pane: PaneKey, component: ColourComponent) -> Option<Colour> {
        self.server
            .clients()
            .with_registry_and_clients(|models, clients| {
                let pane = models
                    .pane(pane)
                    .expect("theme pane disappeared");
                let window = pane
                    .window_key()
                    .expect("pane has no window");
                attached_clients(models, clients, window).find_map(|client| {
                    let (foreground, background) = client
                        .tty()
                        .reported_colours();
                    match component {
                        ColourComponent::Foreground => foreground,
                        ColourComponent::Background => background,
                    }
                })
            })
    }

    /// Ports `window_pane_get_theme()`: agreed client reports precede background brightness.
    fn resolve_theme(&self, pane: Option<PaneKey>) -> ClientTheme {
        let Some(pane) = pane else {
            return ClientTheme::THEME_UNKNOWN;
        };
        let reported = self
            .server
            .clients()
            .with_registry_and_clients(|models, clients| {
                let pane = models
                    .pane(pane)
                    .expect("theme pane disappeared");
                let window = pane
                    .window_key()
                    .expect("pane has no window");
                let mut light = false;
                let mut dark = false;
                for client in attached_clients(models, clients, window) {
                    match client.theme() {
                        ClientTheme::THEME_LIGHT => light = true,
                        ClientTheme::THEME_DARK => dark = true,
                        _ => {}
                    }
                }
                match (light, dark) {
                    (true, false) => Some(ClientTheme::THEME_LIGHT),
                    (false, true) => Some(ClientTheme::THEME_DARK),
                    _ => None,
                }
            });
        if let Some(theme) = reported {
            return theme;
        }
        match Colour::try_from(self.background(pane)) {
            Ok(background) => background.background_theme(),
            Err(_) => ClientTheme::THEME_UNKNOWN,
        }
    }

    /// Samples exit, pending change and visible-screen mode in their original borrow order.
    fn theme_update_requested(&self, key: PaneKey) -> bool {
        let server = self.server;
        let mux = server.mux();
        mux.with_registry_and_pane_process(|registry, processes| {
            let pane = registry
                .pane(key)
                .expect("theme pane disappeared");
            let empty = PaneIo::default();
            let io = processes
                .streams()
                .get(key)
                .unwrap_or(&empty);
            !pane.has_exited(PaneStreamFacts::of(io))
                && mux
                    .screens()
                    .flags(key)
                    .contains(ScreenFlags::THEMECHANGED)
                && server
                    .ui()
                    .with_pane_uis(|uis| {
                        let screens = mux
                            .screens()
                            .borrow();
                        with_pane_screen(uis.get(key), screens.get(key), |screen| {
                            screen
                                .mode()
                                .contains(ScreenMode::THEME_UPDATES)
                        })
                    })
        })
    }

    /// Hand-inserted fixtures retain the former empty-pane theme until UI registration.
    fn replace_last_theme(&self, pane: PaneKey, theme: ClientTheme) -> bool {
        self.server
            .ui()
            .with_pane_ui_mut(pane, |ui| ui.replace_last_theme(theme))
            .unwrap_or(theme != ClientTheme::THEME_UNKNOWN)
    }
}

impl PanePresentationQuery for PanePresentation<'_> {
    fn control_foreground(&self, pane: PaneKey) -> i32 {
        self.server
            .mux()
            .with_registry(|models| {
                models
                    .pane(pane)
                    .expect("theme pane disappeared");
            });
        self.control_colour(pane, ColourComponent::Foreground)
            .map_or(-1, i32::from)
    }

    fn foreground(&self, pane: PaneKey) -> i32 {
        self.client_colour(pane, ColourComponent::Foreground)
            .map_or(-1, i32::from)
    }

    fn background(&self, pane: PaneKey) -> i32 {
        self.server
            .mux()
            .with_registry(|models| {
                models
                    .pane(pane)
                    .expect("theme pane disappeared");
            });
        if let Some(colour) = self.control_colour(pane, ColourComponent::Background) {
            return colour.into();
        }
        // Style expansion can re-enter models, so no model/client borrow crosses it.
        let default_cell = self.default_cell(pane);
        if !default_cell
            .background
            .is_default_or_terminal()
        {
            return default_cell
                .background
                .into();
        }
        self.client_colour(pane, ColourComponent::Background)
            .map_or(-1, i32::from)
    }

    fn theme(&self, pane: PaneKey) -> ClientTheme {
        self.resolve_theme(Some(pane))
    }

    fn default_cell(&self, pane: PaneKey) -> Cell {
        PaneStyles::new(
            self.server
                .formats(),
            pane,
        )
        .colours()
        .0
    }

    fn set_pane_last_theme(&self, pane: PaneKey, theme: ClientTheme) {
        self.server
            .ui()
            .with_pane_ui_mut(pane, |ui| ui.set_last_theme(theme));
    }

    fn take_visible_screen(&self, pane: PaneKey) -> WriterScreen<'_> {
        self.server
            .visible_screens()
            .take(pane)
    }

    fn send_query_bytes(&self, client: ClientKey, bytes: &[u8]) -> i32 {
        let clients = self
            .server
            .clients();
        clients
            .output()
            .send(client, TtyOutputCommand::Bytes(bytes))
    }

    fn clipboard_query(&self, client: ClientKey) -> i32 {
        let clients = self
            .server
            .clients();
        clients
            .output()
            .send(client, TtyOutputCommand::CodeStrings(TtyCode::TTYC_MS, b"", b"?"))
    }

    fn latest_input_client(&self, pane: PaneKey) -> Option<ClientKey> {
        self.server
            .clients()
            .with_registry_and_clients(|models, clients| {
                let window = models
                    .pane(pane)?
                    .window_key()?;
                let client_keys = clients.client_keys();
                let mut chosen = None;
                for key in client_keys {
                    let client = clients
                        .client(key)
                        .expect("request client is registered");
                    let Some(session) = client.session_key() else { continue };
                    if client
                        .flags()
                        .intersects(ClientFlags::UNATTACHED)
                        || !client.terminal_started()
                        || !models
                            .session_records()
                            .has_window(session, window)
                    {
                        continue;
                    }
                    let time = client.activity_time();
                    // Strict comparison preserves the first client on an activity-time tie.
                    if chosen.is_none_or(|(_, previous)| time > previous) {
                        chosen = Some((key, time));
                    }
                }
                let (key, _) = chosen?;
                Some(key)
            })
    }

    fn first_input_request(&self, client: ClientKey) -> Option<InputRequestId> {
        self.server
            .clients()
            .with_clients(|clients| {
                let requests = clients
                    .client(client)?
                    .input_requests();
                requests
                    .front()
                    .copied()
            })
    }

    fn link_input_request(&self, client: ClientKey, request: InputRequestId) {
        self.server
            .clients()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(client)
                    .expect("chosen client is registered");
                client
                    .input_requests_mut()
                    .push_back(request);
            });
    }

    fn unlink_input_request(&self, client: ClientKey, request: InputRequestId) {
        self.server
            .clients()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(client)
                    .expect("input request client missing");
                let requests = client.input_requests_mut();
                let index = requests
                    .iter()
                    .position(|candidate| *candidate == request)
                    .expect("input request missing from client");
                let _ = requests.remove(index);
            });
    }
}

/// Filters the accept-order snapshot only after the caller resolves the pane's retained parent.
fn attached_clients<'a>(
    models: &'a ModelRegistry,
    clients: &'a ClientRegistry,
    window: WindowKey,
) -> impl Iterator<Item = &'a Client> {
    clients
        .client_keys()
        .into_iter()
        .filter_map(move |key| {
            let client = clients
                .client(key)
                .expect("active client disappeared");
            let session = client.session_key()?;
            let session = models.session(session)?;
            if client
                .flags()
                .intersects(ClientFlags::UNATTACHED)
                || !models
                    .session_records()
                    .has_window(
                        session
                            .key()
                            .expect("registered session has no key"),
                        window,
                    )
            {
                return None;
            }
            Some(client)
        })
}

#[cfg(test)]
mod tests {
    use soma_slots::slot_map::SlotMap;

    use super::*;
    use crate::test_fixtures::{self as S, PaneFixture};

    /// Given pane cursor options and a visible mode, applying the defaults changes only the mode screen.
    #[test]
    fn default_cursor_reaches_the_visible_screen() {
        use soma_colour::colour::AnsiColour;
        use soma_config::options::option_def::OptionDef;
        use soma_emulator::screen::default_cursor::CursorStyle;
        use soma_emulator::screen::screen::Screen;
        use soma_emulator::screen_output::ScreenAppearance;
        use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
        use soma_ui::mode::descriptor::ModeInitArgs;
        use tokio::runtime;

        use crate::pane_mode;
        // Given
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let key = fixture.pane();
        let base_cursor = server
            .mux()
            .with_registry_and_screens_mut(|registry, screens| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                for name in [b"cursor-style".as_slice(), b"cursor-colour"] {
                    pane.options_mut()
                        .set_default(OptionDef::find(name).unwrap(), None);
                }
                pane.options_mut()
                    .set_number(b"cursor-style", 5);
                pane.options_mut()
                    .set_string(b"cursor-colour", b"red", false);
                let pane = screens
                    .get(key)
                    .unwrap();
                let appearance = ScreenAppearance::from(pane.base());
                (appearance.default_cursor_style, appearance.default_mode, appearance.default_cursor_colour)
            });
        assert!(pane_mode::enter(
            server,
            key,
            None,
            &WINDOW_CLOCK_MODE,
            |context, _| {
                let mut screen = Screen::default();
                screen.init(
                    server
                        .ui()
                        .screen_resources(),
                    20,
                    5,
                    0,
                );
                let order = server
                    .mux()
                    .ranks()
                    .next();
                context.install_state(
                    ClockMode::new(
                        Some(Box::new(screen)),
                        0,
                        order,
                        context
                            .id()
                            .deadline_owner(),
                    ),
                    false,
                );
                true
            },
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None
            },
            false,
        ));

        // When
        apply_default_cursor(server, key);

        // Then
        server
            .visible_screens()
            .read(key, |screen| {
                let appearance = ScreenAppearance::from(screen);
                assert_eq!(appearance.default_cursor_style, CursorStyle::Bar);
                assert!(
                    appearance
                        .default_mode
                        .contains(ScreenMode::CURSOR_BLINKING)
                );
                assert_eq!(appearance.default_cursor_colour, Colour::Basic(AnsiColour::Red));
            })
            .unwrap();
        server
            .mux()
            .with_registry_and_screens(|_, screens| {
                let pane = screens
                    .get(key)
                    .unwrap();
                let appearance = ScreenAppearance::from(pane.base());
                assert_eq!(
                    (
                        appearance.default_cursor_style,
                        appearance.default_mode,
                        appearance.default_cursor_colour,
                    ),
                    base_cursor,
                    "the base screen keeps its defaults while a mode is visible"
                );
            });
    }

    mod input_request_lifetimes {
        use soma_client::client_flags::ClientFlags;
        use soma_client::client_view::ClientView;
        use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
        use soma_id::model_key::ClientKey;
        use soma_mux::target_navigator::SessionChoice;
        use soma_tty::client_tty::tty::TtyFlags;

        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::PaneFixture;

        /// A visible pane and a separately owned client let each test retire the client explicitly.
        fn request_scene() -> (PaneFixture, ClientKey) {
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            // Target lookup only uses sessions whose current window has an active pane.
            server
                .mux()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(fixture.pane()));
                });
            let session = server
                .mux()
                .with_registry(|registry| {
                    registry
                        .targets()
                        .pane_target(fixture.pane(), SessionChoice::MostRecent)
                        .unwrap()
                        .session
                });
            let client = fixture
                .fixture()
                .ui()
                .client_with(b"input-requests", ClientFlags::TERMINAL, session);
            server
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED);
                });
            (fixture, client)
        }

        fn take_parser(fixture: &PaneFixture) -> InputParserHandle {
            fixture
                .fixture()
                .borrow()
                .mux()
                .screens()
                .with_pane_mut(fixture.pane(), |screens| {
                    screens
                        .take_input_parser()
                        .unwrap()
                })
                .unwrap()
        }

        fn retire_client(server: ServerBorrow<'_>, client: ClientKey) {
            let clients = server.clients();
            assert!(clients.with_clients_mut(|clients| clients.detach_client(client)));
            ClientView::new(clients, client).release();
            let owner = clients
                .with_clients_mut(|clients| clients.remove_client(client))
                .unwrap();
            assert!(
                owner
                    .input_requests()
                    .is_empty()
            );
            assert!(clients.with_clients(|clients| {
                clients
                    .client(client)
                    .is_none()
            }));
            drop(owner);
        }

        #[test]
        fn parser_teardown_removes_its_ids_from_the_client() {
            use soma_runtime::runtime_startup;

            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let (fixture, client) = request_scene();
            let server = fixture
                .fixture()
                .borrow();
            let request_count = || {
                server
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client(client)
                            .unwrap()
                            .input_requests()
                            .len()
                    })
            };
            fixture.parse(b"\x1b]4;1;?\x1b\\");
            assert_eq!(request_count(), 1);

            let parser = take_parser(&fixture);
            let owner = parser.owner();
            server.with_input(Some(fixture.pane()), |input| parser.release(input));
            assert_eq!(
                server
                    .ui()
                    .emulator()
                    .with_input_parser(owner, |_| ()),
                None
            );
            assert_eq!(request_count(), 0);
            retire_client(server, client);
        }

        #[test]
        fn client_teardown_removes_its_requests_from_the_parser_owner() {
            use soma_colour::colour::Colour;
            use soma_emulator::input::parser::reply_dispatch::{self, InputReply};
            use soma_runtime::runtime_startup;

            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let (fixture, client) = request_scene();
            let server = fixture
                .fixture()
                .borrow();
            fixture.parse(b"\x1b]4;1;?\x1b\\");
            server.with_input(None, |input| reply_dispatch::input_cancel_requests(input, client));

            assert_eq!(
                server
                    .clients()
                    .with_clients(|clients| clients
                        .client(client)
                        .unwrap()
                        .input_requests()
                        .len()),
                0
            );
            server.with_input(None, |input| {
                assert_eq!(
                    reply_dispatch::input_request_reply(
                        input,
                        client,
                        InputReply::Palette {
                            index: 1,
                            colour: Colour::Rgb(1, 2, 3),
                        }
                    ),
                    None
                );
            });
            fixture.parse(b"\x1b[6n");
            assert_eq!(fixture.replies(), b"\x1b[1;1R", "cancelled queries must not hold later replies");
            let parser = take_parser(&fixture);
            let owner = parser.owner();
            server.with_input(Some(fixture.pane()), |input| parser.release(input));
            assert_eq!(
                server
                    .ui()
                    .emulator()
                    .with_input_parser(owner, |_| ()),
                None
            );
            retire_client(server, client);
            assert_eq!(
                server.with_input(None, |input| input
                    .presentation()
                    .first_input_request(client)),
                None
            );
        }

        /// Given earlier and queued queries, when a later palette reply arrives, then replies keep parser order.
        #[test]
        fn client_reply_discards_earlier_queries_then_releases_queued_replies_in_parser_order() {
            use soma_colour::colour::Colour;
            use soma_emulator::input::parser::reply_dispatch::{self, InputReply};
            use soma_runtime::runtime_startup;

            // Given
            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let (fixture, client) = request_scene();
            let server = fixture
                .fixture()
                .borrow();
            fixture.parse(b"\x1b]4;1;?\x1b\\\x1b]4;3;?\x1b\\\x1b[6n");
            assert_eq!(
                server
                    .clients()
                    .with_clients(|clients| clients
                        .client(client)
                        .unwrap()
                        .input_requests()
                        .len()),
                2
            );
            assert!(
                fixture
                    .replies()
                    .is_empty(),
                "queued reply overtook the palette queries"
            );

            // When
            assert_eq!(
                server.with_input(None, |input| reply_dispatch::input_request_reply(
                    input,
                    client,
                    InputReply::Palette {
                        index: 3,
                        colour: Colour::Rgb(0x0a, 0xb0, 0xff),
                    },
                )),
                None
            );

            // Then
            assert_eq!(
                fixture.replies(),
                b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\\x1b[1;1R",
                "queued replies overtook the palette reply"
            );
            assert_eq!(
                server
                    .clients()
                    .with_clients(|clients| clients
                        .client(client)
                        .unwrap()
                        .input_requests()
                        .len()),
                0
            );
            fixture.parse(b"\x1b[6n");
            assert_eq!(fixture.replies(), b"\x1b[1;1R", "completed queries held or replayed a reply");
            let parser = take_parser(&fixture);
            server.with_input(Some(fixture.pane()), |input| parser.release(input));
            retire_client(server, client);
        }
    }

    #[test]
    fn reported_colours_require_a_control_client_and_reads_release_ui_borrows() {
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let key = SlotMap::<PaneKey, ()>::new().insert(());
        let ui = server.ui();
        ui.panes()
            .register(key);
        let presentation = PanePresentation::new(server);
        let client = fixture
            .ui()
            .client(b"pane-ui-colours");
        server
            .clients()
            .with_clients_mut(|_| {
                assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
            });
        ui.with_pane_ui_mut(key, |ui| ui.set_control_colours(Some(Colour::Terminal), Some(Colour::Default)));
        assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
        server
            .clients()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(client)
                    .unwrap();
                client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
            });
        assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), Some(Colour::Default));
        assert_eq!(presentation.control_colour(key, ColourComponent::Background), Some(Colour::Terminal));
        assert_eq!(ui.with_pane_ui_mut(key, |ui| ui.set_control_colours(None, None)), Some(()));
    }

    /// Unregistered model fixtures preserve their former empty-pane presentation defaults.
    #[test]
    fn unregistered_presentation_retains_empty_pane_defaults() {
        let fixture = S::ServerFixture::new();
        let key = SlotMap::<PaneKey, ()>::new().insert(());
        let presentation = PanePresentation::new(fixture.borrow());
        assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
        assert_eq!(presentation.control_colour(key, ColourComponent::Background), None);
        assert!(!presentation.replace_last_theme(key, ClientTheme::THEME_UNKNOWN));
        assert!(presentation.replace_last_theme(key, ClientTheme::THEME_LIGHT));
    }

    mod theme {
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;

        use super::*;

        /// Given a pending theme change, when the theme is unchanged, then only a later change commits it.
        #[test]
        fn unchanged_theme_preserves_pending_change_and_changed_theme_commits_it() {
            use std::os::unix::net;

            use soma_runtime::runtime_startup;

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let key = fixture.pane();
            let (endpoint, _peer) = net::UnixStream::pair().unwrap();
            server
                .ui()
                .with_pane_ui_mut(key, |ui| ui.set_last_theme(ClientTheme::THEME_LIGHT));
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                processes
                    .streams_mut()
                    .get_mut(key)
                    .unwrap()
                    .install_endpoint(NativeEndpoint::create(endpoint.into(), true, true));
                mux.screens()
                    .with_pane_mut(key, |screens| {
                        screens
                            .base_mut()
                            .set_mode(ScreenMode::THEME_UPDATES)
                    })
                    .unwrap();
                pane.options_mut()
                    .set_string(b"window-style", b"bg=white", false);
                mux.screens()
                    .mark_style_changed(pane.model_key(), true);
            });
            // When / Then
            PanePresentation::new(server).send_theme_update(key);
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                assert!(
                    mux.screens()
                        .flags(pane.model_key())
                        .contains(ScreenFlags::THEMECHANGED)
                );
                assert_eq!(
                    processes
                        .get(key)
                        .unwrap()
                        .io()
                        .endpoint()
                        .unwrap()
                        .pending_write_bytes(),
                    0
                );
                pane.options_mut()
                    .set_string(b"window-style", b"bg=black", false);
                mux.screens()
                    .mark_style_changed(pane.model_key(), false);
            });
            PanePresentation::new(server).send_theme_update(key);
            assert!(!PanePresentation::new(server).replace_last_theme(key, ClientTheme::THEME_DARK));
            mux.with_registry_and_pane_process(|registry, processes| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    !mux.screens()
                        .flags(pane.model_key())
                        .contains(ScreenFlags::THEMECHANGED)
                );
                assert_eq!(
                    processes
                        .get(key)
                        .unwrap()
                        .io()
                        .endpoint()
                        .unwrap()
                        .pending_write_bytes(),
                    b"\x1b[?997;1n".len()
                );
            });
        }

        /// Given stored control colours and no client, when queried, then both colours are unavailable.
        #[test]
        fn control_colour_requires_an_active_control_client() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let (_, key) = S::window_with_pane(server);
            server
                .ui()
                .with_pane_ui_mut(key, |ui| {
                    ui.set_control_colours(Some(Colour::Terminal), Some(Colour::Default))
                });
            let presentation = PanePresentation::new(server);
            assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
            assert_eq!(presentation.control_colour(key, ColourComponent::Background), None);
        }

        /// Given no reported control colour, when queried, then the client snapshot is never constructed.
        #[test]
        fn missing_control_colours_do_not_construct_client_iterators() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let (_, key) = S::window_with_pane(server);
            let presentation = PanePresentation::new(server);
            for component in [ColourComponent::Foreground, ColourComponent::Background] {
                assert_eq!(
                    server
                        .clients()
                        .with_clients_mut(|_| presentation.control_colour(key, component)),
                    None
                );
            }
        }

        mod resolution {
            use super::*;

            /// Given no attached clients, when colours are queried, then only an explicit style supplies background.
            #[test]
            fn explicit_background_determines_theme_without_clients() {
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                let server = fixture
                    .fixture()
                    .borrow();
                let mux = server.mux();
                let key = fixture.pane();
                let presentation = PanePresentation::new(server);

                // When / Then
                assert_eq!(presentation.foreground(key), -1, "no reported foreground");
                assert_eq!(presentation.control_foreground(key), -1, "no control foreground");
                assert_eq!(presentation.resolve_theme(None), ClientTheme::THEME_UNKNOWN, "no pane");
                for (style, background, theme) in [
                    (b"bg=black".as_slice(), 0, ClientTheme::THEME_DARK),
                    (b"bg=white".as_slice(), 7, ClientTheme::THEME_LIGHT),
                ] {
                    mux.with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        pane.options_mut()
                            .set_string(b"window-style", style, false);
                        mux.screens()
                            .mark_style_changed(pane.model_key(), false);
                    });
                    assert_eq!(presentation.background(key), background, "explicit background {style:?}");
                    assert_eq!(presentation.theme(key), theme, "background theme {style:?}");
                }
            }

            /// Given theme updates disabled, when a change is pending, then no reply is emitted or change consumed.
            #[test]
            fn disabled_updates_keep_the_pending_change() {
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                let server = fixture
                    .fixture()
                    .borrow();
                let mux = server.mux();
                mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    mux.screens()
                        .insert_flags(pane.model_key(), ScreenFlags::THEMECHANGED);
                });

                // When
                PanePresentation::new(server).send_theme_update(fixture.pane());

                // Then
                assert!(
                    fixture
                        .replies()
                        .is_empty(),
                    "disabled theme replies"
                );
                mux.with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        mux.screens()
                            .flags(pane.model_key())
                            .contains(ScreenFlags::THEMECHANGED)
                    );
                });
            }
        }
    }
}
