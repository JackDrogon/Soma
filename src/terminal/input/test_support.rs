pub(crate) use fixtures::{PaneFixture, ReplyFixture};

#[cfg(test)]
mod fixtures {
    use crate::app::core::CoreState;
    use crate::app::server::tests::message::MessageLog;
    use crate::config::options::OptionDef;
    use crate::terminal::screen::Screen;

    use super::super::{InputOwner, InputParser, input_parse_screen};

    pub(crate) mod pane_fixture {
        use super::*;
        use crate::app::server_client::Client;
        use crate::config::options::{OPTIONS_TABLE, OptionScope};
        use crate::mux::model::{ClientKey, PaneKey};
        use crate::mux::session::SessionInit;
        use crate::terminal::screen_write::test_support::ScreenOptions;
        use crate::terminal::tty_term::{TermCaps, tty_term_apply};

        /// A real pane, layout and attached clients with deterministic terminal capabilities.
        pub(crate) struct PaneFixture {
            options: ScreenOptions,
            pane: PaneKey,
            clients: Vec<ClientKey>,
        }

        impl PaneFixture {
            pub(crate) fn new(client_count: usize) -> Self {
                let options = ScreenOptions::install();
                let core = options.core();
                for definition in OPTIONS_TABLE {
                    // Command defaults parse aliases and would re-enter the borrowed option store.
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(OptionScope::SERVER)
                    {
                        core.global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        core.global_session_options()
                    } else {
                        core.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(core, definition);
                }
                core.global_session_options()
                    .borrow_mut()
                    .set_number(b"status", 0);
                let window = core
                    .windows()
                    .create_window(20, 5, 0, 0);
                let pane = core
                    .panes()
                    .add(window, None, 0, 0);
                crate::mux::layout::layout_init(core, window, pane);
                let session = core
                    .sessions()
                    .create(SessionInit {
                        prefix: None,
                        name: Some(b"input-fixture"),
                        cwd: None,
                        environment: Box::default(),
                        options: Box::new(crate::config::options::OptionStore::new(Some(OptionScope::SESSION))),
                        termios: None,
                    });
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                core.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .curw = Some(link);
                });
                let clients = (0..client_count)
                    .map(|_| {
                        let mut client = Box::new(Client::empty());
                        client.core_handle = Some(core.handle());
                        client
                            .tty
                            .width = 20;
                        client
                            .tty
                            .height = 5;
                        client
                            .tty
                            .offset_width = 20;
                        client
                            .tty
                            .offset_height = 5;
                        let mut term = TermCaps::unregistered_for_test();
                        for capability in [
                            b"cup=C%i%p1%d;%p2%d;".as_slice(),
                            b"el=E",
                            b"sgr0=Z",
                            b"setaf=F%p1%d;",
                            b"Sync=S%p1%d;",
                            b"smcup=A",
                            b"rmcup=a",
                        ] {
                            tty_term_apply(&mut term, capability, false);
                        }
                        client
                            .tty
                            .term = Some(term);
                        core.with_registry_mut(|registry| {
                            client.set_session(registry.session(session));
                            let key = registry
                                .try_insert_client(client)
                                .unwrap_or_else(|_| panic!("client fixture"));
                            let client = registry
                                .client_mut(key)
                                .unwrap();
                            client.model_key = Some(key);
                            client
                                .tty
                                .set_client_identity(core.handle(), key);
                            key
                        })
                    })
                    .collect();
                core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.set_event(core, None);
                    pane.flags
                        .remove(crate::mux::window::PaneFlags::REDRAW);
                    pane.parser_mut()
                        .unwrap()
                        .capture_replies();
                });
                Self {
                    options,
                    pane,
                    clients,
                }
            }

            pub(crate) fn core(&self) -> &CoreState {
                self.options
                    .core()
            }
            pub(crate) fn pane(&self) -> PaneKey {
                self.pane
            }

            pub(crate) fn parse(&self, bytes: &[u8]) {
                super::super::super::input_parse_buffer(self.core(), self.pane, bytes);
            }

            pub(crate) fn replies(&self) -> Vec<u8> {
                self.core()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(self.pane)
                            .unwrap()
                            .parser_mut()
                            .unwrap()
                            .take_replies()
                    })
            }

            pub(crate) fn tty_bytes(&self, index: usize) -> Vec<u8> {
                self.core()
                    .with_registry(|registry| {
                        registry
                            .client(self.clients[index])
                            .unwrap()
                            .tty
                            .output_bytes()
                    })
            }
        }

        impl Drop for PaneFixture {
            fn drop(&mut self) {
                let core = self
                    .options
                    .core();
                let parser = core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(self.pane)
                        .unwrap()
                        .ictx
                        .take()
                });
                drop(parser);
                core.command_state()
                    .discard_global_queue();
                for &client in &self.clients {
                    let owner = core.with_registry_mut(|registry| {
                        assert!(registry.detach_client(client));
                        assert_eq!(registry.unpin_client(client), Ok(0));
                        registry
                            .remove_client(client)
                            .unwrap()
                    });
                    drop(owner);
                }
            }
        }
    }

    pub(crate) use pane_fixture::PaneFixture;

    /// A paneless parser whose replies remain available to the test.
    pub(crate) struct ReplyFixture {
        pub(crate) context: Box<InputParser>,
        pub(crate) screen: Screen,
        /// Exclusive use of the process-wide server options every screen reads.
        _options: MessageLog,
    }

    impl ReplyFixture {
        pub(crate) fn new() -> Self {
            let options = MessageLog::new(1000, 0);
            let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
            let global_options = options
                .core()
                .global_options();
            global_options
                .borrow_mut()
                .set_default(options.core(), definition);

            let mut screen = Screen::default();
            screen.init(options.core(), 80, 24, 0);
            let context = InputParser::new_bytes(options.core(), InputOwner::default());
            Self {
                context,
                screen,
                _options: options,
            }
        }

        pub(crate) fn parse(&mut self, bytes: &[u8]) {
            self.parse_with_callback(bytes, None);
        }

        pub(crate) fn core(&self) -> &CoreState {
            self._options
                .core()
        }

        pub(crate) fn parse_with_callback(
            &mut self,
            bytes: &[u8],
            callback: Option<crate::terminal::screen_write::InitTtyContext>,
        ) {
            input_parse_screen(
                self._options
                    .core(),
                self.context
                    .as_mut(),
                &mut self.screen,
                callback,
                crate::terminal::screen_write::WriterTarget::Detached,
                bytes,
            );
        }

        /// Returns the replies so far and clears the sink for the next step.
        pub(crate) fn replies(&mut self) -> Vec<u8> {
            self.context
                .take_replies()
        }

        pub(crate) fn context(&mut self) -> &mut InputParser {
            self.context
                .as_mut()
        }

        pub(crate) fn free(self) {
            let Self {
                context,
                mut screen,
                _options,
            } = self;
            drop(context);
            screen.free();
            assert_eq!(
                _options
                    .core()
                    .input_context_count(),
                0
            );
            assert_eq!(
                _options
                    .core()
                    .deadline_count(),
                0
            );
        }
    }
}
