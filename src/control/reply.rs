use std::mem;

use bstr::BString;
use nix::errno::Errno;

use crate::app::log::LogBytes;
use crate::app::server_client::Client;
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::runtime::probe;

use super::ControlCtx;
use super::output::control_request_encode;
use super::state::control_out_of_memory;

const CONTROL_MAXIMUM_REPLY_BUFFER: usize = 64 * 1024 * 1024;

fn control_check_reply_buffer(client: &mut Client, added: usize) -> bool {
    if client
        .flags
        .intersects(crate::app::server_client::ClientFlags::CONTROL_DISCARD)
    {
        return true;
    }
    let state = client
        .control_state()
        .expect("control client missing state");
    let mut size = state.write_queue_bytes();
    size += state.queued_reply_bytes;
    size += added;
    if size < CONTROL_MAXIMUM_REPLY_BUFFER {
        return false;
    }
    crate::log_debug!(
        "control_check_reply_buffer: {}: {size} bytes of replies buffered",
        LogBytes(client.name()),
    );
    if !client
        .flags
        .intersects(crate::app::server_client::ClientFlags::EXIT)
    {
        client.exit_message = Some(BString::from(b"too far behind"));
        client
            .flags
            .insert(crate::app::server_client::ClientFlags::EXIT);
        client
            .control_state_mut()
            .expect("control client missing state")
            .discard();
    }
    client
        .flags
        .insert(crate::app::server_client::ClientFlags::CONTROL_DISCARD);
    true
}

/// Bytes one queued reply line costs against the client's reply budget.
///
/// Upstream measured the `xvasprintf` string including its NUL terminator, and
/// `CONTROL_MAXIMUM_REPLY_BUFFER` is calibrated against that, so the extra byte
/// stays in the charge even though the line no longer carries a terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ControlLine(Vec<u8>);

impl ControlLine {
    /// Builds a protocol line and preserves the existing fatal allocation policy.
    pub(super) fn new(build: impl FnOnce(&mut ByteWriter)) -> Self {
        match try_build_bytes(build) {
            Ok(mut line) => {
                line.truncate(c_string_bytes(&line).len());
                Self(line)
            }
            Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
        }
    }

    pub(super) fn charge(&self) -> usize {
        self.0
            .len()
            + 1
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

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
fn control_write_line(client: &mut Client, line: ControlLine) {
    let charge = line.charge();
    let probe_before = probe::measure(|| {
        client
            .control_state()
            .expect("control client missing state")
            .write_queue_bytes()
    });
    let client_pid = client
        .pid
        .as_raw();
    if control_check_reply_buffer(client, charge) {
        return;
    }
    let blocks_are_empty = client
        .control_state()
        .is_some_and(|state| {
            state
                .blocks
                .is_empty()
        });
    if blocks_are_empty {
        let line_bytes = line.as_bytes();
        let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
        crate::log_debug!(
            "control_write_line: {}: writing line: {}",
            LogBytes(client.name()),
            LogBytes(logged_line)
        );
        let state = client
            .control_state_mut()
            .expect("control client missing state");
        state.queue_bytes(line_bytes);
        state.queue_bytes(b"\n");
        probe::observe_control_queue(client_pid, "control_write_line", probe_before, || {
            state.write_queue_bytes()
        });
        // SAFETY: the registered client and its control endpoint remain live for this operation.
        unsafe { control_request_encode(client) };
        return;
    }

    let line_bytes = line.as_bytes();
    let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
    crate::log_debug!(
        "control_write_line: {}: storing line: {}",
        LogBytes(client.name()),
        LogBytes(logged_line),
    );
    let state = client
        .control_state_mut()
        .expect("control client missing state");
    state.append_block(super::state::ControlBlockKind::Reply(line));
    state.queued_reply_bytes += charge;
    probe::observe_control_queue(client_pid, "control_write_line", probe_before, || state.write_queue_bytes());
    // SAFETY: the registered client and its control endpoint remain live for this operation.
    unsafe { control_request_encode(client) };
}

/// Releases the notifications a guard block held back, in the order they were
/// produced.
///
/// The queue is taken first, so a line written from here cannot extend the
/// batch it belongs to; that matches the snapshot upstream's list walk took.
fn control_flush_deferred(client: &mut Client) {
    let deferred = match client.control_state_mut() {
        Some(state) => mem::take(&mut state.deferred),
        None => return,
    };
    for line in deferred {
        control_write_line(client, line);
    }
}

/// A command-response guard word with no user-defined variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlGuard {
    Begin,
    End,
    Error,
}

impl ControlGuard {
    fn name(self) -> &'static [u8] {
        match self {
            Self::Begin => b"begin",
            Self::End => b"end",
            Self::Error => b"error",
        }
    }

    fn line(self, time: i64, number: u32, flags: i32) -> ControlLine {
        ControlLine::new(|line| {
            line.bytes(b"%");
            line.bytes(self.name());
            write!(line, " {time} {number} {flags}");
        })
    }
}

pub(super) fn control_notify_line(client: &mut Client, line: ControlLine) {
    if client
        .control_state()
        .is_some_and(|state| state.guard_depth == 0)
    {
        control_write_line(client, line);
        return;
    }
    let line_bytes = line.as_bytes();
    let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
    crate::log_debug!(
        "ControlCtx::notify_fmt: {}: deferring notification: {}",
        LogBytes(client.name()),
        LogBytes(logged_line),
    );
    // Arm after the line exists so a refused reserve cannot be mistaken for
    // the line buffer or the log formatter running out of memory.
    #[cfg(test)]
    super::tests::arm_deferred_reserve_fault();
    let state = client
        .control_state_mut()
        .expect("control client missing state");
    if state
        .deferred
        .try_reserve(1)
        .is_err()
    {
        control_out_of_memory(size_of::<ControlLine>());
    }
    state
        .deferred
        .push_back(line);
}

impl ControlCtx<'_> {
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
                    control_write_line(client, line);
                }
            });
    }

    /// Writes a command guard and flushes deferred notifications after the outer guard closes.
    pub(crate) fn write_guard(&self, guard: ControlGuard, time: i64, number: u32, flags: i32) {
        let line = guard.line(time, number, flags);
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
                    state.guard_depth += 1;
                }

                control_write_line(client, line);
                let flush_deferred = if opens_block {
                    false
                } else if let Some(state) = client.control_state_mut() {
                    if state.guard_depth > 0 {
                        state.guard_depth -= 1;
                    }
                    state.guard_depth == 0
                } else {
                    false
                };
                if flush_deferred {
                    control_flush_deferred(client);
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
                if client
                    .control_state()
                    .is_some()
                {
                    control_notify_line(client, line);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlGuard, ControlLine, control_log_precision};

    #[test]
    fn guard_lines_spell_the_command_identity_the_way_the_protocol_does() {
        assert_eq!(
            ControlGuard::Begin
                .line(1_700_000_000, 3, 1)
                .as_bytes(),
            b"%begin 1700000000 3 1"
        );
        assert_eq!(
            ControlGuard::End
                .line(0, 0, 0)
                .as_bytes(),
            b"%end 0 0 0"
        );
        assert_eq!(
            ControlGuard::Error
                .line(-1, 4_294_967_295, -2)
                .as_bytes(),
            b"%error -1 4294967295 -2"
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
