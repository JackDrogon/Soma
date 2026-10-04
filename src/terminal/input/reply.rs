use super::*;

/// A typed answer from a client's terminal, borrowing clipboard bytes only for dispatch.
pub(crate) enum InputReply<'a> {
    Palette {
        index: i32,
        colour: Colour,
    },
    Clipboard {
        bytes: &'a [u8],
        selection: u8,
    },
}

/// Reply effects and terminal queries over one parser's ordered queue.
pub(in crate::terminal::input) struct ReplyDispatch<'a> {
    core: &'a CoreState,
    parser: &'a mut InputParser,
}

impl<'a> ReplyDispatch<'a> {
    pub(in crate::terminal::input) fn new(core: &'a CoreState, parser: &'a mut InputParser) -> Self {
        Self {
            core,
            parser,
        }
    }

    pub(in crate::terminal::input) fn write_reply(&mut self, data: &[u8]) {
        if self
            .parser
            .queue
            .capture_reply(data)
        {
            return;
        }
        if let Some(key) = self
            .parser
            .pane_key()
        {
            // Pane::write only enqueues endpoint bytes; it cannot re-enter the registry.
            self.core
                .with_registry_mut(|registry| {
                    if let Some(pane) = registry.pane_mut(key) {
                        pane.write(data);
                    }
                });
        }
    }

    pub(in crate::terminal::input) fn send_reply(&mut self, reply: &[u8]) {
        // C printed the reply with `%.*s`, which stops at a NUL.
        crate::log_debug!("input_send_reply: {}", LogBytes(c_string_bytes(reply)));
        self.write_reply(reply);
    }

    /// Sends the reply a queued request was holding, once the requests ahead of it
    /// are done. Taking it keeps the request's own teardown from sending it twice.
    pub(in crate::terminal::input) fn send_queued_reply(&mut self, request: &mut InputRequest) {
        if let Some(reply) = request
            .reply
            .take()
        {
            self.send_reply(reply.as_bytes());
        }
    }

    /// Answers the terminal with one complete escape sequence.
    ///
    /// The reply exists in full before anything can happen to it. With `add` it waits behind
    /// the requests already outstanding instead of overtaking their answers.
    pub(in crate::terminal::input) fn reply(&mut self, add: bool, build: impl FnOnce(&mut ByteWriter)) {
        let reply = build_c_string(build);
        if add
            && !self
                .parser
                .queue
                .is_empty()
        {
            let request_id = self.make_request(InputRequestKind::INPUT_REQUEST_QUEUE);
            self.parser
                .request_mut(request_id)
                .reply = Some(reply);
        } else {
            self.send_reply(reply.as_bytes());
        }
    }

    /// Drops requests the outer terminal has not answered in time, sending the
    /// replies queued behind them, and checks again while any are left.
    pub(in crate::terminal::input) fn request_timer_expired(&mut self) {
        let expired_before = get_timer() - INPUT_REQUEST_TIMEOUT;
        let mut index = 0;
        while index
            < self
                .parser
                .queue
                .len()
        {
            let (sequence, expired, queued) = self
                .parser
                .queue
                .expiry(index, expired_before);
            if !expired {
                index += 1;
                continue;
            }
            let id = self
                .parser
                .request_id(sequence);
            let mut request = self
                .parser
                .remove_request(self.core, id);
            if queued {
                self.send_queued_reply(&mut request);
            }
        }
        if !self
            .parser
            .queue
            .is_empty()
        {
            self.start_request_timer();
        }
    }

    pub(in crate::terminal::input) fn start_request_timer(&self) {
        self.parser
            .arm_deadline(self.core, DeadlineKind::InputRequest, Instant::now() + Duration::from_millis(100));
    }

    /// Queues a request of `request_type` on the parser, starting the timer for
    /// the first one.
    pub(in crate::terminal::input) fn make_request(&mut self, request_type: InputRequestKind) -> InputRequestId {
        let was_empty = self
            .parser
            .queue
            .is_empty();
        let sequence = self
            .parser
            .queue
            .push(request_type);
        let id = self
            .parser
            .request_id(sequence);
        if was_empty {
            self.start_request_timer();
        }
        id
    }

    /// Asks the outer terminal of the most recently active client showing the
    /// pane (palette entry `index`, or the clipboard). A parser without a pane,
    /// or a pane no started client shows, asks nothing.
    pub(in crate::terminal::input) fn add_request(&mut self, request_type: InputRequestKind, index: i32) {
        let Some(pane) = self
            .parser
            .pane_key()
        else {
            return;
        };
        let chosen = self
            .core
            .with_registry_mut(|registry| {
                let window = registry
                    .pane(pane)?
                    .window_key()?;
                let clients = registry.client_keys();
                let mut chosen = None;
                for key in clients {
                    let client = registry
                        .client(key)
                        .expect("request client is registered");
                    let Some(session) = client.session_key() else {
                        continue;
                    };
                    if client
                        .flags()
                        .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
                        || !client
                            .tty()
                            .flags()
                            .contains(TtyFlags::STARTED)
                        || !registry
                            .session_records()
                            .has_window(session, window)
                    {
                        continue;
                    }
                    let activity = client.activity_time();
                    let time = activity;
                    // Strict comparison preserves the first client on an activity-time tie.
                    if chosen.is_none_or(|(_, previous)| time > previous) {
                        chosen = Some((key, time));
                    }
                }
                let (key, _) = chosen?;
                Some(key)
            });
        let Some(client) = chosen else {
            return;
        };

        let request_id = self.make_request(request_type);
        let end = self
            .parser
            .input_end;
        let request = self
            .parser
            .request_mut(request_id);
        request.client = Some(client);
        request.index = index;
        request.end = end;
        self.core
            .with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .expect("chosen client is registered")
                    .input_requests_mut()
                    .push_back(request_id);
            });

        let core = self.core;
        match request_type {
            InputRequestKind::INPUT_REQUEST_PALETTE => {
                let query = format!("\x1B]4;{index};?\x1B\\");
                dispatch_client_tty_output(core, client, TtyOutputCommand::Bytes(query.as_bytes()));
            }
            InputRequestKind::INPUT_REQUEST_CLIPBOARD => {
                dispatch_client_tty_output(
                    core,
                    client,
                    TtyOutputCommand::CodeStrings(TtyCode::TTYC_MS, b"", b"?"),
                );
            }
            _ => {}
        }
    }

    /// Reports the pane's theme (CSI ? 996 n) and clears its pending change.
    pub(in crate::terminal::input) fn report_current_theme(&mut self, writer: &mut ScreenWriter<'_>) {
        let Some(key) = self
            .parser
            .pane_key()
        else {
            return;
        };
        let core = writer.core();
        let theme = writer.released(|| {
            core.panes()
                .theme(Some(key))
        });
        let pane_id = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("theme pane is registered");
            pane.set_last_theme(theme);
            pane.remove_flags(PaneFlags::THEMECHANGED);
            pane.id()
                .get()
        });
        match theme {
            ClientTheme::THEME_DARK => {
                crate::log_debug!("input_report_current_theme: %{pane_id} dark theme");
                self.reply(false, |reply| reply.bytes(b"\x1B[?997;1n"));
            }
            ClientTheme::THEME_LIGHT => {
                crate::log_debug!("input_report_current_theme: %{pane_id} light theme");
                self.reply(false, |reply| reply.bytes(b"\x1B[?997;2n"));
            }
            ClientTheme::THEME_UNKNOWN => {
                crate::log_debug!("input_report_current_theme: %{pane_id} unknown theme");
            }
            _ => {}
        }
    }
}

/// The outer terminal of `client` answered a palette or clipboard request.
///
/// Requests of `client` that came before the answered one were not going to be
/// answered and are dropped. Its parser then sends the replies queued before
/// the answer, the answer itself, and those queued behind it up to the next
/// outstanding request.
pub(crate) fn input_request_reply(core: &CoreState, client: ClientKey, reply: InputReply<'_>) {
    // Step 1: find the request answered among the client's.
    let found = loop {
        let Some(id) = core.with_registry(|registry| {
            registry
                .client(client)?
                .input_requests()
                .front()
                .copied()
        }) else {
            return;
        };
        let answered = core
            .with_input_parser(id.owner, |parser| {
                let request = parser.request(id);
                let answered = match &reply {
                    InputReply::Palette {
                        index,
                        ..
                    } => {
                        request.request_type == InputRequestKind::INPUT_REQUEST_PALETTE
                            && *index == request.index
                    }
                    InputReply::Clipboard {
                        ..
                    } => request.request_type == InputRequestKind::INPUT_REQUEST_CLIPBOARD,
                };
                if !answered {
                    parser.remove_request(core, id);
                }
                answered
            })
            .expect("input request parser missing");
        if answered {
            break id;
        }
    };

    // Step 2: drain the parser's queue in order through the answer.
    core.with_input_parser(found.owner, |parser| {
        let mut complete = false;
        while let Some(id) = parser.first_request_id() {
            let queued = parser
                .request(id)
                .is_queued();
            if complete && !queued {
                break;
            }
            let mut request = parser.remove_request(core, id);
            if queued {
                ReplyDispatch::new(core, parser).send_queued_reply(&mut request);
            } else if id == found {
                match reply {
                    InputReply::Palette {
                        index,
                        colour,
                    } => {
                        ColourRequests::new(parser).osc_colour_reply(
                            core,
                            false,
                            4,
                            index,
                            i32::from(colour),
                            request.end,
                        );
                    }
                    InputReply::Clipboard {
                        bytes,
                        selection,
                    } => {
                        ClipboardRequests::new(core, parser).request_clipboard_reply(&request, bytes, selection);
                    }
                }
                complete = true;
            }
        }
    })
    .expect("input request parser missing");
}

/// Drops the requests waiting for answers from `client`'s terminal.
pub(crate) fn input_cancel_requests(core: &CoreState, client: ClientKey) {
    while let Some(id) = core.with_registry(|registry| {
        registry
            .client(client)?
            .input_requests()
            .front()
            .copied()
    }) {
        core.with_input_parser(id.owner, |parser| parser.remove_request(core, id))
            .expect("input request parser missing");
    }
}

#[cfg(test)]
mod tests {
    mod input_request_lifetimes {
        use super::super::ReplyDispatch;
        use std::ptr;

        use crate::app::core::CoreState;
        use crate::app::server_client::test_support::register_test_client;
        use crate::mux::model::ClientKey;
        use crate::terminal::colour::Colour;
        use crate::terminal::input::test_support::ReplyFixture;

        use super::super::{
            InputOwner, InputParser, InputParserHandle, InputReply, InputRequestId, InputRequestKind,
            input_cancel_requests, input_request_reply,
        };

        struct RegisteredClient<'a> {
            core: &'a CoreState,
            key: ClientKey,
        }

        impl<'a> RegisteredClient<'a> {
            fn new(core: &'a CoreState) -> Self {
                let key = register_test_client(core, b"input-requests");
                Self {
                    core,
                    key,
                }
            }

            fn request_count(&self) -> usize {
                self.core
                    .with_registry(|registry| {
                        registry
                            .client(self.key)
                            .expect("registered test client")
                            .input_requests()
                            .len()
                    })
            }

            fn link_palette_request(&mut self, parser: &mut InputParser, index: i32) -> InputRequestId {
                let id =
                    ReplyDispatch::new(self.core, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE);
                let request = parser.request_mut(id);
                request.client = Some(self.key);
                request.index = index;
                self.core
                    .with_registry_mut(|registry| {
                        registry
                            .client_mut(self.key)
                            .expect("registered test client")
                            .input_requests_mut()
                            .push_back(id);
                    });
                id
            }

            fn free(self) {
                assert_eq!(self.request_count(), 0);
                let address = self
                    .core
                    .with_registry(|registry| {
                        ptr::from_ref(
                            registry
                                .client(self.key)
                                .expect("registered test client"),
                        )
                        .addr()
                    });
                assert!(
                    self.core
                        .with_registry_mut(|registry| registry.detach_client(self.key))
                );
                assert_eq!(
                    self.core
                        .with_registry_mut(|registry| registry.unpin_client(self.key)),
                    Ok(0)
                );
                let owner = self
                    .core
                    .with_registry_mut(|registry| registry.remove_client(self.key))
                    .expect("test client registration missing");
                assert_eq!(ptr::from_ref(owner.as_ref()).addr(), address);
                drop(owner);
            }
        }

        #[test]
        fn parser_teardown_removes_its_ids_from_the_client() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let mut client = RegisteredClient::new(&core);
            let parser = InputParserHandle::new(&core, InputOwner::default());

            core.with_input_parser(parser.owner(), |parser| client.link_palette_request(parser, 1))
                .unwrap();
            assert_eq!(client.request_count(), 1);

            drop(parser);
            assert_eq!(client.request_count(), 0);
            client.free();
        }

        #[test]
        fn client_teardown_removes_its_requests_from_the_parser_owner() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let mut client = RegisteredClient::new(&core);
            let parser = InputParserHandle::new(&core, InputOwner::default());

            core.with_input_parser(parser.owner(), |parser| client.link_palette_request(parser, 1))
                .unwrap();
            input_cancel_requests(&core, client.key);

            assert_eq!(client.request_count(), 0);
            assert!(
                core.with_input_parser(parser.owner(), |parser| parser
                    .queue
                    .is_empty())
                    .unwrap()
            );
            drop(parser);
            client.free();
        }

        /// Given a registered parser, when accessed recursively, then its second mutable access is rejected.
        #[test]
        #[should_panic(expected = "input parser already borrowed")]
        fn nested_parser_access_panics() {
            // Given
            let fixture = ReplyFixture::new();
            let core = fixture.core();
            let owner = fixture
                .context
                .owner();

            // When / Then
            core.with_input_parser(owner, |_| {
                core.with_input_parser(owner, |_| ());
            });
        }

        /// Given earlier and queued queries, when a later palette reply arrives, then replies keep parser order.
        #[test]
        fn client_reply_discards_earlier_queries_then_releases_queued_replies_in_parser_order() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let fixture = ReplyFixture::new();
            let core = fixture.core();
            let mut client = RegisteredClient::new(core);
            let owner = fixture
                .context
                .owner();
            core.with_input_parser(owner, |parser| {
                client.link_palette_request(parser, 1);
                client.link_palette_request(parser, 3);
                ReplyDispatch::new(core, parser).reply(true, |reply| reply.bytes(b"queued"));
            });

            // When
            input_request_reply(
                core,
                client.key,
                InputReply::Palette {
                    index: 3,
                    colour: Colour::Rgb(0x0a, 0xb0, 0xff),
                },
            );

            // Then
            assert_eq!(
                core.with_input_parser(owner, InputParser::take_replies)
                    .unwrap(),
                b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\queued",
                "queued replies overtook the palette reply"
            );
            assert_eq!(client.request_count(), 0);
            assert!(
                core.with_input_parser(owner, |parser| parser
                    .queue
                    .is_empty())
                    .unwrap()
            );
            client.free();
        }
    }
    mod reply {
        //! What the parser answers with, and when it is allowed to say it.
        //!
        //! A reply used to be a `char *` from `xvasprintf` that `input_reply` either
        //! wrote to the pane or parked on a queued request until the requests ahead of
        //! it were answered. The native builder has to keep both halves of that: the
        //! exact bytes of every fixed escape sequence, and the order and ownership of a
        //! deferred one.
        //!
        //! The cases drive a real parser whose replies are captured instead of written
        //! to a pane, which is the same context popups already parse in.

        use std::time::Duration;

        use super::super::{ColourRequests, INPUT_REQUEST_TIMEOUT, ReplyDispatch};
        use crate::terminal::input::test_support::ReplyFixture;

        use crate::terminal::screen::ScreenMode;

        use super::super::{Colour, InputRequestKind, InputTerminator, getversion};

        #[test]
        fn repeat_after_narrowing_in_the_alternate_screen_writes_nothing() {
            // A pane narrowed while in the alternate screen keeps its old cursor
            // column (no reflow, no clamp). C's `int` remainder for REP is then
            // negative, so nothing is repeated; this used to overflow in debug.
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"a\x1B[?1049h\x1B[1;71H");
            fixture
                .screen
                .resize(1, 24, false);
            assert_eq!(
                (
                    fixture
                        .screen
                        .cursor_x(),
                    fixture
                        .screen
                        .grid()
                        .width()
                ),
                (70, 1)
            );
            fixture.parse(b"\x1B[5b");
            assert_eq!(
                fixture
                    .screen
                    .cursor_x(),
                70
            );
            assert_eq!(
                fixture
                    .screen
                    .grid()
                    .width(),
                1
            );
            fixture.free();
        }

        #[test]
        fn every_immediate_reply_keeps_its_fixed_escape_sequence() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();

            let mut version = b"\x1BP>|tmux ".to_vec();
            version.extend_from_slice(getversion());
            version.extend_from_slice(b"\x1B\\");

            for (request, expected) in [
                // Primary and secondary device attributes: fixed literals.
                (&b"\x1B[c"[..], &b"\x1B[?1;2c"[..]),
                (&b"\x1B[>c"[..], &b"\x1B[>84;0;0c"[..]),
                // Device status: literal, then the one-based cursor position.
                (&b"\x1B[5n"[..], &b"\x1B[0n"[..]),
                (&b"\x1B[6n"[..], &b"\x1B[1;1R"[..]),
                // DECRQM for insert mode, which this screen does not have set.
                (&b"\x1B[4$p"[..], &b"\x1B[4;2$y"[..]),
                // Window operations report the screen in cells.
                (&b"\x1B[18t"[..], &b"\x1B[8;24;80t"[..]),
                (&b"\x1B[19t"[..], &b"\x1B[9;24;80t"[..]),
                // XTVERSION embeds a C string.
                (&b"\x1B[>q"[..], &version[..]),
                // DECRQSS: too short to be a cursor style request, then one that is,
                // for the cursor style set just before it.
                (&b"\x1BP$qm\x1B\\"[..], &b"\x1BP0$r\x1B\\"[..]),
                (&b"\x1B[2 q\x1BP$q q\x1B\\"[..], &b"\x1BP1$r q2 q\x1B\\"[..]),
            ] {
                fixture.parse(request);
                assert_eq!(fixture.replies(), expected.to_vec(), "unexpected reply to {request:?}",);
            }

            fixture.free();
        }

        /// The OSC colour replies are the only ones with a repeated hexadecimal
        /// conversion and an optional palette index, and they are reached from a client
        /// answer rather than from the byte stream.
        #[test]
        fn osc_colour_replies_keep_their_hex_and_terminator() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            let colour = i32::from(Colour::Rgb(0x0a, 0xb0, 0xff));

            fixture.with_parser(|core, parser| {
                ColourRequests::new(parser).osc_colour_reply(
                    core,
                    false,
                    4,
                    3,
                    colour,
                    InputTerminator::INPUT_END_ST,
                );
            });
            assert_eq!(fixture.replies(), b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\".to_vec(),);

            fixture.with_parser(|core, parser| {
                ColourRequests::new(parser).osc_colour_reply(
                    core,
                    false,
                    11,
                    -1,
                    colour,
                    InputTerminator::INPUT_END_BEL,
                );
            });
            assert_eq!(fixture.replies(), b"\x1B]11;rgb:0a0a/b0b0/ffff\x07".to_vec(),);

            fixture.free();
        }

        /// DECSET and DECRST move the screen's mode bits, a new mouse mode
        /// replaces the old one, and DECRQM reports what is set.
        #[test]
        fn private_modes_set_reset_and_report_the_screen_mode_bits() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            let initial = ScreenMode::CURSOR | ScreenMode::WRAP;
            assert_eq!(
                fixture
                    .screen
                    .mode(),
                initial
            );

            fixture.parse(b"\x1B[?1000h");
            assert_eq!(
                fixture
                    .screen
                    .mode(),
                initial | ScreenMode::MOUSE_STANDARD
            );
            fixture.parse(b"\x1B[?1002h\x1B[?1006h\x1B[?2004h\x1B[?1h");
            assert_eq!(
                fixture
                    .screen
                    .mode(),
                initial
                    | ScreenMode::MOUSE_BUTTON
                    | ScreenMode::MOUSE_SGR
                    | ScreenMode::BRACKET_PASTE
                    | ScreenMode::CURSOR_KEYS,
            );
            fixture.parse(b"\x1B[?2004$p\x1B[?1000$p");
            assert_eq!(fixture.replies(), b"\x1B[?2004;1$y\x1B[?1000;2$y".to_vec(),);

            // Resetting any mouse mode clears all three tracking modes.
            fixture.parse(b"\x1B[?1000l\x1B[?2004l\x1B[?1l\x1B[?25l");
            assert_eq!(
                fixture
                    .screen
                    .mode(),
                ScreenMode::WRAP | ScreenMode::MOUSE_SGR
            );

            fixture.free();
        }

        #[test]
        fn replies_wait_behind_an_outstanding_request_and_drain_in_order() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();

            // A palette request the terminal has not answered yet. Everything replied
            // to after it has to wait, or it would overtake that answer.
            fixture.with_parser(|core, parser| {
                ReplyDispatch::new(core, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
            });
            fixture.parse(b"\x1B[c");
            fixture.parse(b"\x1B[5n");
            assert_eq!(
                fixture.with_parser(|_, parser| parser
                    .queue
                    .len()),
                3
            );
            assert!(
                fixture
                    .replies()
                    .is_empty(),
                "a reply overtook the outstanding request",
            );

            // Time out every request, which is what releases the queued replies when
            // the terminal never answers.
            std::thread::sleep(Duration::from_millis(INPUT_REQUEST_TIMEOUT + 1));
            fixture.with_parser(|core, parser| {
                ReplyDispatch::new(core, parser).request_timer_expired();
            });

            assert_eq!(
                fixture.replies(),
                b"\x1B[?1;2c\x1B[0n".to_vec(),
                "queued replies left in the wrong order",
            );
            assert!(fixture.with_parser(|_, parser| {
                parser
                    .queue
                    .is_empty()
            }));

            fixture.free();
        }

        mod captured_bytes {
            use super::*;
            use crate::app::paste::paste_get_top;
            use crate::terminal::input::parser::ClipboardRequests;

            /// Given a C-string reply builder, when sent immediately, then bytes stop only at the first NUL.
            #[test]
            fn immediate_built_replies_preserve_non_utf8_and_stop_at_nul() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                let cases: [(&[u8], &[u8]); 3] =
                    [(b"", b""), (b"\xff\x1b\\", b"\xff\x1b\\"), (b"a\xff\0tail", b"a\xff")];

                for (bytes, expected) in cases {
                    // When
                    fixture.with_parser(|core, parser| {
                        ReplyDispatch::new(core, parser).reply(false, |reply| reply.bytes(bytes))
                    });

                    // Then
                    assert_eq!(fixture.replies(), expected, "built reply changed {bytes:?}");
                }
                fixture.free();
            }

            /// Given a pending query, when binary C-string replies queue, then timeout drains them once in order.
            #[test]
            fn queued_built_replies_keep_c_string_bytes_and_drain_once() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                fixture.with_parser(|core, parser| {
                    ReplyDispatch::new(core, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                });
                for bytes in [b"\xff\0tail".as_slice(), b"", b"\x1b[0n"] {
                    fixture.with_parser(|core, parser| {
                        ReplyDispatch::new(core, parser).reply(true, |reply| reply.bytes(bytes))
                    });
                }
                assert!(
                    fixture
                        .replies()
                        .is_empty(),
                    "queued reply overtook its query"
                );

                // When
                std::thread::sleep(Duration::from_millis(INPUT_REQUEST_TIMEOUT + 1));
                fixture.with_parser(|core, parser| {
                    ReplyDispatch::new(core, parser).request_timer_expired();
                });

                // Then
                assert_eq!(fixture.replies(), b"\xff\x1b[0n", "queued reply bytes or order changed");
                assert!(
                    fixture.with_parser(|_, parser| parser
                        .queue
                        .is_empty()),
                    "queued reply retained its owner"
                );
                fixture.with_parser(|core, parser| ReplyDispatch::new(core, parser).request_timer_expired());
                assert!(
                    fixture
                        .replies()
                        .is_empty(),
                    "queued reply was sent twice"
                );
                fixture.free();
            }

            /// Given a captured reply sink, when arbitrary fragments arrive, then NUL and non-UTF-8 bytes survive.
            #[test]
            fn fragments_keep_their_exact_bytes_and_order() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();

                // When
                fixture.with_parser(|core, parser| {
                    ReplyDispatch::new(core, parser).write_reply(b"\xff\0");
                    ReplyDispatch::new(core, parser).send_reply(b"\x1b[0n");
                });

                // Then
                assert_eq!(fixture.replies(), b"\xff\0\x1b[0n", "reply fragments changed");
                assert!(
                    fixture
                        .replies()
                        .is_empty(),
                    "captured replies were not consumed"
                );
                fixture.free();
            }

            /// Given clipboard capture at both, when a raw reply arrives, then its bytes reach paste and reply intact.
            #[test]
            fn clipboard_reply_preserves_binary_data_in_both_destinations() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                {
                    let mut options = fixture
                        .core()
                        .global_options()
                        .borrow_mut();
                    for name in [b"get-clipboard".as_slice(), b"buffer-limit"] {
                        let definition = crate::config::options::OptionDef::find(name).expect("known option");
                        options.set_default(fixture.core(), definition);
                    }
                    options.set_number(b"get-clipboard", 3);
                }
                let request = fixture.with_parser(|core, parser| {
                    let id =
                        ReplyDispatch::new(core, parser).make_request(InputRequestKind::INPUT_REQUEST_CLIPBOARD);
                    parser.remove_request(core, id)
                });
                let data = b"\0\xffA";

                // When
                fixture.with_parser(|core, parser| {
                    ClipboardRequests::new(core, parser).request_clipboard_reply(&request, data, b'c')
                });

                // Then
                let buffer = paste_get_top(fixture.core()).expect("clipboard paste buffer");
                assert_eq!(buffer.data(), data, "paste changed binary clipboard data");
                assert_eq!(fixture.replies(), b"\x1b]52;c;AP9B\x1b\\", "clipboard reply changed");
                fixture.free();
            }
        }

        #[test]
        fn a_parser_that_goes_away_releases_the_replies_it_was_holding() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();

            fixture.with_parser(|core, parser| {
                ReplyDispatch::new(core, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
            });
            fixture.parse(b"\x1B[c");
            assert_eq!(
                fixture.with_parser(|_, parser| parser
                    .queue
                    .len()),
                2
            );
            assert!(
                fixture
                    .replies()
                    .is_empty()
            );

            // The queued reply is never sent, and its owner ends with the parser.
            fixture.free();
        }
    }
}
