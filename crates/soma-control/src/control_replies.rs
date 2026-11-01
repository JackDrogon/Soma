use bstr::BString;
use soma_client::client::Client;
use soma_client::client_state::ClientState;
use soma_kernel::error::bytes::{ByteWriter, build_bytes};
use soma_kernel::model_key::ClientKey;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use super::control_guard::ControlGuard;
use super::control_state::ControlState;
use super::control_store::ControlStore;

/// Sends one complete reply line, or parks it behind the pane output still
/// queued so the client sees both in the order they were produced.
///
/// The line is owned from here on, so every exit releases it -- including the
/// one where an over-full reply buffer drops it.
fn write_reply_line(client: &mut Client, state: &mut ControlState, line: ControlLine) {
    use soma_kernel::client_flags::ClientFlags;

    if client
        .flags()
        .contains(ClientFlags::CONTROL_DISCARD)
    {
        return;
    }
    if state.write_line(client.name(), client.pid(), line) {
        return;
    }
    if !client
        .flags()
        .contains(ClientFlags::EXIT)
    {
        client.exit_with_message(BString::from(b"too far behind"));
        state.discard();
    }
    client.discard_control_output();
}

/// Command framing and notification deferral for one registered control client.
#[derive(Clone, Copy)]
pub(super) struct ControlReplies<'a> {
    clients: &'a ClientState,
    store: &'a ControlStore,
    client: ClientKey,
}

/// An owned C-string-compatible command reply or notification, without its
/// final protocol newline. Mirrors the line payload in `struct control_line`.
///
/// Upstream measured the `xvasprintf` string including its NUL terminator, and
/// `CONTROL_MAXIMUM_REPLY_BUFFER` is calibrated against that, so the extra byte
/// stays in the charge even though the line no longer carries a terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ControlLine(Vec<u8>);

impl ControlLine {
    /// Builds a protocol line ending at the first NUL, as in the C-string protocol.
    pub(super) fn new(build: impl FnOnce(&mut ByteWriter)) -> Self {
        let mut line = build_bytes(build);
        line.truncate(c_string_bytes(&line).len());
        Self(line)
    }

    /// Reply-budget bytes, including the C terminator charge even though no terminator is stored.
    pub(super) fn charge(&self) -> usize {
        self.0
            .len()
            + 1
    }

    /// Borrowed raw line bytes without a NUL or protocol newline.
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Allocated payload capacity in bytes, distinct from the logical reply-budget charge.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn capacity(&self) -> usize {
        self.0
            .capacity()
    }
}

/// The precision `%.*s` may be given for a line of `length` bytes.
///
/// C reads that precision as a signed `int` and ignores a negative one, which
/// would make `printf` run on to a NUL terminator these buffers do not carry.
/// A line too long to express is therefore logged truncated rather than read
/// out of bounds.
pub(super) fn control_log_precision(length: usize) -> i32 {
    let max_precision = i32::MAX as usize;
    let capped = length.min(max_precision);
    capped as i32
}

impl<'a> ControlReplies<'a> {
    /// Borrows reply orchestration without extending the client's lifetime.
    pub(super) fn new(clients: &'a ClientState, store: &'a ControlStore, client: ClientKey) -> Self {
        Self {
            clients,
            store,
            client,
        }
    }

    /// Writes arbitrary command output without interpreting its bytes as control framing.
    /// Port of `control_write()`; even user text beginning with `%begin` does
    /// not change guard depth. Missing clients/state are ignored; newline and
    /// reply-budget/order handling belong to the line sink.
    pub(crate) fn write_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        let line = ControlLine::new(build);
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let Some(client) = clients.client_mut(self.client) else {
            return;
        };
        if let Some(mut state) = self
            .store
            .state_mut(self.client)
        {
            write_reply_line(client, &mut state, line);
        }
    }

    /// Writes a command guard and flushes deferred notifications after the outer guard closes.
    /// Port of `control_write_guard()`. The close line precedes the deferred
    /// batch; notifications retain arrival order and never enter the block.
    pub(crate) fn write_guard(&self, guard: ControlGuard, time: i64, number: u32, from_control: bool) {
        let line = guard.line(time, number, from_control);
        let opens_block = guard == ControlGuard::Begin;

        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let Some(client) = clients.client_mut(self.client) else {
            return;
        };
        let Some(mut state) = self
            .store
            .state_mut(self.client)
        else {
            return;
        };
        if opens_block {
            state
                .replies_mut()
                .begin_guard();
        }

        write_reply_line(client, &mut state, line);
        let flush_deferred = if opens_block {
            false
        } else {
            state
                .replies_mut()
                .end_guard()
        };
        if flush_deferred {
            // Snapshot the batch so writing a line cannot extend the walk.
            let deferred = state
                .replies_mut()
                .take_deferred();
            for line in deferred {
                write_reply_line(client, &mut state, line);
            }
        }
    }

    /// Writes a notification now or defers it until the active command guard closes.
    /// Port of `control_notify_write()`. Missing clients or protocol state are
    /// ignored; owned bytes stop at NUL and follow preceding pane-output blocks.
    pub(crate) fn notify_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        let line = ControlLine::new(build);
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let Some(client) = clients.client_mut(self.client) else {
            return;
        };
        let Some(mut state) = self
            .store
            .state_mut(self.client)
        else {
            return;
        };
        if !state
            .replies()
            .guard_open()
        {
            write_reply_line(client, &mut state, line);
            return;
        }
        let line_bytes = line.as_bytes();
        let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
        soma_platform::log_debug!(
            "ControlCtx::notify_fmt: {}: deferring notification: {}",
            LogBytes::new(client.name()),
            LogBytes::new(logged_line),
        );
        state
            .replies_mut()
            .defer(line);
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlGuard, ControlLine, control_log_precision};

    #[test]
    fn lines_keep_raw_bytes_that_are_not_utf8() {
        let line = ControlLine::new(|line| {
            line.bytes(b"%output %1 ");
            line.bytes(b"\xff\xfe\x80");
        });
        assert_eq!(line.as_bytes(), b"%output %1 \xff\xfe\x80");
    }

    #[test]
    fn a_line_ends_at_its_first_nul_and_never_arrives_half_built() {
        let line = ControlLine::new(|line| {
            line.bytes(b"kept");
            line.bytes(b"\0dropped");
            line.bytes(b" also dropped");
        });
        assert_eq!(line.as_bytes(), b"kept");
        assert_eq!(line.charge(), 5);
    }

    #[test]
    fn an_empty_line_still_costs_its_terminator() {
        let line = ControlLine::new(|line| line.bytes(b"\0"));
        assert!(
            line.as_bytes()
                .is_empty()
        );
        assert_eq!(line.charge(), 1);
    }

    #[test]
    fn a_logged_line_never_asks_printf_for_a_negative_precision() {
        assert_eq!(control_log_precision(0), 0);
        assert_eq!(control_log_precision(14), 14);
        assert_eq!(control_log_precision(usize::MAX), i32::MAX);
    }

    mod framing {
        use soma_kernel::error::bytes::ByteWriter;

        use super::{ControlGuard, ControlLine};
        use crate::control_clients::ControlClients;
        use crate::control_replies::ControlReplies;
        use crate::test_fixtures::ControlFixture;

        /// C control.c:530,556 defers encoded line bytes in FIFO order until the outer end/error guard.
        #[test]
        fn deferred_lines_own_the_bytes_encoded_before_the_guard_closes() {
            for closing in [ControlGuard::End, ControlGuard::Error] {
                let fixture = ControlFixture::new();
                let client = fixture.queued_client();
                let control = ControlReplies::new(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    fixture
                        .borrow()
                        .store(),
                    client,
                );
                let mut name = b"A".to_vec();
                control.write_guard(ControlGuard::Begin, 10, 1, true);
                control.notify_fmt(|line| line.bytes(&name));
                name[0] = b'B';
                control.notify_fmt(|line| line.bytes(&name));
                name.clear();
                assert_eq!(fixture.replies(client), [b"%begin 10 1 1".to_vec()]);

                control.write_guard(closing, 10, 1, true);

                assert_eq!(
                    fixture.replies(client),
                    [
                        b"%begin 10 1 1".to_vec(),
                        closing
                            .line(10, 1, true)
                            .as_bytes()
                            .to_vec(),
                        b"A".to_vec(),
                        b"B".to_vec(),
                    ]
                );
            }
        }

        /// Given a line encoder that accesses clients, both reply paths finish encoding before borrowing.
        #[test]
        fn line_encoding_finishes_before_the_client_registry_borrow() {
            let fixture = ControlFixture::new();
            let client = fixture.queued_client();
            let clients = fixture
                .borrow()
                .clients()
                .clients();
            let control = ControlReplies::new(
                clients,
                fixture
                    .borrow()
                    .store(),
                client,
            );
            let build = |line: &mut ByteWriter| {
                let registry = clients
                    .registry()
                    .borrow_mut();
                assert!(
                    registry
                        .client(client)
                        .is_some()
                );
                line.bytes(b"encoded");
            };

            control.write_fmt(build);
            control.notify_fmt(build);

            assert_eq!(fixture.replies(client), [b"encoded".to_vec(), b"encoded".to_vec()]);
        }

        /// Given raw chunks containing a NUL, when a line grows, then bytes stop at NUL and its charge includes one.
        #[test]
        fn growing_lines_keep_raw_bytes_and_c_string_charge() {
            // Given
            let prefix = [0xff; 4096];

            // When
            let line = ControlLine::new(|line| {
                line.bytes(&prefix);
                line.bytes(b"\0ignored");
                line.bytes(b"tail");
            });

            // Then
            assert_eq!(line.as_bytes(), prefix);
            assert_eq!(line.charge(), prefix.len() + 1);
        }

        /// Given either command origin, when a guard closes, then its wire flag is exactly zero or one.
        #[test]
        fn command_origins_keep_zero_and_one_wire_flags() {
            for (from_control, begin, end, error) in [
                (false, b"%begin 10 2 0", b"%end 10 2 0", b"%error 10 2 0"),
                (true, b"%begin 10 2 1", b"%end 10 2 1", b"%error 10 2 1"),
            ] {
                for (closing, expected) in [(ControlGuard::End, end.as_slice()), (ControlGuard::Error, error)] {
                    // Given
                    let fixture = ControlFixture::new();
                    let client = fixture.queued_client();
                    let control = ControlClients::new(fixture.borrow()).context(client);

                    // When
                    control.write_guard(ControlGuard::Begin, 10, 2, from_control);
                    control.write_guard(closing, 10, 2, from_control);

                    // Then
                    assert_eq!(
                        fixture.replies(client),
                        [begin.to_vec(), expected.to_vec()],
                        "{closing:?}, {from_control}"
                    );
                }
            }
        }

        /// Given an open guard and binary notifications, when it closes, then deferred lines keep
        /// arrival order and stop at their first NUL just like immediately written lines.
        #[test]
        fn deferred_binary_lines_keep_order_and_nul_termination() {
            // Given
            let fixture = ControlFixture::new();
            let client = fixture.queued_client();
            let control = ControlClients::new(fixture.borrow()).context(client);
            control.write_guard(ControlGuard::Begin, 1, 2, false);
            // When
            control.notify_fmt(|line| line.bytes(b"%first \xff\0ignored"));
            control.notify_fmt(|line| line.bytes(b"%second \xfe"));
            control.write_guard(ControlGuard::End, 1, 2, false);
            // Then
            assert_eq!(
                fixture.replies(client),
                [
                    b"%begin 1 2 0".to_vec(),
                    b"%end 1 2 0".to_vec(),
                    b"%first \xff".to_vec(),
                    b"%second \xfe".to_vec(),
                ]
            );
        }

        /// Given no open guard, when an unmatched close precedes a notification, then neither is deferred.
        #[test]
        fn unmatched_closing_guards_leave_notifications_unblocked() {
            for closing in [ControlGuard::End, ControlGuard::Error] {
                // Given
                let fixture = ControlFixture::new();
                let client = fixture.queued_client();
                let control = ControlClients::new(fixture.borrow()).context(client);

                // When
                control.write_guard(closing, 10, 2, true);
                control.notify_fmt(|line| line.bytes(b"%window-add @1"));

                // Then
                assert_eq!(
                    fixture.replies(client),
                    [
                        closing
                            .line(10, 2, true)
                            .as_bytes()
                            .to_vec(),
                        b"%window-add @1".to_vec()
                    ]
                );
            }
        }

        /// Given an open command guard, when notifications arrive, then end/error precedes them in arrival order.
        #[test]
        fn closing_guards_precede_deferred_notifications() {
            for closing in [ControlGuard::End, ControlGuard::Error] {
                // Given
                let fixture = ControlFixture::new();
                let client = fixture.queued_client();
                let control = ControlClients::new(fixture.borrow()).context(client);
                control.write_guard(ControlGuard::Begin, 10, 2, true);

                // When
                control.notify_fmt(|line| line.bytes(b"%window-add @1"));
                control.write_fmt(|line| line.bytes(b"command\xff"));
                control.notify_fmt(|line| line.bytes(b"%window-add @2"));
                control.write_guard(closing, 10, 2, true);

                // Then
                let expected = vec![
                    b"%begin 10 2 1".to_vec(),
                    b"command\xff".to_vec(),
                    closing
                        .line(10, 2, true)
                        .as_bytes()
                        .to_vec(),
                    b"%window-add @1".to_vec(),
                    b"%window-add @2".to_vec(),
                ];
                assert_eq!(fixture.replies(client), expected, "closing {closing:?}");
            }
        }

        /// Given nested guards, when the inner guard closes, then notifications wait for the outer close.
        #[test]
        fn nested_guards_flush_only_after_the_outer_close() {
            // Given
            let fixture = ControlFixture::new();
            let client = fixture.queued_client();
            let control = ControlClients::new(fixture.borrow()).context(client);
            control.write_guard(ControlGuard::Begin, 10, 1, false);
            control.write_guard(ControlGuard::Begin, 10, 2, false);
            control.notify_fmt(|line| line.bytes(b"%window-add @1"));

            // When
            control.write_guard(ControlGuard::End, 10, 2, false);
            assert_eq!(
                fixture
                    .replies(client)
                    .len(),
                3,
                "inner close must not release notifications"
            );
            control.write_guard(ControlGuard::Error, 10, 1, false);

            // Then
            assert_eq!(
                fixture.replies(client),
                [
                    b"%begin 10 1 0".to_vec(),
                    b"%begin 10 2 0".to_vec(),
                    b"%end 10 2 0".to_vec(),
                    b"%error 10 1 0".to_vec(),
                    b"%window-add @1".to_vec(),
                ]
            );
        }
    }

    mod backpressure {
        use soma_kernel::client_flags::ClientFlags;

        use super::ControlLine;
        use crate::CONTROL_MAXIMUM_REPLY_BUFFER;
        use crate::control_state::{ControlBlockKind, ControlState};
        use crate::test_fixtures::ControlFixture;

        /// Given replies at the 64 MiB boundary, when a line is charged, then the boundary disconnects exactly.
        #[test]
        fn reply_limit_includes_the_line_terminator() {
            for (queued, discarded) in
                [(CONTROL_MAXIMUM_REPLY_BUFFER - 2, false), (CONTROL_MAXIMUM_REPLY_BUFFER - 1, true)]
            {
                // Given
                let fixture = ControlFixture::new();
                let key = fixture.client(b"reply-limit");
                let mut client = fixture.remove_client(key);
                let mut state = ControlState::new();
                let line = ControlLine::new(|line| line.bytes(&vec![b'x'; queued - 1]));
                state.append_block(ControlBlockKind::Reply(line));
                assert_eq!(
                    state
                        .replies()
                        .queued_bytes(),
                    queued
                );
                // When
                super::super::write_reply_line(&mut client, &mut state, ControlLine::new(|_| {}));

                // Then
                assert_eq!(
                    client
                        .flags()
                        .contains(ClientFlags::CONTROL_DISCARD),
                    discarded,
                    "queued {queued}"
                );
                assert_eq!(
                    client
                        .flags()
                        .contains(ClientFlags::EXIT),
                    discarded,
                    "queued {queued}"
                );
            }
        }
    }
}
