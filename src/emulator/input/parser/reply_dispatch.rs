use super::clipboard_requests::ClipboardRequests;
use super::{InputParser, InputRequest, InputRequestId, InputRequestKind, InputTerminator};
use crate::emulator::input::INPUT_REQUEST_TIMEOUT;
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::screen_write::ScreenWriter;
use crate::kernel::colour::Colour;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::model_key::ClientKey;
use crate::kernel::theme::ClientTheme;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::get_timer;
use crate::platform::log::LogBytes;
use crate::runtime::DeadlineKind;
use tokio::time::{Duration, Instant};

/// A typed answer from a client's terminal, borrowing clipboard bytes only for dispatch.
pub enum InputReply<'a> {
    Palette {
        index: i32,
        colour: Colour,
    },
    Clipboard {
        bytes: &'a [u8],
        selection: u8,
    },
}

impl InputReply<'_> {
    /// Matches the terminal answer to a live request; clipboard selection does not identify the requester.
    fn answers(&self, request: &InputRequest) -> bool {
        match self {
            Self::Palette {
                index,
                ..
            } => request.request_type() == InputRequestKind::INPUT_REQUEST_PALETTE && *index == request.index(),
            Self::Clipboard {
                ..
            } => request.request_type() == InputRequestKind::INPUT_REQUEST_CLIPBOARD,
        }
    }
}

/// Reply effects and terminal queries over one parser's ordered queue.
pub(in crate::emulator::input) struct ReplyDispatch<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
}

impl<'a> ReplyDispatch<'a> {
    /// Borrows the role and parser for synchronous reply queue and terminal effects.
    pub(in crate::emulator::input) fn new(input: InputBorrow<'a>, parser: &'a mut InputParser) -> Self {
        Self {
            input,
            parser,
        }
    }

    /// Captures raw reply bytes when a sink is enabled; otherwise enqueues them on the live pane.
    /// No pane means no output. Enqueueing cannot re-enter the registry and performs no direct I/O.
    pub(in crate::emulator::input) fn write_reply(&mut self, data: &[u8]) {
        if self
            .parser
            .queue_mut()
            .capture_reply(data)
        {
            return;
        }
        if let Some(key) = self
            .parser
            .pane_key()
        {
            // Endpoint writes only enqueue bytes; they cannot re-enter the registry.
            self.input
                .with_pane_process_mut(key, |record| {
                    record
                        .io_mut()
                        .write(data)
                });
        }
    }

    /// Port of `input_send_reply()`: logs up to NUL, then enqueues all supplied bytes without reentry.
    pub(in crate::emulator::input) fn send_reply(&mut self, reply: &[u8]) {
        // C printed the reply with `%.*s`, which stops at a NUL.
        crate::log_debug!("input_send_reply: {}", LogBytes::new(c_string_bytes(reply)));
        self.write_reply(reply);
    }

    /// Sends the reply a queued request was holding, once the requests ahead of it
    /// are done. Taking it keeps the request's own teardown from sending it twice.
    pub(in crate::emulator::input) fn send_queued_reply(&mut self, request: &mut InputRequest) {
        if let Some(reply) = request.take_reply() {
            self.send_reply(reply.as_bytes());
        }
    }

    /// Answers the terminal with one complete escape sequence.
    ///
    /// The reply exists in full before anything can happen to it. With `add` it waits behind
    /// the requests already outstanding instead of overtaking their answers.
    pub(in crate::emulator::input) fn reply(&mut self, add: bool, build: impl FnOnce(&mut ByteWriter)) {
        let reply = build_c_string(build);
        if add
            && !self
                .parser
                .queue()
                .is_empty()
        {
            let request_id = self.make_request(InputRequestKind::INPUT_REQUEST_QUEUE);
            self.parser
                .request_mut(request_id)
                .set_reply(Some(reply));
        } else {
            self.send_reply(reply.as_bytes());
        }
    }

    /// Answers a colour query for OSC `osc` (4 with palette `index`, 10, 11 or
    /// 12) in the terminator the query used. Client answers may still carry
    /// tmux's encoded colour; decode it at this reply boundary, not inside handlers.
    pub(in crate::emulator::input) fn osc_colour_reply(
        &mut self,
        add: bool,
        osc: u32,
        index: impl Into<Option<i32>>,
        colour: impl TryInto<Colour>,
        end: InputTerminator,
    ) {
        let Some((red, green, blue)) = colour
            .try_into()
            .ok()
            .and_then(Colour::to_rgb)
        else {
            return;
        };
        self.reply(add, |reply| {
            write!(reply, "\x1B]{osc};");
            // Only OSC 4 names which palette entry it is answering about.
            if osc == 4
                && let Some(index) = index.into()
            {
                write!(reply, "{index};");
            }
            write!(reply, "rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}");
            reply.bytes(end.terminator());
        });
    }

    /// Drops requests the outer terminal has not answered in time, sending the
    /// replies queued behind them, and checks again while any are left.
    pub(in crate::emulator::input) fn request_timer_expired(&mut self) {
        let expired_before = get_timer() - INPUT_REQUEST_TIMEOUT;
        let mut index = 0;
        while index
            < self
                .parser
                .queue()
                .len()
        {
            let (sequence, expired, queued) = self
                .parser
                .queue()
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
                .remove_request(self.input, id);
            if queued {
                self.send_queued_reply(&mut request);
            }
        }
        if !self
            .parser
            .queue()
            .is_empty()
        {
            self.start_request_timer();
        }
    }

    /// Rearms the registered parser's request-expiry scan for 100 milliseconds from now.
    ///
    /// # Panics
    /// Panics if the parser has not received its deadline registration.
    pub(in crate::emulator::input) fn start_request_timer(&self) {
        self.parser
            .arm_deadline(self.input, DeadlineKind::InputRequest, Instant::now() + Duration::from_millis(100));
    }

    /// Queues a request of `request_type` on the parser, starting the timer for
    /// the first one.
    pub(in crate::emulator::input) fn make_request(&mut self, request_type: InputRequestKind) -> InputRequestId {
        let was_empty = self
            .parser
            .queue()
            .is_empty();
        let sequence = self
            .parser
            .queue_mut()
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
    pub(in crate::emulator::input) fn add_request(&mut self, request_type: InputRequestKind, index: i32) {
        let Some(pane) = self
            .parser
            .pane_key()
        else {
            return;
        };
        let chosen = self
            .input
            .presentation()
            .latest_input_client(pane);
        let Some(client) = chosen else {
            return;
        };

        let request_id = self.make_request(request_type);
        let end = self
            .parser
            .input_end();
        let request = self
            .parser
            .request_mut(request_id);
        request.set_client(Some(client));
        request.set_index(index);
        request.set_end(end);
        self.input
            .presentation()
            .link_input_request(client, request_id);

        let queries = self
            .input
            .presentation();
        match request_type {
            InputRequestKind::INPUT_REQUEST_PALETTE => {
                let query = format!("\x1B]4;{index};?\x1B\\");
                queries.send_query_bytes(client, query.as_bytes());
            }
            InputRequestKind::INPUT_REQUEST_CLIPBOARD => {
                queries.clipboard_query(client);
            }
            _ => {}
        }
    }

    /// Reports the pane's theme (CSI ? 996 n) and clears its pending change.
    pub(in crate::emulator::input) fn report_current_theme(&mut self, writer: &mut ScreenWriter<'_>) {
        let Some(key) = self
            .parser
            .pane_key()
        else {
            return;
        };
        let input = self.input;
        let theme = writer.released(|| {
            input
                .presentation()
                .theme(key)
        });
        input
            .presentation()
            .set_pane_last_theme(key, theme);
        let screens = input
            .writer()
            .screens();
        let pane_id = screens
            .take_theme_changed(
                key,
                input
                    .writer()
                    .pane()
                    .expect("pane facts were supplied")
                    .id,
            )
            .expect("theme pane is registered");
        let pane_id = pane_id.get();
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
/// Returns clipboard bytes captured by `get-clipboard=both`; the caller stores them synchronously
/// immediately after this call, before rechecking any independent terminal clipboard query.
/// Port of `input_request_reply()`; parser leases end between client lookup and ordered draining.
///
/// # Panics
/// Panics if a client-linked request no longer has its registered parser or live queue entry.
#[must_use]
pub fn input_request_reply(input: InputBorrow<'_>, client: ClientKey, reply: InputReply<'_>) -> Option<Vec<u8>> {
    // Step 1: find the request answered among the client's.
    let found = loop {
        let id = input
            .presentation()
            .first_input_request(client)?;
        let answered = input
            .emulator()
            .with_input_parser(id.owner(), |parser| {
                let answered = reply.answers(parser.request(id));
                if !answered {
                    parser.remove_request(input, id);
                }
                answered
            })
            .expect("input request parser missing");
        if answered {
            break id;
        }
    };

    // Step 2: drain the parser's queue in order through the answer.
    input
        .emulator()
        .with_input_parser(found.owner(), |parser| {
            let mut complete = false;
            let mut captured = None;
            while let Some(id) = parser.first_request_id() {
                let queued = parser
                    .request(id)
                    .is_queued();
                if complete && !queued {
                    break;
                }
                let mut request = parser.remove_request(input, id);
                if queued {
                    ReplyDispatch::new(input, parser).send_queued_reply(&mut request);
                    continue;
                }
                if id != found {
                    continue;
                }
                match reply {
                    InputReply::Palette {
                        index,
                        colour,
                    } => {
                        ReplyDispatch::new(input, parser).osc_colour_reply(
                            false,
                            4,
                            index,
                            i32::from(colour),
                            request.end(),
                        );
                    }
                    InputReply::Clipboard {
                        bytes,
                        selection,
                    } => {
                        captured = ClipboardRequests::new(input, parser)
                            .request_clipboard_reply(&request, bytes, selection);
                    }
                }
                complete = true;
            }
            captured
        })
        .expect("input request parser missing")
}

/// Drops the requests waiting for answers from `client`'s terminal.
pub fn input_cancel_requests(input: InputBorrow<'_>, client: ClientKey) {
    while let Some(id) = input
        .presentation()
        .first_input_request(client)
    {
        input
            .emulator()
            .with_input_parser(id.owner(), |parser| parser.remove_request(input, id))
            .expect("input request parser missing");
    }
}

#[cfg(test)]
mod tests {
    mod input_request_lifetimes {
        use super::super::ReplyDispatch;
        use std::ptr;

        use crate::app::core::CoreState;
        use crate::client::test_support::register_test_client;
        use crate::emulator::test_support::input::ReplyFixture;
        use crate::kernel::colour::Colour;
        use crate::kernel::model_key::ClientKey;

        use crate::emulator::input::parser::reply_dispatch::{
            InputParser, InputReply, InputRequestId, InputRequestKind, input_cancel_requests,
            input_request_reply,
        };
        use crate::emulator::input::{InputOwner, InputParserHandle};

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
                    .client_borrow()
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
                    .server_borrow()
                    .with_input(None, |input| {
                        ReplyDispatch::new(input, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                    });
                let request = parser.request_mut(id);
                request.set_client(Some(self.key));
                request.set_index(index);
                self.core
                    .client_borrow()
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
                    .client_borrow();
                let address = clients.with_clients(|clients| {
                    ptr::from_ref(
                        clients
                            .client(self.key)
                            .expect("registered test client"),
                    )
                    .addr()
                });
                assert!(clients.with_clients_mut(|clients| clients.detach_client(self.key)));
                assert_eq!(clients.with_clients_mut(|clients| clients.unpin_client(self.key)), Ok(0));
                let owner = clients
                    .with_clients_mut(|clients| clients.remove_client(self.key))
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
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));

            let emulator = core
                .ui_borrow()
                .emulator();
            emulator
                .with_input_parser(parser.owner(), |parser| client.link_palette_request(parser, 1))
                .unwrap();
            assert_eq!(client.request_count(), 1);

            core.server_borrow()
                .with_input(None, |input| parser.release(input));
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 0);
            assert_eq!(client.request_count(), 0);
            client.free();
        }

        #[test]
        fn client_teardown_removes_its_requests_from_the_parser_owner() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let mut client = RegisteredClient::new(&core);
            let parser = server.with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));

            let emulator = core
                .ui_borrow()
                .emulator();
            emulator
                .with_input_parser(parser.owner(), |parser| client.link_palette_request(parser, 1))
                .unwrap();
            server.with_input(None, |input| input_cancel_requests(input, client.key));

            assert_eq!(client.request_count(), 0);
            assert!(
                emulator
                    .with_input_parser(parser.owner(), |parser| parser
                        .queue()
                        .is_empty())
                    .unwrap()
            );
            server.with_input(None, |input| parser.release(input));
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 0);
            let key = client.key;
            client.free();
            assert_eq!(
                server.with_input(None, |input| input
                    .presentation()
                    .first_input_request(key)),
                None
            );
        }

        /// Given a registered parser, when accessed recursively, then its second mutable access is rejected.
        #[test]
        #[should_panic(expected = "input parser already borrowed")]
        fn nested_parser_access_panics() {
            // Given
            let fixture = ReplyFixture::new();
            let core = fixture.core();
            let owner = fixture
                .context()
                .owner();

            // When / Then
            let emulator = core
                .ui_borrow()
                .emulator();
            emulator.with_input_parser(owner, |_| {
                emulator.with_input_parser(owner, |_| ());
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
                .context()
                .owner();
            let ui = core.ui_borrow();
            ui.emulator()
                .with_input_parser(owner, |parser| {
                    client.link_palette_request(parser, 1);
                    client.link_palette_request(parser, 3);
                    core.server_borrow()
                        .with_input(None, |input| {
                            ReplyDispatch::new(input, parser).reply(true, |reply| reply.bytes(b"queued"))
                        });
                });

            // When
            assert_eq!(
                core.server_borrow()
                    .with_input(None, |input| input_request_reply(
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
                    .with_input_parser(owner, |parser| parser
                        .queue()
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

        use crate::emulator::input::parser::reply_dispatch::{INPUT_REQUEST_TIMEOUT, ReplyDispatch};
        use crate::emulator::test_support::input::ReplyFixture;

        use crate::emulator::screen::ScreenMode;

        use crate::emulator::input::parser::InputTerminator;
        use crate::emulator::input::parser::reply_dispatch::{Colour, InputRequestKind};
        use crate::kernel::getversion;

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
                .screen_mut()
                .resize(1, 24, false);
            assert_eq!(
                (
                    fixture
                        .screen()
                        .cursor_x(),
                    fixture
                        .screen()
                        .grid()
                        .width()
                ),
                (70, 1)
            );
            fixture.parse(b"\x1B[5b");
            assert_eq!(
                fixture
                    .screen()
                    .cursor_x(),
                70
            );
            assert_eq!(
                fixture
                    .screen()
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
                core.server_borrow()
                    .with_input(None, |input| {
                        ReplyDispatch::new(input, parser).osc_colour_reply(
                            false,
                            4,
                            3,
                            colour,
                            InputTerminator::INPUT_END_ST,
                        )
                    });
            });
            assert_eq!(fixture.replies(), b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\".to_vec(),);

            fixture.with_parser(|core, parser| {
                core.server_borrow()
                    .with_input(None, |input| {
                        ReplyDispatch::new(input, parser).osc_colour_reply(
                            false,
                            11,
                            -1,
                            colour,
                            InputTerminator::INPUT_END_BEL,
                        )
                    });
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
                    .screen()
                    .mode(),
                initial
            );

            fixture.parse(b"\x1B[?1000h");
            assert_eq!(
                fixture
                    .screen()
                    .mode(),
                initial | ScreenMode::MOUSE_STANDARD
            );
            fixture.parse(b"\x1B[?1002h\x1B[?1006h\x1B[?2004h\x1B[?1h");
            assert_eq!(
                fixture
                    .screen()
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
                    .screen()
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
                core.server_borrow()
                    .with_input(None, |input| {
                        ReplyDispatch::new(input, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                    })
            });
            fixture.parse(b"\x1B[c");
            fixture.parse(b"\x1B[5n");
            assert_eq!(
                fixture.with_parser(|_, parser| parser
                    .queue()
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
                core.server_borrow()
                    .with_input(None, |input| ReplyDispatch::new(input, parser).request_timer_expired());
            });

            assert_eq!(
                fixture.replies(),
                b"\x1B[?1;2c\x1B[0n".to_vec(),
                "queued replies left in the wrong order",
            );
            assert!(fixture.with_parser(|_, parser| {
                parser
                    .queue()
                    .is_empty()
            }));

            fixture.free();
        }

        mod captured_bytes {
            use super::*;
            use crate::emulator::input::parser::clipboard_requests::ClipboardRequests;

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
                        core.server_borrow()
                            .with_input(None, |input| {
                                ReplyDispatch::new(input, parser).reply(false, |reply| reply.bytes(bytes))
                            })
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
                    core.server_borrow()
                        .with_input(None, |input| {
                            ReplyDispatch::new(input, parser)
                                .make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                        })
                });
                for bytes in [b"\xff\0tail".as_slice(), b"", b"\x1b[0n"] {
                    fixture.with_parser(|core, parser| {
                        core.server_borrow()
                            .with_input(None, |input| {
                                ReplyDispatch::new(input, parser).reply(true, |reply| reply.bytes(bytes))
                            })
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
                    core.server_borrow()
                        .with_input(None, |input| ReplyDispatch::new(input, parser).request_timer_expired());
                });

                // Then
                assert_eq!(fixture.replies(), b"\xff\x1b[0n", "queued reply bytes or order changed");
                assert!(
                    fixture.with_parser(|_, parser| parser
                        .queue()
                        .is_empty()),
                    "queued reply retained its owner"
                );
                fixture.with_parser(|core, parser| {
                    core.server_borrow()
                        .with_input(None, |input| ReplyDispatch::new(input, parser).request_timer_expired())
                });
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
                    core.server_borrow()
                        .with_input(None, |input| {
                            ReplyDispatch::new(input, parser).write_reply(b"\xff\0");
                            ReplyDispatch::new(input, parser).send_reply(b"\x1b[0n");
                        });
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
                    let globals = fixture
                        .core()
                        .mux_borrow()
                        .globals();
                    let mut options = globals
                        .global_options()
                        .borrow_mut();
                    for name in [b"get-clipboard".as_slice(), b"buffer-limit"] {
                        let definition = crate::config::options::OptionDef::find(name).expect("known option");
                        options.set_default(definition, None);
                    }
                    options.set_number(b"get-clipboard", 3);
                }
                crate::emulator::test_support::input::refresh_settings(fixture.core());
                let request = fixture.with_parser(|core, parser| {
                    core.server_borrow()
                        .with_input(None, |input| {
                            let id = ReplyDispatch::new(input, parser)
                                .make_request(InputRequestKind::INPUT_REQUEST_CLIPBOARD);
                            parser.remove_request(input, id)
                        })
                });
                let data = b"\0\xffA";

                // When
                let captured = fixture.with_parser(|core, parser| {
                    core.server_borrow()
                        .with_input(None, |input| {
                            ClipboardRequests::new(input, parser).request_clipboard_reply(&request, data, b'c')
                        })
                });
                // The tty caller stores capture only after the parser lease has ended.
                let core = fixture.core();
                core.server_borrow()
                    .buffer_use_case()
                    .add(None, captured.expect("clipboard capture"));

                // Then
                let buffers = core
                    .format_borrow()
                    .buffers();
                let buffer = buffers
                    .get_top()
                    .expect("clipboard paste buffer");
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
                core.server_borrow()
                    .with_input(None, |input| {
                        ReplyDispatch::new(input, parser).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                    })
            });
            fixture.parse(b"\x1B[c");
            assert_eq!(
                fixture.with_parser(|_, parser| parser
                    .queue()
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
