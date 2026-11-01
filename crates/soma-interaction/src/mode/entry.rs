use soma_command::command_borrow::CommandBorrow;
use soma_kernel::model_key::PaneKey;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_language::args::Args;
use soma_server::pane_mode::enter;
use soma_ui::mode::descriptor::{ModeInitArgs, WindowModeDescriptor};

use super::dispatch::selection::init_callback;

/// Command initializer driver for the server-owned mode entry protocol.
#[derive(Clone, Copy)]
pub struct ModeEntry<'a> {
    command: CommandBorrow<'a>,
}

impl<'a> ModeEntry<'a> {
    /// Creates a short-lived dispatch view without pinning any pane or entry.
    pub fn new(command: CommandBorrow<'a>) -> Self {
        Self {
            command,
        }
    }

    /// Selects or initializes a stack entry, ending owner-store borrows before callbacks and notifications.
    /// Returns whether the mode was entered: false when it is already current, initialization rejects it,
    /// or initialization removed its entry.
    /// Port of `window_pane_set_mode()`: requires registered target/source panes, resets
    /// a current non-stackable mode, then publishes entered before changed notifications.
    pub fn set_pane(
        &self,
        pane_key: PaneKey,
        source_pane: Option<PaneKey>,
        descriptor: &'static WindowModeDescriptor,
        item: Option<QueueItemId>,
        target: Option<&ResolvedTarget>,
        args: Option<&mut Args>,
    ) -> bool {
        let command = self.command;
        let init = init_callback(descriptor.kind());
        let kill = args
            .as_ref()
            .is_some_and(|arguments| arguments.flag_count(b'k') != 0);
        enter(
            command.server(),
            pane_key,
            source_pane,
            descriptor,
            |context, args| init(command, context, args),
            ModeInitArgs {
                item,
                target,
                arguments: args,
            },
            kill,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod modes {
        /// Exact copy/view reads share the backing and work under a shared UI borrow, even below another kind.
        #[test]
        fn copy_queries_keep_exact_backing_identity_without_dispatch() {
            use std::ptr;
            use std::rc::Rc;

            use soma_language::args::Args;
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;
            use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;
            use soma_ui::mode::copy::copy_mode_state::CopyModeState;
            use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
            use soma_ui::mode::modes::Modes;

            use crate::mode::entry::ModeEntry;
            use crate::test_fixtures::root::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let presentation = core.ui_borrow();
            let pane = fixture.pane();
            for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
                let mut arguments = Args::default();
                assert!(ModeEntry::new(core.command_borrow()).set_pane(
                    pane,
                    Some(pane),
                    descriptor,
                    None,
                    None,
                    Some(&mut arguments),
                ));
                let id = presentation
                    .with_pane_ui(pane, |ui| {
                        ui.current_mode_id()
                            .unwrap()
                    })
                    .unwrap();
                let backing = presentation
                    .with_pane_ui(pane, |ui| {
                        let backing = ui
                            .copy_mode_backing(id)
                            .unwrap();
                        let display = ui
                            .visible_mode()
                            .unwrap()
                            .with_screen(ptr::from_ref);
                        assert_ne!(Rc::as_ptr(&backing), display, "backing must not be the visible display");
                        Rc::as_ptr(&backing)
                    })
                    .unwrap();
                assert_eq!(
                    Modes::new(presentation).with_mode(id, |context| {
                        context
                            .state::<CopyModeState>()
                            .borrow()
                            .current_offset()
                    }),
                    Some((0, 0))
                );
                assert!(ModeEntry::new(core.command_borrow()).set_pane(
                    pane,
                    None,
                    &WINDOW_CLOCK_MODE,
                    None,
                    None,
                    None
                ));
                let other = presentation
                    .with_pane_ui(pane, |ui| {
                        ui.current_mode_id()
                            .unwrap()
                    })
                    .unwrap();
                presentation.with_pane_ui(pane, |ui| {
                    assert_eq!(ui.current_mode_id(), Some(other));
                    assert!(
                        ui.copy_mode_backing(other)
                            .is_none()
                    );
                    assert!(ptr::eq(
                        backing,
                        Rc::as_ptr(
                            &ui.copy_mode_backing(id)
                                .unwrap()
                        )
                    ));
                });
                pane_mode::reset_pane(core.server_borrow(), pane);
                assert!(
                    Modes::new(presentation)
                        .with_mode(other, |_| ())
                        .is_none()
                );
                pane_mode::reset_pane(core.server_borrow(), pane);
                presentation.with_pane_ui(pane, |ui| {
                    assert!(
                        ui.copy_mode_backing(id)
                            .is_none()
                    );
                });
                assert!(
                    Modes::new(presentation)
                        .with_mode(id, |_| ())
                        .is_none()
                );
            }
        }
    }

    /// Copy/view transitions publish redraw flags before their two synchronous notifications.
    #[test]
    fn copy_and_view_redraw_displayed_borders_and_all_containing_status_before_notifications() {
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_kernel::client_flags::ClientFlags;
        use soma_mux::options::option_views::OptionViews;
        use soma_runtime::runtime_startup;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{event_dispatch, pane_mode, session_links};
        use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};

        use crate::test_fixtures;
        use crate::test_fixtures::root::clients::{register_test_client_with_session, session};
        use crate::test_fixtures::{CommandFixture, mock, root};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            server
                .clients()
                .with_clients(|clients| {
                    assert_eq!(
                        clients
                            .client_keys()
                            .len(),
                        3
                    );
                    for key in clients.client_keys() {
                        let client = clients
                            .client(key)
                            .unwrap();
                        let flags = client.flags();
                        assert!(flags.contains(ClientFlags::REDRAW_STATUS));
                        assert_eq!(
                            flags.contains(ClientFlags::REDRAW_BORDERS),
                            client.name() != b"hidden-viewer"
                        );
                    }
                });
            let mux = server.mux();
            server
                .ui()
                .message_log()
                .add(OptionViews::new(mux.mux(), mux.globals()), |message| {
                    message.bytes(notification.name());
                });
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = CommandFixture::with_tables(&mock::EXECUTOR, &SINKS);
        test_fixtures::initialize_options(core.mux_borrow());
        let (window, pane, _) = root::split_window(&core, 41, 5);
        let displayed = session(&core, b"displayed");
        let link = session_links::attach(core.server_borrow(), displayed, window, 0).unwrap();
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(displayed)
                    .unwrap()
                    .set_current_key(Some(link));
            });
        for name in [b"first-viewer".as_slice(), b"second-viewer"] {
            register_test_client_with_session(&core, name, displayed);
        }
        let containing = session(&core, b"hidden-containing");
        test_fixtures::link_window(core.server_borrow(), containing, 0, b"selected-other");
        session_links::attach(core.server_borrow(), containing, window, 1).unwrap();
        register_test_client_with_session(&core, b"hidden-viewer", containing);
        for name in ["pane-mode-entered", "pane-mode-exited", "pane-mode-changed"] {
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(name.as_bytes(), SinkKind::HookEvent);
        }
        for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
            for entering in [true, false] {
                let before = core
                    .ui_borrow()
                    .message_log()
                    .newest_first()
                    .len();
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        for key in clients.client_keys() {
                            clients
                                .client_mut(key)
                                .unwrap()
                                .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                        }
                    });
                if entering {
                    let mut arguments = Args::default();
                    assert!(ModeEntry::new(core.command_borrow()).set_pane(
                        pane,
                        Some(pane),
                        descriptor,
                        None,
                        None,
                        Some(&mut arguments)
                    ));
                } else {
                    pane_mode::reset_pane(core.server_borrow(), pane);
                }
                let first = if entering {
                    "pane-mode-entered"
                } else {
                    "pane-mode-exited"
                };
                let trace = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert_eq!(trace.len(), before + 2);
                assert_eq!(trace[0].text, b"pane-mode-changed".as_slice());
                assert_eq!(trace[1].text, first.as_bytes());
            }
        }
    }

    use soma_emulator::screen::default_cursor::CursorStyle;
    use soma_emulator::screen::screen::ScreenMode;
    use soma_kernel::colour::colour::{AnsiColour, Colour};

    use crate::test_fixtures::root::PaneFixture;

    /// Creation initializes base defaults; each cursor option change updates only the visible mode screen.
    #[test]
    fn cursor_defaults_follow_creation_and_option_changes() {
        use soma_emulator::screen_output::ScreenAppearance;
        use soma_runtime::runtime_startup;
        use soma_server::option_changes::OptionChanges;
        use soma_server::pane_create;
        use soma_ui::mode::copy::mode::WINDOW_COPY_MODE;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let globals = mux.globals();
        let server = core.server_borrow();
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"cursor-style", 5);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"cursor-colour", b"red", false);
        let window = mux.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let key = pane_create::add_pane(server, window, Some(fixture.pane()), 0, Default::default());
        mux.screens()
            .with_pane(key, |screens| {
                let appearance = ScreenAppearance::from(screens.base());
                assert_eq!(appearance.default_cursor_style, CursorStyle::Bar);
                assert_eq!(
                    screens
                        .base()
                        .default_cursor_colour(),
                    Colour::Basic(AnsiColour::Red)
                );
                assert!(
                    appearance
                        .default_mode
                        .contains(ScreenMode::CURSOR_BLINKING)
                );
            })
            .unwrap();
        let mut arguments = Args::default();
        assert!(ModeEntry::new(core.command_borrow()).set_pane(
            key,
            Some(key),
            &WINDOW_COPY_MODE,
            None,
            None,
            Some(&mut arguments),
        ));
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"cursor-style", 3);
        OptionChanges::new(server).push(b"cursor-style");
        server
            .visible_screens()
            .read(key, |screen| {
                assert_eq!(ScreenAppearance::from(screen).default_cursor_style, CursorStyle::Underline)
            })
            .unwrap();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"cursor-colour", b"blue", false);
        OptionChanges::new(server).push(b"cursor-colour");
        server
            .visible_screens()
            .read(key, |screen| assert_eq!(screen.default_cursor_colour(), Colour::Basic(AnsiColour::Blue)))
            .unwrap();
        mux.screens()
            .with_pane(key, |screens| {
                assert_eq!(ScreenAppearance::from(screens.base()).default_cursor_style, CursorStyle::Bar);
                assert_eq!(
                    screens
                        .base()
                        .default_cursor_colour(),
                    Colour::Basic(AnsiColour::Red)
                );
            })
            .unwrap();
    }
}
