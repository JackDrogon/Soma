use super::ServerBorrow;
use crate::client::{Client, ClientRegistry};
use crate::emulator::input::InputRequestId;
use crate::emulator::pane_presentation_query::PanePresentationQuery;
use crate::emulator::pane_screens::ScreenFlags;
use crate::emulator::screen::ScreenMode;
use crate::emulator::screen_write::WriterScreen;
use crate::format::pane_styles::PaneStyles;
use crate::kernel::cell::Cell;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::colour::Colour;
use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
use crate::kernel::theme::{ClientTheme, ColourComponent};
use crate::mux::ModelRegistry;
use crate::mux::window::default_cursor_value;
use crate::process::PaneIo;
use crate::tty::{TtyCode, TtyOutputCommand};
use crate::ui::pane::with_pane_screen;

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
        crate::mux::window::Panes::new(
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
                .get(key)
                .map_or(&empty, |record| record.io());
            !pane.has_exited(io)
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
    use super::*;
    use crate::config::options::OptionDef;
    use crate::emulator::screen::{CursorStyle, Screen};
    use crate::emulator::test_support::screen::{default_cursor_style, default_mode};
    use crate::kernel::colour::AnsiColour;
    use crate::kernel::geometry::Size;
    use crate::server::test_support::{self as S, PaneFixture};
    use crate::ui::mode::test_support::install_mode_screen;
    use crate::ui::test_support as U;

    /// Given pane cursor options and a visible mode, applying the defaults changes only the mode screen.
    #[test]
    fn default_cursor_reaches_the_visible_screen() {
        // Given
        let runtime = tokio::runtime::Builder::new_current_thread()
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
                (
                    default_cursor_style(pane.base()),
                    default_mode(pane.base()),
                    pane.base()
                        .default_cursor_colour(),
                )
            });
        install_mode_screen(server.ui(), key, Screen::default());

        // When
        crate::server::pane_presentation::apply_default_cursor(server, key);

        // Then
        server
            .visible_screens()
            .read(key, |screen| {
                assert_eq!(default_cursor_style(screen), CursorStyle::Bar);
                assert!(default_mode(screen).contains(ScreenMode::CURSOR_BLINKING));
                assert_eq!(screen.default_cursor_colour(), Colour::Basic(AnsiColour::Red));
            })
            .unwrap();
        server
            .mux()
            .with_registry_and_screens(|_, screens| {
                let pane = screens
                    .get(key)
                    .unwrap();
                assert_eq!(
                    (
                        default_cursor_style(pane.base()),
                        default_mode(pane.base()),
                        pane.base()
                            .default_cursor_colour(),
                    ),
                    base_cursor,
                    "the base screen keeps its defaults while a mode is visible"
                );
            });
    }

    mod input_request_lifetimes {
        use crate::client::test_support::client_registry;
        use crate::emulator::input::{
            InputOwner, InputParser, InputParserHandle, InputReply, InputRequestId, input_cancel_requests,
            input_request_reply,
        };
        use crate::emulator::test_support::input::{queue_reply, reply_queue_is_empty};
        use crate::kernel::colour::Colour;
        use crate::kernel::model_key::ClientKey;
        use crate::server::test_support::{self as S, registered_parser_count};

        struct RegisteredClient<'a> {
            core: &'a S::ServerFixture,
            key: ClientKey,
        }

        impl<'a> RegisteredClient<'a> {
            fn new(fixture: &'a S::ServerFixture) -> Self {
                let key = fixture
                    .ui()
                    .client(b"input-requests");
                Self {
                    core: fixture,
                    key,
                }
            }

            fn request_count(&self) -> usize {
                self.core
                    .borrow()
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client(self.key)
                            .expect("registered test client")
                            .input_requests()
                            .len()
                    })
            }

            fn link_palette_request(&mut self, parser: &mut InputParser, index: i32) -> InputRequestId {
                let id = self
                    .core
                    .borrow()
                    .with_input(None, |input| {
                        crate::emulator::test_support::input::link_palette_request(
                            input, parser, self.key, index,
                        )
                    });
                self.core
                    .borrow()
                    .clients()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(self.key)
                            .expect("registered test client")
                            .input_requests_mut()
                            .push_back(id);
                    });
                id
            }

            fn free(self) {
                assert_eq!(self.request_count(), 0);
                let clients = self
                    .core
                    .borrow()
                    .clients();
                assert!(clients.with_clients_mut(|clients| clients.detach_client(self.key)));
                assert_eq!(
                    clients.with_clients_mut(|clients| client_registry::unpin_client(clients, self.key)),
                    Ok(0)
                );
                let owner = clients
                    .with_clients_mut(|clients| clients.remove_client(self.key))
                    .expect("test client registration missing");
                assert!(
                    owner
                        .input_requests()
                        .is_empty()
                );
                assert!(clients.with_clients(|clients| {
                    clients
                        .client(self.key)
                        .is_none()
                }));
                drop(owner);
            }
        }

        #[test]
        fn parser_teardown_removes_its_ids_from_the_client() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let mut client = RegisteredClient::new(&fixture);
            let parser = fixture
                .borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));

            let emulator = fixture
                .borrow()
                .ui()
                .emulator();
            emulator
                .with_input_parser(parser.owner(), |parser| client.link_palette_request(parser, 1))
                .unwrap();
            assert_eq!(client.request_count(), 1);

            fixture
                .borrow()
                .with_input(None, |input| parser.release(input));
            assert_eq!(registered_parser_count(fixture.borrow()), 0);
            assert_eq!(client.request_count(), 0);
            client.free();
        }

        #[test]
        fn client_teardown_removes_its_requests_from_the_parser_owner() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let mut client = RegisteredClient::new(&fixture);
            let parser = server.with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));

            let emulator = server
                .ui()
                .emulator();
            emulator
                .with_input_parser(parser.owner(), |parser| client.link_palette_request(parser, 1))
                .unwrap();
            server.with_input(None, |input| input_cancel_requests(input, client.key));

            assert_eq!(client.request_count(), 0);
            assert!(
                emulator
                    .with_input_parser(parser.owner(), |parser| reply_queue_is_empty(parser))
                    .unwrap()
            );
            server.with_input(None, |input| parser.release(input));
            assert_eq!(registered_parser_count(server), 0);
            let key = client.key;
            client.free();
            assert_eq!(
                server.with_input(None, |input| input
                    .presentation()
                    .first_input_request(key)),
                None
            );
        }

        /// Given earlier and queued queries, when a later palette reply arrives, then replies keep parser order.
        #[test]
        fn client_reply_discards_earlier_queries_then_releases_queued_replies_in_parser_order() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let options = S::ScreenOptions::install();
            let fixture = options.fixture();
            let server = fixture.borrow();
            let context = S::reply_parser(server, InputOwner::default());
            let mut client = RegisteredClient::new(fixture);
            let owner = context.owner();
            let ui = server.ui();
            ui.emulator()
                .with_input_parser(owner, |parser| {
                    client.link_palette_request(parser, 1);
                    client.link_palette_request(parser, 3);
                    server.with_input(None, |input| queue_reply(input, parser, b"queued"));
                });

            // When
            assert_eq!(
                server.with_input(None, |input| input_request_reply(
                    input,
                    client.key,
                    InputReply::Palette {
                        index: 3,
                        colour: Colour::Rgb(0x0a, 0xb0, 0xff),
                    },
                )),
                None
            );

            // Then
            assert_eq!(
                ui.emulator()
                    .with_input_parser(owner, crate::emulator::test_support::input::ReplyCapture::take_replies)
                    .unwrap(),
                b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\queued",
                "queued replies overtook the palette reply"
            );
            assert_eq!(client.request_count(), 0);
            assert!(
                ui.emulator()
                    .with_input_parser(owner, |parser| reply_queue_is_empty(parser))
                    .unwrap()
            );
            server.with_input(None, |input| context.release(input));
            client.free();
        }
    }

    #[test]
    fn reported_colours_require_a_control_client_and_reads_release_ui_borrows() {
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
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
        let key = PaneKey::from_parts(1, 1).unwrap();
        let presentation = PanePresentation::new(fixture.borrow());
        assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
        assert_eq!(presentation.control_colour(key, ColourComponent::Background), None);
        assert!(!presentation.replace_last_theme(key, ClientTheme::THEME_UNKNOWN));
        assert!(presentation.replace_last_theme(key, ClientTheme::THEME_LIGHT));
    }

    mod theme {
        use super::*;
        use crate::runtime::NativeEndpoint;

        /// Given a pending theme change, when the theme is unchanged, then only a later change commits it.
        #[test]
        fn unchanged_theme_preserves_pending_change_and_changed_theme_commits_it() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let key = fixture.pane();
            let (endpoint, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            server
                .ui()
                .with_pane_ui_mut(key, |ui| ui.set_last_theme(ClientTheme::THEME_LIGHT));
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                processes
                    .get_mut(key)
                    .unwrap()
                    .io_mut()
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
            assert_eq!(
                server
                    .ui()
                    .with_pane_ui(key, U::pane_ui::last_theme),
                Some(ClientTheme::THEME_DARK)
            );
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
            let key = U::pane(server.ui(), Size::default());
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
            let key = U::pane(server.ui(), Size::default());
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
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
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
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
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
