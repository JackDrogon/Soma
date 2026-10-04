use std::collections::VecDeque;
use std::mem;

use bstr::BString;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_client::Client;
use crate::mux::model::ClientKey;
use crate::platform::bytes::{ByteWriter, build_bytes, c_string_bytes};

/// Guard-scoped notifications and the budget charged by queued reply blocks.
#[derive(Default)]
pub(super) struct ControlReplyBuffer {
    guard_depth: usize,
    deferred: DeferredLines,
    queued_reply_bytes: usize,
}

pub(super) type DeferredLines = VecDeque<ControlLine>;

impl ControlReplyBuffer {
    pub(super) fn queued_bytes(&self) -> usize {
        self.queued_reply_bytes
    }
    pub(super) fn charge(&mut self, line: &ControlLine) {
        self.queued_reply_bytes += line.charge();
    }
    pub(super) fn refund(&mut self, line: &ControlLine) {
        self.queued_reply_bytes = self
            .queued_reply_bytes
            .saturating_sub(line.charge());
    }
    pub(super) fn clear_queued(&mut self) {
        self.queued_reply_bytes = 0;
    }
    pub(super) fn guard_open(&self) -> bool {
        self.guard_depth != 0
    }
    pub(super) fn begin_guard(&mut self) {
        self.guard_depth += 1;
    }
    pub(super) fn end_guard(&mut self) -> bool {
        if self.guard_depth > 0 {
            self.guard_depth -= 1;
        }
        !self.guard_open()
    }
    pub(super) fn defer(&mut self, line: ControlLine) {
        self.deferred
            .push_back(line);
    }
    pub(super) fn take_deferred(&mut self) -> DeferredLines {
        mem::take(&mut self.deferred)
    }
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn deferred_lines(&self) -> impl Iterator<Item = &ControlLine> {
        self.deferred
            .iter()
    }
}

/// Bytes one queued reply line costs against the client's reply budget.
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

    pub(super) fn charge(&self) -> usize {
        self.0
            .len()
            + 1
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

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

/// Sends one complete reply line, or parks it behind the pane output still
/// queued so the client sees both in the order they were produced.
///
/// The line is owned from here on, so every exit releases it -- including the
/// one where an over-full reply buffer drops it.
fn write_reply_line(client: &mut Client, line: ControlLine) {
    use crate::app::server_client::ClientFlags;

    if client
        .flags()
        .contains(ClientFlags::CONTROL_DISCARD)
    {
        return;
    }
    let (state, name, pid) = client
        .control_state_with_identity()
        .expect("control client missing state");
    if state.write_line(name, pid.as_raw(), line) {
        return;
    }
    if !client
        .flags()
        .contains(ClientFlags::EXIT)
    {
        client.exit_with_message(BString::from(b"too far behind"));
        client
            .control_state_mut()
            .expect("control client missing state")
            .discard();
    }
    client.discard_control_output();
}

/// A command-response guard word with no user-defined variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlGuard {
    Begin,
    End,
    Error,
}

impl ControlGuard {
    fn line(self, time: i64, number: u32, from_control: bool) -> ControlLine {
        ControlLine::new(|line| {
            line.bytes(b"%");
            line.bytes(match self {
                Self::Begin => b"begin",
                Self::End => b"end",
                Self::Error => b"error",
            });
            write!(line, " {time} {number} {}", u8::from(from_control));
        })
    }
}

/// Command framing and notification deferral for one registered control client.
#[derive(Clone, Copy)]
pub(super) struct ControlReplies<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> ControlReplies<'a> {
    /// Borrows reply orchestration without extending the client's lifetime.
    pub(super) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Writes arbitrary command output without interpreting its bytes as control framing.
    pub(crate) fn write_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        let line = ControlLine::new(build);
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(self.client) else {
                    return;
                };
                if client
                    .control_state()
                    .is_some()
                {
                    write_reply_line(client, line);
                }
            });
    }

    /// Writes a command guard and flushes deferred notifications after the outer guard closes.
    pub(crate) fn write_guard(&self, guard: ControlGuard, time: i64, number: u32, from_control: bool) {
        let line = guard.line(time, number, from_control);
        let opens_block = guard == ControlGuard::Begin;

        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(self.client) else {
                    return;
                };
                let Some(state) = client.control_state_mut() else {
                    return;
                };
                if opens_block {
                    state
                        .replies_mut()
                        .begin_guard();
                }

                write_reply_line(client, line);
                let flush_deferred = if opens_block {
                    false
                } else if let Some(state) = client.control_state_mut() {
                    state
                        .replies_mut()
                        .end_guard()
                } else {
                    false
                };
                if flush_deferred {
                    // Snapshot the batch so writing a line cannot extend the walk.
                    let deferred = client
                        .control_state_mut()
                        .expect("control client missing state")
                        .replies_mut()
                        .take_deferred();
                    for line in deferred {
                        write_reply_line(client, line);
                    }
                }
            });
    }

    /// Writes a notification now or defers it until the active command guard closes.
    pub(crate) fn notify_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        let line = ControlLine::new(build);
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(self.client) else {
                    return;
                };
                let Some(state) = client.control_state() else {
                    return;
                };
                if !state
                    .replies()
                    .guard_open()
                {
                    write_reply_line(client, line);
                    return;
                }
                let line_bytes = line.as_bytes();
                let logged_line =
                    c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
                crate::log_debug!(
                    "ControlCtx::notify_fmt: {}: deferring notification: {}",
                    LogBytes(client.name()),
                    LogBytes(logged_line),
                );
                client
                    .control_state_mut()
                    .expect("control client missing state")
                    .replies_mut()
                    .defer(line);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlGuard, ControlLine, control_log_precision};

    mod framing {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::control::test_support::{queued_client, replies};

        /// Given either command origin, when a guard closes, then its wire flag is exactly zero or one.
        #[test]
        fn command_origins_keep_zero_and_one_wire_flags() {
            for (from_control, begin, end, error) in [
                (false, b"%begin 10 2 0", b"%end 10 2 0", b"%error 10 2 0"),
                (true, b"%begin 10 2 1", b"%end 10 2 1", b"%error 10 2 1"),
            ] {
                for (closing, expected) in [(ControlGuard::End, end.as_slice()), (ControlGuard::Error, error)] {
                    // Given
                    let core = test_core();
                    let client = queued_client(&core);
                    let control = core
                        .control_clients()
                        .context(client);

                    // When
                    control.write_guard(ControlGuard::Begin, 10, 2, from_control);
                    control.write_guard(closing, 10, 2, from_control);

                    // Then
                    assert_eq!(
                        replies(&core, client),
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
            let core = test_core();
            let client = queued_client(&core);
            let control = core
                .control_clients()
                .context(client);
            control.write_guard(ControlGuard::Begin, 1, 2, false);
            // When
            control.notify_fmt(|line| line.bytes(b"%first \xff\0ignored"));
            control.notify_fmt(|line| line.bytes(b"%second \xfe"));
            control.write_guard(ControlGuard::End, 1, 2, false);
            // Then
            assert_eq!(
                replies(&core, client),
                [
                    b"%begin 1 2 0".to_vec(),
                    b"%end 1 2 0".to_vec(),
                    b"%first \xff".to_vec(),
                    b"%second \xfe".to_vec(),
                ]
            );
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

        /// Given no open guard, when an unmatched close precedes a notification, then neither is deferred.
        #[test]
        fn unmatched_closing_guards_leave_notifications_unblocked() {
            for closing in [ControlGuard::End, ControlGuard::Error] {
                // Given
                let core = test_core();
                let client = queued_client(&core);
                let control = core
                    .control_clients()
                    .context(client);

                // When
                control.write_guard(closing, 10, 2, true);
                control.notify_fmt(|line| line.bytes(b"%window-add @1"));

                // Then
                assert_eq!(
                    replies(&core, client),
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
                let core = test_core();
                let client = queued_client(&core);
                let control = core
                    .control_clients()
                    .context(client);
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
                assert_eq!(replies(&core, client), expected, "closing {closing:?}");
            }
        }

        /// Given nested guards, when the inner guard closes, then notifications wait for the outer close.
        #[test]
        fn nested_guards_flush_only_after_the_outer_close() {
            // Given
            let core = test_core();
            let client = queued_client(&core);
            let control = core
                .control_clients()
                .context(client);
            control.write_guard(ControlGuard::Begin, 10, 1, false);
            control.write_guard(ControlGuard::Begin, 10, 2, false);
            control.notify_fmt(|line| line.bytes(b"%window-add @1"));

            // When
            control.write_guard(ControlGuard::End, 10, 2, false);
            assert_eq!(replies(&core, client).len(), 3, "inner close must not release notifications");
            control.write_guard(ControlGuard::Error, 10, 1, false);

            // Then
            assert_eq!(
                replies(&core, client),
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
        use super::*;
        use crate::app::server_client::{Client, ClientFlags};
        use crate::control::state::ControlState;

        /// Given replies at the 64 MiB boundary, when a line is charged, then the boundary disconnects exactly.
        #[test]
        fn reply_limit_includes_the_line_terminator() {
            for (queued, discarded) in [
                (crate::control::state::CONTROL_MAXIMUM_REPLY_BUFFER - 2, false),
                (crate::control::state::CONTROL_MAXIMUM_REPLY_BUFFER - 1, true),
            ] {
                // Given
                let mut client = Client::empty();
                let mut state = ControlState::new();
                state
                    .replies_mut()
                    .queued_reply_bytes = queued;
                client.install_control_state(state);

                // When
                super::super::write_reply_line(&mut client, ControlLine::new(|_| {}));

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

    #[test]
    fn guard_lines_spell_the_command_identity_the_way_the_protocol_does() {
        assert_eq!(
            ControlGuard::Begin
                .line(1_700_000_000, 3, true)
                .as_bytes(),
            b"%begin 1700000000 3 1"
        );
        assert_eq!(
            ControlGuard::End
                .line(0, 0, false)
                .as_bytes(),
            b"%end 0 0 0"
        );
        assert_eq!(
            ControlGuard::Error
                .line(-1, 4_294_967_295, true)
                .as_bytes(),
            b"%error -1 4294967295 1"
        );
    }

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
}
