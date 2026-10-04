pub(crate) use fixtures::{PaneFixture, ReplyFixture};

#[cfg(test)]
mod fixtures {
    use crate::app::core::CoreState;
    use crate::app::server::tests::message::MessageLog;
    use crate::config::options::OptionDef;
    use crate::terminal::screen::Screen;

    use super::super::{InputOwner, InputParser, InputParserHandle, input_parse_screen};

    pub(crate) mod pane_fixture {
        use super::*;
        use crate::app::server_client::test_support::register_test_client_with_flags_and_session;
        use crate::config::options::{OPTIONS_TABLE, OptionScope};
        use crate::mux::model::{ClientKey, PaneKey};
        use crate::mux::session::SessionInit;
        use crate::terminal::screen_write::test_support::ScreenOptions;
        use crate::terminal::tty_term::TermCaps;
        use std::fs::{File, OpenOptions};
        use std::io::{Read, Seek, SeekFrom, Write};

        /// A real pane, layout and attached clients with deterministic terminal capabilities.
        pub(crate) struct PaneFixture {
            options: ScreenOptions,
            pane: PaneKey,
            clients: Vec<ClientKey>,
            output: Vec<File>,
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
                    .add(window, None, 0, Default::default());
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
                        .set_current_key(Some(link));
                });
                let clients: Vec<_> = (0..client_count)
                    .map(|_| {
                        let key = register_test_client_with_flags_and_session(
                            core,
                            b"input-fixture",
                            crate::app::server_client::ClientFlags::TERMINAL,
                            Some(session),
                        );
                        let mut term = Box::new(TermCaps::new(None, b"test", None));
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
                        core.with_registry_mut(|registry| {
                            let client = registry
                                .client_mut(key)
                                .unwrap();
                            let tty = client.tty_mut();
                            tty.set_size(
                                crate::geometry::Size {
                                    width: 20,
                                    height: 5,
                                },
                                tty.cell_pixels(),
                            );
                            tty.install_term(term);
                        });
                        // The viewport covers the whole terminal; the redraw it requests has already run.
                        crate::terminal::tty::TtyViewport::update_client(core, key);
                        core.with_registry_mut(|registry| {
                            registry
                                .client_mut(key)
                                .unwrap()
                                .apply_flags(
                                    crate::app::server_client::ClientFlags::empty(),
                                    crate::app::server_client::ClientFlags::ALL_REDRAW,
                                );
                        });
                        key
                    })
                    .collect();
                let parser = InputParserHandle::new_bytes(core, InputOwner::Pane(pane));
                core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.install_input_parser(parser);
                    pane.remove_flags(crate::mux::window::PaneFlags::REDRAW);
                });
                let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
                std::fs::create_dir_all(&directory).expect("TTY fixture output directory");
                let output = (0..client_count)
                    .map(|index| {
                        let path = directory.join(format!("pane-tty-{}-{index}.log", std::process::id()));
                        let mut options = OpenOptions::new();
                        options
                            .create_new(true)
                            .read(true)
                            .write(true);
                        let file = options
                            .open(&path)
                            .expect("TTY fixture output file");
                        std::fs::remove_file(path).expect("unlink owned TTY fixture output");
                        file
                    })
                    .collect();
                Self {
                    options,
                    pane,
                    clients,
                    output,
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
                let core = self.core();
                let owner = core.with_registry(|registry| {
                    registry
                        .pane(self.pane)
                        .unwrap()
                        .input_parser_owner()
                        .unwrap()
                });
                core.with_input_parser(owner, InputParser::take_replies)
                    .unwrap()
            }

            pub(crate) fn tty_bytes(&self, index: usize) -> Vec<u8> {
                let written = crate::terminal::tty::test_support::tty_bytes(self.core(), self.clients[index]);
                // Preserve the fixture's cumulative transcript even though the real transport drains its queue.
                let mut output = &self.output[index];
                output
                    .seek(SeekFrom::End(0))
                    .expect("append TTY transcript");
                output
                    .write_all(&written)
                    .expect("record written TTY bytes");
                output
                    .rewind()
                    .expect("rewind TTY transcript");
                let mut bytes = Vec::new();
                output
                    .read_to_end(&mut bytes)
                    .expect("read TTY transcript");
                bytes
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
                        .take_input_parser()
                });
                drop(parser);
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
        pub(crate) context: InputParserHandle,
        pub(crate) screen: Screen,
        /// Exclusive use of the process-wide server options every screen reads.
        _options: MessageLog,
    }

    impl ReplyFixture {
        pub(crate) fn new() -> Self {
            let options = MessageLog::new(1000);
            let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
            let global_options = options
                .core()
                .global_options();
            global_options
                .borrow_mut()
                .set_default(options.core(), definition);

            let mut screen = Screen::default();
            screen.init(options.core(), 80, 24, 0);
            let context = InputParserHandle::new_bytes(options.core(), InputOwner::default());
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
            let core = self
                ._options
                .core();
            core.with_input_parser(
                self.context
                    .owner(),
                |parser| {
                    input_parse_screen(
                        core,
                        parser,
                        &mut self.screen,
                        callback,
                        crate::terminal::screen_write::WriterTarget::Detached,
                        bytes,
                    );
                },
            )
            .unwrap();
        }

        /// Returns the replies so far and clears the sink for the next step.
        pub(crate) fn replies(&mut self) -> Vec<u8> {
            self._options
                .core()
                .with_input_parser(
                    self.context
                        .owner(),
                    InputParser::take_replies,
                )
                .unwrap()
        }

        pub(crate) fn with_parser<R>(&self, access: impl FnOnce(&CoreState, &mut InputParser) -> R) -> R {
            let core = self.core();
            core.with_input_parser(
                self.context
                    .owner(),
                |parser| access(core, parser),
            )
            .unwrap()
        }

        pub(crate) fn free(self) {
            let Self {
                context,
                mut screen,
                _options,
            } = self;
            drop(context);
            screen.free();
        }
    }
}
