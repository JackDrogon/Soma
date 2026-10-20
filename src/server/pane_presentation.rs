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
    use crate::app::core::test_support::test_core;
    use crate::client::test_support::register_test_client;
    use crate::emulator::test_support::input::PaneFixture;
    use crate::kernel::geometry::Size;
    use crate::kernel::slots::GenerationalKey;
    use crate::mux::window::test_support;

    #[test]
    fn reported_colours_require_a_control_client_and_reads_release_ui_borrows() {
        let core = test_core();
        let key = PaneKey::from_parts(1, 1).unwrap();
        let ui = core.ui_borrow();
        ui.panes()
            .register(key);
        let presentation = PanePresentation::new(core.server_borrow());
        let client = register_test_client(&core, b"pane-ui-colours");
        core.client_borrow()
            .with_clients_mut(|_| {
                assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
            });
        ui.with_pane_ui_mut(key, |ui| ui.set_control_colours(Some(Colour::Terminal), Some(Colour::Default)));
        assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
        core.client_borrow()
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
        let core = test_core();
        let key = PaneKey::from_parts(1, 1).unwrap();
        let presentation = PanePresentation::new(core.server_borrow());
        assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
        assert_eq!(presentation.control_colour(key, ColourComponent::Background), None);
        assert!(!presentation.replace_last_theme(key, ClientTheme::THEME_UNKNOWN));
        assert!(presentation.replace_last_theme(key, ClientTheme::THEME_LIGHT));
    }

    mod theme {
        use super::*;

        /// Given stored control colours and no client, when queried, then both colours are unavailable.
        #[test]
        fn control_colour_requires_an_active_control_client() {
            let core = test_core();
            let key = test_support::pane(&core, Size::default());
            core.ui_borrow()
                .with_pane_ui_mut(key, |ui| {
                    ui.set_control_colours(Some(Colour::Terminal), Some(Colour::Default))
                });
            let presentation = PanePresentation::new(core.server_borrow());
            assert_eq!(presentation.control_colour(key, ColourComponent::Foreground), None);
            assert_eq!(presentation.control_colour(key, ColourComponent::Background), None);
        }

        /// Given no reported control colour, when queried, then the client snapshot is never constructed.
        #[test]
        fn missing_control_colours_do_not_construct_client_iterators() {
            let core = test_core();
            let key = test_support::pane(&core, Size::default());
            let presentation = PanePresentation::new(core.server_borrow());
            for component in [ColourComponent::Foreground, ColourComponent::Background] {
                assert_eq!(
                    core.client_borrow()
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
                let core = fixture.core();
                let mux = core.mux_borrow();
                let key = fixture.pane();
                let presentation = PanePresentation::new(core.server_borrow());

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
                let core = fixture.core();
                let mux = core.mux_borrow();
                mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    mux.screens()
                        .insert_flags(pane.model_key(), ScreenFlags::THEMECHANGED);
                });

                // When
                PanePresentation::new(core.server_borrow()).send_theme_update(fixture.pane());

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
