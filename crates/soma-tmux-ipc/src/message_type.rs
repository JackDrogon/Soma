/*****************************************************************************
 * Copyright (c) 2021 Nicholas Marriott <nicholas.marriott@gmail.com>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
 * IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
 * OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

//! Message type numbers and the protocol version, from upstream `tmux-protocol.h`.

/// A recognized message type, keeping the numeric values of upstream `enum msgtype`.
/// Construction from a wire integer rejects unrecognized numbers; this is not a control-mode message type.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message_type::MessageType;
///
/// assert_eq!(u32::from(MessageType::MSG_COMMAND), 200);
/// assert_eq!(MessageType::try_from(207), Ok(MessageType::MSG_READY));
///
/// // An unrecognized wire number comes back unchanged for the caller's error report.
/// assert_eq!(MessageType::try_from(103), Err(103));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageType(u32);

impl MessageType {
    /// Protocol version mismatch: sent instead of handling a frame whose version differs.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_VERSION), 12);
    /// assert_eq!(MessageType::try_from(12), Ok(MessageType::MSG_VERSION));
    /// ```
    pub const MSG_VERSION: Self = Self(12);
    /// Client flags as a 32-bit integer; superseded by `MSG_IDENTIFY_LONGFLAGS` and never sent.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_FLAGS), 100);
    /// assert_eq!(MessageType::try_from(100), Ok(MessageType::MSG_IDENTIFY_FLAGS));
    /// ```
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    /// The client's `TERM`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_TERM), 101);
    /// assert_eq!(MessageType::try_from(101), Ok(MessageType::MSG_IDENTIFY_TERM));
    /// ```
    pub const MSG_IDENTIFY_TERM: Self = Self(101);
    /// The client terminal's device name.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_TTYNAME), 102);
    /// assert_eq!(MessageType::try_from(102), Ok(MessageType::MSG_IDENTIFY_TTYNAME));
    /// ```
    pub const MSG_IDENTIFY_TTYNAME: Self = Self(102);
    /// The client's standard input descriptor, attached to the frame.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_STDIN), 104);
    /// assert_eq!(MessageType::try_from(104), Ok(MessageType::MSG_IDENTIFY_STDIN));
    /// ```
    pub const MSG_IDENTIFY_STDIN: Self = Self(104);
    /// One `NAME=value` entry of the client's environment.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_ENVIRON), 105);
    /// assert_eq!(MessageType::try_from(105), Ok(MessageType::MSG_IDENTIFY_ENVIRON));
    /// ```
    pub const MSG_IDENTIFY_ENVIRON: Self = Self(105);
    /// End of identification.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_DONE), 106);
    /// assert_eq!(MessageType::try_from(106), Ok(MessageType::MSG_IDENTIFY_DONE));
    /// ```
    pub const MSG_IDENTIFY_DONE: Self = Self(106);
    /// The client's process ID.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 107);
    /// assert_eq!(MessageType::try_from(107), Ok(MessageType::MSG_IDENTIFY_CLIENTPID));
    /// ```
    pub const MSG_IDENTIFY_CLIENTPID: Self = Self(107);
    /// The client's working directory.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_CWD), 108);
    /// assert_eq!(MessageType::try_from(108), Ok(MessageType::MSG_IDENTIFY_CWD));
    /// ```
    pub const MSG_IDENTIFY_CWD: Self = Self(108);
    /// The client terminal's feature bits.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_FEATURES), 109);
    /// assert_eq!(MessageType::try_from(109), Ok(MessageType::MSG_IDENTIFY_FEATURES));
    /// ```
    pub const MSG_IDENTIFY_FEATURES: Self = Self(109);
    /// The client's standard output descriptor, attached to the frame.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_STDOUT), 110);
    /// assert_eq!(MessageType::try_from(110), Ok(MessageType::MSG_IDENTIFY_STDOUT));
    /// ```
    pub const MSG_IDENTIFY_STDOUT: Self = Self(110);
    /// Client flags as a 64-bit integer.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_LONGFLAGS), 111);
    /// assert_eq!(MessageType::try_from(111), Ok(MessageType::MSG_IDENTIFY_LONGFLAGS));
    /// ```
    pub const MSG_IDENTIFY_LONGFLAGS: Self = Self(111);
    /// One terminfo capability the client read for its terminal.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_IDENTIFY_TERMINFO), 112);
    /// assert_eq!(MessageType::try_from(112), Ok(MessageType::MSG_IDENTIFY_TERMINFO));
    /// ```
    pub const MSG_IDENTIFY_TERMINFO: Self = Self(112);
    /// A command to run: the argument count followed by the packed arguments.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_COMMAND), 200);
    /// assert_eq!(MessageType::try_from(200), Ok(MessageType::MSG_COMMAND));
    /// ```
    pub const MSG_COMMAND: Self = Self(200);
    /// The server detached the client from the named session.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_DETACH), 201);
    /// assert_eq!(MessageType::try_from(201), Ok(MessageType::MSG_DETACH));
    /// ```
    pub const MSG_DETACH: Self = Self(201);
    /// As `MSG_DETACH`, and the client sends SIGHUP to its parent as it exits.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_DETACHKILL), 202);
    /// assert_eq!(MessageType::try_from(202), Ok(MessageType::MSG_DETACHKILL));
    /// ```
    pub const MSG_DETACHKILL: Self = Self(202);
    /// The client is to exit with a status and an optional message.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_EXIT), 203);
    /// assert_eq!(MessageType::try_from(203), Ok(MessageType::MSG_EXIT));
    /// ```
    pub const MSG_EXIT: Self = Self(203);
    /// The server acknowledges that the client is exiting.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_EXITED), 204);
    /// assert_eq!(MessageType::try_from(204), Ok(MessageType::MSG_EXITED));
    /// ```
    pub const MSG_EXITED: Self = Self(204);
    /// The client tells the server it is exiting.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_EXITING), 205);
    /// assert_eq!(MessageType::try_from(205), Ok(MessageType::MSG_EXITING));
    /// ```
    pub const MSG_EXITING: Self = Self(205);
    /// The client is to run the lock command.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_LOCK), 206);
    /// assert_eq!(MessageType::try_from(206), Ok(MessageType::MSG_LOCK));
    /// ```
    pub const MSG_LOCK: Self = Self(206);
    /// The client is attached and may start its terminal.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_READY), 207);
    /// assert_eq!(MessageType::try_from(207), Ok(MessageType::MSG_READY));
    /// ```
    pub const MSG_READY: Self = Self(207);
    /// The client terminal changed size.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_RESIZE), 208);
    /// assert_eq!(MessageType::try_from(208), Ok(MessageType::MSG_RESIZE));
    /// ```
    pub const MSG_RESIZE: Self = Self(208);
    /// Shell request from the client, or the shell path in the server's reply.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_SHELL), 209);
    /// assert_eq!(MessageType::try_from(209), Ok(MessageType::MSG_SHELL));
    /// ```
    pub const MSG_SHELL: Self = Self(209);
    /// The server is shutting down.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_SHUTDOWN), 210);
    /// assert_eq!(MessageType::try_from(210), Ok(MessageType::MSG_SHUTDOWN));
    /// ```
    pub const MSG_SHUTDOWN: Self = Self(210);
    /// Standard error of a protocol before version 8; only recognized to report an old server.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_OLDSTDERR), 211);
    /// assert_eq!(MessageType::try_from(211), Ok(MessageType::MSG_OLDSTDERR));
    /// ```
    pub const MSG_OLDSTDERR: Self = Self(211);
    /// Standard input of a protocol before version 8; only recognized to report an old server.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_OLDSTDIN), 212);
    /// assert_eq!(MessageType::try_from(212), Ok(MessageType::MSG_OLDSTDIN));
    /// ```
    pub const MSG_OLDSTDIN: Self = Self(212);
    /// Standard output of a protocol before version 8; only recognized to report an old server.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_OLDSTDOUT), 213);
    /// assert_eq!(MessageType::try_from(213), Ok(MessageType::MSG_OLDSTDOUT));
    /// ```
    pub const MSG_OLDSTDOUT: Self = Self(213);
    /// The client is to suspend itself.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_SUSPEND), 214);
    /// assert_eq!(MessageType::try_from(214), Ok(MessageType::MSG_SUSPEND));
    /// ```
    pub const MSG_SUSPEND: Self = Self(214);
    /// The client finished its lock command.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_UNLOCK), 215);
    /// assert_eq!(MessageType::try_from(215), Ok(MessageType::MSG_UNLOCK));
    /// ```
    pub const MSG_UNLOCK: Self = Self(215);
    /// The client resumed after suspending.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_WAKEUP), 216);
    /// assert_eq!(MessageType::try_from(216), Ok(MessageType::MSG_WAKEUP));
    /// ```
    pub const MSG_WAKEUP: Self = Self(216);
    /// The client is to replace itself with a shell command.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_EXEC), 217);
    /// assert_eq!(MessageType::try_from(217), Ok(MessageType::MSG_EXEC));
    /// ```
    pub const MSG_EXEC: Self = Self(217);
    /// The client's flags changed on the server.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_FLAGS), 218);
    /// assert_eq!(MessageType::try_from(218), Ok(MessageType::MSG_FLAGS));
    /// ```
    pub const MSG_FLAGS: Self = Self(218);
    /// The client is to open a stream for reading.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_READ_OPEN), 300);
    /// assert_eq!(MessageType::try_from(300), Ok(MessageType::MSG_READ_OPEN));
    /// ```
    pub const MSG_READ_OPEN: Self = Self(300);
    /// Data the client read from a stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_READ), 301);
    /// assert_eq!(MessageType::try_from(301), Ok(MessageType::MSG_READ));
    /// ```
    pub const MSG_READ: Self = Self(301);
    /// The client finished reading a stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_READ_DONE), 302);
    /// assert_eq!(MessageType::try_from(302), Ok(MessageType::MSG_READ_DONE));
    /// ```
    pub const MSG_READ_DONE: Self = Self(302);
    /// The client is to open a stream for writing.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_WRITE_OPEN), 303);
    /// assert_eq!(MessageType::try_from(303), Ok(MessageType::MSG_WRITE_OPEN));
    /// ```
    pub const MSG_WRITE_OPEN: Self = Self(303);
    /// Data for the client to write to a stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_WRITE), 304);
    /// assert_eq!(MessageType::try_from(304), Ok(MessageType::MSG_WRITE));
    /// ```
    pub const MSG_WRITE: Self = Self(304);
    /// The client opened a stream for writing.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_WRITE_READY), 305);
    /// assert_eq!(MessageType::try_from(305), Ok(MessageType::MSG_WRITE_READY));
    /// ```
    pub const MSG_WRITE_READY: Self = Self(305);
    /// The client is to close a write stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_WRITE_CLOSE), 306);
    /// assert_eq!(MessageType::try_from(306), Ok(MessageType::MSG_WRITE_CLOSE));
    /// ```
    pub const MSG_WRITE_CLOSE: Self = Self(306);
    /// The client is to stop reading a stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_READ_CANCEL), 307);
    /// assert_eq!(MessageType::try_from(307), Ok(MessageType::MSG_READ_CANCEL));
    /// ```
    pub const MSG_READ_CANCEL: Self = Self(307);
    /// The client finished writing a stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(u32::from(MessageType::MSG_WRITE_DONE), 308);
    /// assert_eq!(MessageType::try_from(308), Ok(MessageType::MSG_WRITE_DONE));
    /// ```
    pub const MSG_WRITE_DONE: Self = Self(308);
}

impl From<MessageType> for u32 {
    fn from(kind: MessageType) -> Self {
        kind.0
    }
}

impl TryFrom<u32> for MessageType {
    /// The original unrecognized wire number, returned for the caller's protocol-error handling.
    type Error = u32;

    /// Accepts only the fixed protocol's message ranges, returning the unchanged wire value on rejection.
    fn try_from(wire: u32) -> Result<Self, Self::Error> {
        match wire {
            12 | 100..=102 | 104..=112 | 200..=218 | 300..=308 => Ok(Self(wire)),
            _ => Err(wire),
        }
    }
}

/// The protocol version carried in every frame header's peer ID field.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::FrameHeader;
/// use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
///
/// assert_eq!(PROTOCOL_VERSION, 8);
/// assert_eq!(FrameHeader::outgoing(MessageType::MSG_READY, 0).peer_id, PROTOCOL_VERSION);
/// ```
// The frozen identify-lifecycle harness (tests/e2e/check-identify-lifecycle.py) parses this exact form.
#[allow(clippy::unnecessary_cast, reason = "the read-only identify-lifecycle harness matches `<n> as`")]
pub const PROTOCOL_VERSION: u32 = 8 as u32;

#[cfg(test)]
mod tests {
    use super::MessageType;

    /// Given all protocol constants, when converted both ways, then each keeps its fixed wire number and every
    /// other number in and around the protocol ranges is rejected unchanged.
    #[test]
    fn protocol_constants_keep_their_wire_numbers() {
        // Given
        let cases = [
            (MessageType::MSG_VERSION, 12),
            (MessageType::MSG_IDENTIFY_FLAGS, 100),
            (MessageType::MSG_IDENTIFY_TERM, 101),
            (MessageType::MSG_IDENTIFY_TTYNAME, 102),
            (MessageType::MSG_IDENTIFY_STDIN, 104),
            (MessageType::MSG_IDENTIFY_ENVIRON, 105),
            (MessageType::MSG_IDENTIFY_DONE, 106),
            (MessageType::MSG_IDENTIFY_CLIENTPID, 107),
            (MessageType::MSG_IDENTIFY_CWD, 108),
            (MessageType::MSG_IDENTIFY_FEATURES, 109),
            (MessageType::MSG_IDENTIFY_STDOUT, 110),
            (MessageType::MSG_IDENTIFY_LONGFLAGS, 111),
            (MessageType::MSG_IDENTIFY_TERMINFO, 112),
            (MessageType::MSG_COMMAND, 200),
            (MessageType::MSG_DETACH, 201),
            (MessageType::MSG_DETACHKILL, 202),
            (MessageType::MSG_EXIT, 203),
            (MessageType::MSG_EXITED, 204),
            (MessageType::MSG_EXITING, 205),
            (MessageType::MSG_LOCK, 206),
            (MessageType::MSG_READY, 207),
            (MessageType::MSG_RESIZE, 208),
            (MessageType::MSG_SHELL, 209),
            (MessageType::MSG_SHUTDOWN, 210),
            (MessageType::MSG_OLDSTDERR, 211),
            (MessageType::MSG_OLDSTDIN, 212),
            (MessageType::MSG_OLDSTDOUT, 213),
            (MessageType::MSG_SUSPEND, 214),
            (MessageType::MSG_UNLOCK, 215),
            (MessageType::MSG_WAKEUP, 216),
            (MessageType::MSG_EXEC, 217),
            (MessageType::MSG_FLAGS, 218),
            (MessageType::MSG_READ_OPEN, 300),
            (MessageType::MSG_READ, 301),
            (MessageType::MSG_READ_DONE, 302),
            (MessageType::MSG_WRITE_OPEN, 303),
            (MessageType::MSG_WRITE, 304),
            (MessageType::MSG_WRITE_READY, 305),
            (MessageType::MSG_WRITE_CLOSE, 306),
            (MessageType::MSG_READ_CANCEL, 307),
            (MessageType::MSG_WRITE_DONE, 308),
        ];
        // When / Then
        for (kind, wire) in cases {
            assert_eq!(u32::from(kind), wire);
            assert_eq!(MessageType::try_from(wire), Ok(kind), "wire type {wire}");
        }
        for wire in 0..=309 {
            let expected = cases
                .iter()
                .find(|(_, number)| *number == wire)
                .map(|(kind, _)| *kind);
            assert_eq!(MessageType::try_from(wire).ok(), expected, "wire type {wire}");
        }
        for wire in [0, 103, 113, 199, 219, 299, 309, u32::MAX] {
            assert_eq!(MessageType::try_from(wire), Err(wire), "unknown wire type {wire}");
        }
    }
}
